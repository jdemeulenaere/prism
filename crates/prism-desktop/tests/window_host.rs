//! The window host's protocol with a running app, without a window (D11 and D20 of
//! `desktop-window`): a `prism-ui` app built from Rust runs against a [`WindowHost`] on its own
//! thread, as on `prism run`'s program thread, while the test plays the main thread through
//! the window's channel and mailbox.

use prism_compose::test_support::content;
use prism_desktop::host::{connect, FrameSink, WindowEndpoint, WindowMessage};
use prism_desktop::WindowHost;
use prism_ui::draw::DisplayList;
use prism_ui::dump::dump_display_list;
use prism_ui::properties::Shape;
use prism_ui::test_support::{background, fill_max, node_group};
use prism_ui::{setters, Host, HostEvent, NodeId};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Serializes the tests: the wake-up sender and the reload policy are the process's.
fn test_lock() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

struct NoSink;

impl FrameSink for NoSink {
    fn frame_ready(&self) {}
    fn close_window(&self) {}
}

/// Waits for the next frame in the mailbox and dumps it.
fn next_frame(endpoint: &WindowEndpoint, current: &mut DisplayList, seen: &mut u64) -> String {
    let start = Instant::now();
    while !endpoint.mailbox.take(current, seen) {
        assert!(start.elapsed() < Duration::from_secs(5), "no frame");
        std::thread::sleep(Duration::from_millis(1));
    }
    let mut dump = String::new();
    dump_display_list(current, &mut dump);
    dump
}

/// The scenario "A resize relays out the app": `Box(Modifier.fillMaxSize().background(Red))`
/// follows the window's size.
#[test]
fn a_resize_relays_out_the_app() {
    let _lock = test_lock();
    let (connection, endpoint) = connect((400, 300), 1.0, Arc::new(NoSink));
    let app = std::thread::spawn(move || {
        let host = WindowHost::new(connection);
        let measurer = host.measurer();
        let content = content(|k| {
            let node = node_group(k, 1, 3);
            setters::set_chain(
                node,
                &[
                    fill_max(true, true, 1.0),
                    background(0xFFFF_0000, Shape::RECTANGLE),
                ],
            )
            .unwrap();
            k.end_group().unwrap();
        });
        prism_ui::app::run_app_with(Box::new(host), measurer, content)
    });
    let (mut current, mut seen) = (DisplayList::new(), 0);
    assert_eq!(
        next_frame(&endpoint, &mut current, &mut seen),
        "clear 400x300 #FFFFFFFF\nrect 0,0 400x300 #FFFF0000\n",
        "the first frame"
    );
    endpoint
        .input
        .send(WindowMessage::Input(HostEvent::Resize(200, 100)))
        .unwrap();
    assert_eq!(
        next_frame(&endpoint, &mut current, &mut seen),
        "clear 200x100 #FFFFFFFF\nrect 0,0 200x100 #FFFF0000\n"
    );
    endpoint.input.send(WindowMessage::Close).unwrap();
    let counters = app.join().unwrap().unwrap();
    assert_eq!(counters.events, 3, "frame, resize, frame");
    assert_eq!(counters.passes, 1, "a resize needs no pass");
    assert!(endpoint.mailbox.is_closed() || !endpoint.mailbox.take(&mut current, &mut seen));
}

static RELOADED: AtomicBool = AtomicBool::new(false);

/// The scenario "A reload is presented without input": an idle app whose only message after a
/// reload request is the reload's wake-up presents a frame of the new code. The reload's code
/// switches the text the app shows from `old code` to `new code`.
#[test]
fn a_reload_is_presented_without_input() {
    let _lock = test_lock();
    prism_runtime::reload::set_applied_hook(Some(prism_compose::reload::reload_applied));
    let (connection, endpoint) = connect((400, 300), 1.0, Arc::new(NoSink));
    let app = std::thread::spawn(move || {
        let host = WindowHost::new(connection);
        let measurer = host.measurer();
        let content = content(|k| {
            let column = node_group(k, 1, 1);
            let text = NodeId(k.start_node_group(2, 4).unwrap().0);
            let label = match RELOADED.load(Ordering::SeqCst) {
                true => "new code",
                false => "old code",
            };
            setters::set_text(text, label).unwrap();
            k.end_group().unwrap();
            setters::set_chain(column, &[]).unwrap();
            k.end_group().unwrap();
        });
        prism_ui::app::run_app_with(Box::new(host), measurer, content)
    });
    let (mut current, mut seen) = (DisplayList::new(), 0);
    let first = next_frame(&endpoint, &mut current, &mut seen);
    assert!(first.contains("\"old code\""), "{first}");
    // The app idles in its host, and the session requests a reload on its own thread, which
    // wakes the app: the window sends nothing else.
    prism_runtime::reload::request(prism_runtime::reload::PendingReload::new(|| {
        RELOADED.store(true, Ordering::SeqCst);
        prism_runtime::reload::AppliedReload {
            // The column's node group, under the root.
            composable_bodies: vec![1],
            ..Default::default()
        }
    }));
    let reloaded = next_frame(&endpoint, &mut current, &mut seen);
    assert!(reloaded.contains("\"new code\""), "{reloaded}");
    endpoint.input.send(WindowMessage::Close).unwrap();
    let counters = app.join().unwrap().unwrap();
    assert_eq!(counters.events, 3, "frame, wake-up, frame");
    assert_eq!(counters.passes, 2, "the first pass and the reload's");
    assert_eq!(counters.builds, 2, "one display list per code");
    prism_runtime::reload::set_applied_hook(None);
}

