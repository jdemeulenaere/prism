//! Tests of the watch session in the process (`hot-reload`), for the scenarios whose WHEN holds
//! the program at a point no edit script can name. The session runs the program on a thread of
//! this process and installs process-wide runtime hooks, so these tests run in a process of
//! their own, one at a time.

use prism_cli::{ReloadOutcome, RunOptions, SessionEvent, WatchSession};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

/// Held by each test: the runtime's hooks, stack limit and pending reload are process-wide, so
/// two sessions must not run at once.
fn one_at_a_time() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn workspace(name: &str, source: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("prism_watch_session_{}_{}", name, nanos));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("main.prism"), source).unwrap();
    root
}

/// hot-reload: "Two saves before the program calls anything": the program is held at its first
/// output line, `value` is changed to return 2 and then 3, and the program then calls `value`.
/// It reads 3 (otherwise it divides by zero), and only the second reload is applied: the first
/// was withdrawn and its module freed.
#[test]
fn two_saves_before_the_program_calls_anything() {
    let _lock = one_at_a_time();
    let program = |value: i64| {
        format!(
            "import /prism/core\nfun zero(): Int = 0\nfun value(): Int = {}\n\
             fun main() {{ println(0); if (value() != 3) {{ println(1 / zero()) }} }}\n",
            value
        )
    };
    let root = workspace("two_saves", &program(1));
    let entry = prism_resolver::absolute_path(&root.join("main.prism"));
    let mut session = WatchSession::new(&entry, RunOptions::default());
    session.install_stop_handler();
    session.install_line_hook();
    session.stop_at_line(1);
    assert_eq!(session.start(), ReloadOutcome::Started);
    match session.next_event() {
        Some(SessionEvent::LineWritten(1)) => {}
        other => panic!("expected the first line, got {:?}", other),
    }
    for value in [2, 3] {
        session.overlay(entry.clone(), program(value));
        assert_eq!(
            session.reload(std::slice::from_ref(&entry), Instant::now()),
            ReloadOutcome::Requested
        );
    }
    session.resume();
    match session.next_event() {
        Some(SessionEvent::MainReturned(status)) => session.program_ended(status, false),
        other => panic!("expected main to return, got {:?}", other),
    }
    assert_eq!(session.exit_status(), 0, "the program read 3");
    assert_eq!(
        session.live_modules(),
        Some(2),
        "the first load and one applied reload"
    );
    std::fs::remove_dir_all(&root).ok();
}

/// Waits for the running program's `main` to return, and gives its status.
fn wait_for_return(session: &mut WatchSession) -> i32 {
    match session.next_event() {
        Some(SessionEvent::MainReturned(status)) => {
            session.program_ended(status, false);
            status
        }
        other => panic!("expected main to return, got {:?}", other),
    }
}

/// hot-reload: "Changing a file back after a syntax error": after `main` returned, the entry
/// gets a syntax error and then its first content again, which runs `main` again although the
/// session last parsed that same content.
#[test]
fn changing_a_file_back_after_a_syntax_error() {
    let _lock = one_at_a_time();
    let source = "import /prism/core\nfun main() { println(1) }\n";
    let root = workspace("syntax_error_reverted", source);
    let entry = prism_resolver::absolute_path(&root.join("main.prism"));
    let mut session = WatchSession::new(&entry, RunOptions::default());
    session.install_stop_handler();
    assert_eq!(session.start(), ReloadOutcome::Started);
    assert_eq!(wait_for_return(&mut session), 0);
    session.overlay(
        entry.clone(),
        "import /prism/core\nfun main() { println(1 }\n".to_string(),
    );
    assert_eq!(
        session.reload(std::slice::from_ref(&entry), Instant::now()),
        ReloadOutcome::Failed
    );
    session.overlay(entry.clone(), source.to_string());
    assert_eq!(
        session.reload(std::slice::from_ref(&entry), Instant::now()),
        ReloadOutcome::Started
    );
    assert_eq!(wait_for_return(&mut session), 0);
    assert_eq!(session.exit_status(), 0);
    std::fs::remove_dir_all(&root).ok();
}

/// hot-reload: "A file imported again is read again": an edit drops the import of a file, the
/// file changes on disk while the program does not import it, and a later edit imports it
/// again: the program uses its new content.
#[test]
fn a_file_imported_again_is_read_again() {
    let _lock = one_at_a_time();
    let importing = "import /prism/core\nimport helper\nfun main() { println(value()) }\n";
    let root = workspace("imported_again", importing);
    std::fs::write(root.join("helper.prism"), "public fun value(): Int = 1\n").unwrap();
    let entry = prism_resolver::absolute_path(&root.join("main.prism"));
    let helper = prism_resolver::absolute_path(&root.join("helper.prism"));
    let mut session = WatchSession::new(&entry, RunOptions::default());
    session.install_stop_handler();
    assert_eq!(session.start(), ReloadOutcome::Started);
    assert_eq!(wait_for_return(&mut session), 0);
    assert!(session.watched().contains(&helper));
    session.overlay(
        entry.clone(),
        "import /prism/core\nfun main() { println(0) }\n".to_string(),
    );
    assert_eq!(
        session.reload(std::slice::from_ref(&entry), Instant::now()),
        ReloadOutcome::Started
    );
    assert_eq!(wait_for_return(&mut session), 0);
    assert!(!session.watched().contains(&helper));
    // Not watched, so the session is not told.
    std::fs::write(
        &helper,
        "public fun value(): Int = 1 / zero()\nfun zero(): Int = 0\n",
    )
    .unwrap();
    session.overlay(entry.clone(), importing.to_string());
    assert_eq!(
        session.reload(std::slice::from_ref(&entry), Instant::now()),
        ReloadOutcome::Started
    );
    match session.next_event() {
        Some(SessionEvent::Stopped(status)) => session.program_ended(status, true),
        other => panic!("expected the new helper to divide by zero, got {:?}", other),
    }
    std::fs::remove_dir_all(&root).ok();
}

/// hot-reload: "Editing the library's sources on disk does nothing": a workspace that holds a
/// `prism/core.prism` of its own, edited during the session, changes nothing of what the
/// session runs: `println` is the executable's, which writes the program's line, the file is
/// never watched, and a save of the entry reloads the entry alone.
#[test]
fn editing_the_library_s_sources_on_disk_does_nothing() {
    let _lock = one_at_a_time();
    let program = |value: i64| {
        format!(
            "package app\nimport /prism/core\nfun main() {{ println({}) }}\n",
            value
        )
    };
    let root = workspace("library_on_disk", "");
    std::fs::remove_file(root.join("main.prism")).unwrap();
    std::fs::create_dir_all(root.join("app")).unwrap();
    std::fs::create_dir_all(root.join("prism")).unwrap();
    std::fs::write(root.join("app/main.prism"), program(1)).unwrap();
    let library_file = prism_resolver::absolute_path(&root.join("prism/core.prism"));
    std::fs::write(
        &library_file,
        "package prism\npublic fun println(x: Int) {}\n",
    )
    .unwrap();
    let entry = prism_resolver::absolute_path(&root.join("app/main.prism"));
    let mut session = WatchSession::new(&entry, RunOptions::default());
    session.install_stop_handler();
    session.install_line_hook();
    session.stop_at_line(1);
    assert_eq!(session.start(), ReloadOutcome::Started);
    // The executable's `println` wrote the program's line: the file on disk declares one that
    // writes nothing.
    match session.next_event() {
        Some(SessionEvent::LineWritten(1)) => session.resume(),
        other => panic!("expected the program's line, got {:?}", other),
    }
    assert_eq!(wait_for_return(&mut session), 0);
    assert_eq!(session.watched(), std::slice::from_ref(&entry));

    // The workspace's `prism/core.prism` changes: no file of the program, nothing is reloaded.
    std::fs::write(
        &library_file,
        "package prism\npublic fun println(x: Int) { val broken: String = 1 }\n",
    )
    .unwrap();
    assert_eq!(
        session.reload(std::slice::from_ref(&library_file), Instant::now()),
        ReloadOutcome::Unchanged
    );
    assert_eq!(session.watched(), std::slice::from_ref(&entry));

    // A save of the entry reloads it alone and runs `main` again.
    session.overlay(entry.clone(), program(2));
    assert_eq!(
        session.reload(std::slice::from_ref(&entry), Instant::now()),
        ReloadOutcome::Started
    );
    assert_eq!(wait_for_return(&mut session), 0);
    assert_eq!(session.exit_status(), 0);
    assert_eq!(session.watched(), std::slice::from_ref(&entry));
    std::fs::remove_dir_all(&root).ok();
}