/// D2 and D5 of `cycle-reports`: a tracked app on `WindowHost` runs one cycle-analysis pass after
/// 500 ms idle following activity, runs zero further passes while remaining idle with no activity,
/// runs a second pass after an input event with zero allocations/frees, and responds immediately to
/// an on-demand `cycles` request.
#[test]
fn window_host_app_idle_cycle_pass_runs_once_and_never_without_activity() {
    let _lock = test_lock();
    let _rt_lock = prism_runtime::test_lock();

    static SITE: prism_runtime::Location = prism_runtime::Location::new("win_idle.prism", 1, 1);
    unsafe extern "C" fn trace_self(
        value: *const u8,
        visit: prism_runtime::VisitFunction,
        context: *mut u8,
    ) {
        let next = *(value as *const *mut u8);
        if !next.is_null() {
            visit(context, next);
        }
    }
    static NODE: prism_runtime::TypeDescriptor = prism_runtime::TypeDescriptor {
        trace: Some(trace_self),
        ..prism_runtime::TypeDescriptor::new("win::Node", 8, 8, [77; 32])
    };

    let (connection, endpoint) = connect((200, 100), 1.0, Arc::new(NoSink));
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<()>();

    let thread = std::thread::spawn(move || {
        prism_runtime::start_with_tracking(Vec::new(), false, true);
        let node = unsafe {
            let ptr = prism_runtime::prism_rt_object_allocate_zeroed(&NODE, &SITE);
            *(ptr as *mut *mut u8) = ptr;
            prism_runtime::prism_rt_object_retain(ptr);
            ptr
        };
        ready_tx.send(()).unwrap();

        let host = WindowHost::new(connection);
        let measurer = host.measurer();
        let body = content(|k| {
            let box_node = node_group(k, 1, 3);
            setters::set_chain(box_node, &[]).unwrap();
            k.end_group().unwrap();
        });
        let counters = prism_ui::app::run_app_with(Box::new(host), measurer, body)
            .expect("window app succeeds");
        unsafe {
            *(node as *mut *mut u8) = std::ptr::null_mut();
            prism_runtime::prism_rt_object_release(node);
            prism_runtime::prism_rt_object_release(node);
        }
        prism_runtime::start(Vec::new(), false);
        counters
    });

    ready_rx.recv().unwrap();

    // First idle pass fires within 1 s after initial composition (~500 ms).
    let deadline = Instant::now() + Duration::from_millis(1500);
    while prism_runtime::cycle_pass_count() < 1 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        prism_runtime::cycle_pass_count(),
        1,
        "first idle pass must fire within 1 s after initial activity"
    );

    // Stay idle for 700 ms (> 500 ms) with NO activity: ZERO additional passes may run.
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(
        prism_runtime::cycle_pass_count(),
        1,
        "no cycle pass may run while idle without activity"
    );

    // Send a UI input event (zero allocations / frees) -> schedules a second idle pass.
    endpoint
        .input
        .send(WindowMessage::Input(HostEvent::Press(5, 5)))
        .unwrap();
    let deadline = Instant::now() + Duration::from_millis(1500);
    while prism_runtime::cycle_pass_count() < 2 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        prism_runtime::cycle_pass_count(),
        2,
        "input event must advance activity and schedule one idle pass"
    );

    // Stay idle again for 700 ms with NO activity: still 2 passes.
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(
        prism_runtime::cycle_pass_count(),
        2,
        "second idle period without activity must run 0 passes"
    );

    // Trigger on-demand check: wakes WindowHost immediately (well before 500 ms).
    let on_demand_start = Instant::now();
    prism_runtime::request_cycle_check();
    let deadline = Instant::now() + Duration::from_millis(400);
    while prism_runtime::cycle_pass_count() < 3 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        prism_runtime::cycle_pass_count(),
        3,
        "on-demand request_cycle_check must wake WindowHost immediately"
    );
    assert!(
        on_demand_start.elapsed() < Duration::from_millis(400),
        "on-demand check must not wait for the 500 ms idle delay"
    );

    // Pure on-demand cycle wake must not schedule an extra frame or follow-up idle pass.
    std::thread::sleep(Duration::from_millis(600));
    assert_eq!(
        prism_runtime::cycle_pass_count(),
        3,
        "pure on-demand wake must not trigger an extra frame or follow-up idle pass"
    );

    endpoint.input.send(WindowMessage::Close).unwrap();
    let counters = thread.join().unwrap();
    // Initial Frame, Press, Press's Frame, on-demand Wake — no extra Frame after on-demand Wake.
    assert_eq!(
        counters.events, 4,
        "expected exactly 4 events (Frame, Press, Frame, Wake), got {:?}",
        counters
    );
}