/// hot-reload: "A broken file created beside the program does nothing": a file that no file of
/// the program imports is neither watched nor read, so creating it with text that does not
/// parse, in the directory of the entry, reloads nothing and reports nothing, and a later save
/// of the entry reloads the entry alone.
#[test]
fn a_broken_file_created_beside_the_program_does_nothing() {
    let _lock = one_at_a_time();
    let source = "package app\nimport /prism/core\nfun main() { println(1) }\n";
    let root = workspace("broken_draft", "");
    std::fs::remove_file(root.join("main.prism")).unwrap();
    std::fs::create_dir_all(root.join("app")).unwrap();
    std::fs::write(root.join("app/main.prism"), source).unwrap();
    let entry = prism_resolver::absolute_path(&root.join("app/main.prism"));
    let draft = prism_resolver::absolute_path(&root.join("app/draft.prism"));
    let mut session = WatchSession::new(&entry, RunOptions::default());
    session.install_stop_handler();
    assert_eq!(session.start(), ReloadOutcome::Started);
    assert_eq!(wait_for_return(&mut session), 0);
    assert_eq!(session.watched(), std::slice::from_ref(&entry));

    // The draft is created on disk, and the session is told of it as a watcher that reports a
    // whole directory would: it is no file of the program, so nothing is read or reloaded.
    std::fs::write(&draft, "package app\nfun broken(: {{{ !!!\n").unwrap();
    assert_eq!(
        session.reload(std::slice::from_ref(&draft), Instant::now()),
        ReloadOutcome::Unchanged
    );
    assert_eq!(session.exit_status(), 0, "nothing failed");
    assert_eq!(session.watched(), std::slice::from_ref(&entry));

    // A save of the entry runs `main` again, with the draft still broken beside it.
    session.overlay(
        entry.clone(),
        "package app\nimport /prism/core\nfun main() { println(2) }\n".to_string(),
    );
    assert_eq!(
        session.reload(std::slice::from_ref(&entry), Instant::now()),
        ReloadOutcome::Started
    );
    assert_eq!(wait_for_return(&mut session), 0);
    assert_eq!(session.exit_status(), 0);
    assert_eq!(session.watched(), std::slice::from_ref(&entry));
    std::fs::remove_dir_all(&root).ok();
}

/// package-resolution: "A Grouped Import Is One Import per Name" (what a file reads is its
/// expansion's) and hot-reload's watched files: a session watches the same files for a grouped
/// program as for the program with its lines written out, the target of a missing name in a
/// group included, and never a file of the group's directory that no name names.
#[test]
fn a_group_is_watched_as_its_lines() {
    let _lock = one_at_a_time();
    let watched = |name: &str, imports: &str, runs: bool| -> Vec<PathBuf> {
        let source = format!(
            "import /prism/core\n{}\nfun main() {{ println(greet()) }}\n",
            imports
        );
        let root = workspace(name, &source);
        let lib = root.join("lib");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(
            lib.join("text.prism"),
            "package lib\n\npublic fun greet(): String = \"hi\"\n",
        )
        .unwrap();
        std::fs::write(
            lib.join("math.prism"),
            "package lib\n\npublic fun twice(x: Int): Int = x * 2\n",
        )
        .unwrap();
        std::fs::write(
            lib.join("draft.prism"),
            "package lib\n\nthis is not Prism\n",
        )
        .unwrap();
        let entry = prism_resolver::absolute_path(&root.join("main.prism"));
        let root = prism_resolver::absolute_path(&root);
        let mut session = WatchSession::new(&entry, RunOptions::default());
        session.install_stop_handler();
        if runs {
            assert_eq!(session.start(), ReloadOutcome::Started, "{}", name);
            assert_eq!(wait_for_return(&mut session), 0, "{}", name);
        } else {
            assert_eq!(session.start(), ReloadOutcome::Failed, "{}", name);
        }
        let files = session
            .watched()
            .iter()
            .map(|path| path.strip_prefix(&root).unwrap().to_path_buf())
            .collect();
        std::fs::remove_dir_all(&root).ok();
        files
    };
    let grouped = watched("grouped", "import /lib/{text, math}", true);
    assert_eq!(
        grouped,
        watched("lines", "import /lib/text\nimport /lib/math", true)
    );
    assert_eq!(
        grouped,
        ["lib/math.prism", "lib/text.prism", "main.prism"]
            .map(PathBuf::from)
            .to_vec()
    );
    let missing = watched("grouped_missing", "import /lib/{text, nothing}", false);
    assert_eq!(
        missing,
        watched(
            "lines_missing",
            "import /lib/text\nimport /lib/nothing",
            false
        )
    );
    assert!(missing.contains(&PathBuf::from("lib/nothing.prism")));
    assert!(!missing.contains(&PathBuf::from("lib/draft.prism")));
}
