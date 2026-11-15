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
    // The program no longer reaches the file. It still outlines it, a file of the entry's
    // package, so it stays watched; this test does not tell the session of its change, and
    // the file is read again all the same when the import comes back.
    assert!(session.watched().contains(&helper));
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

/// hot-reload: "A file created in a referenced package is seen", told to the session directly
/// (D10 of `packages-and-imports`): a file that joins the entry's package without declaring a
/// name the program mentions is outlined and watched, and changes nothing; once it declares
/// such a name, `main` runs again with it.
#[test]
fn a_file_that_joins_a_package_is_outlined_before_it_reloads() {
    let _lock = one_at_a_time();
    // The second run is told apart by its division by zero.
    let root = workspace(
        "joins_a_package",
        "import /lib/text\nfun zero(): Int = 0\nfun main() { if (label() == 2) { println(1 / zero()) } }\n",
    );
    std::fs::create_dir_all(root.join("lib")).unwrap();
    std::fs::write(
        root.join("lib/text.prism"),
        "package lib\npublic fun label(): Int = 1\n",
    )
    .unwrap();
    let entry = prism_resolver::absolute_path(&root.join("main.prism"));
    let created = prism_resolver::absolute_path(&root.join("names.prism"));
    let mut session = WatchSession::new(&entry, RunOptions::default());
    session.install_stop_handler();
    assert_eq!(session.start(), ReloadOutcome::Started);
    assert_eq!(wait_for_return(&mut session), 0);
    assert!(session
        .watched_directories()
        .contains(&entry.parent().unwrap().to_path_buf()));
    assert!(!session.watched().contains(&created));

    // A hidden file, as an editor's lock file is, is no file of the package: nothing is read.
    let hidden = prism_resolver::absolute_path(&root.join(".#names.prism"));
    std::fs::write(&hidden, "not Prism\n").unwrap();
    assert_eq!(
        session.reload(std::slice::from_ref(&hidden), Instant::now()),
        ReloadOutcome::Unchanged
    );
    assert!(!session.watched().contains(&hidden));

    // Created declaring nothing the program mentions.
    std::fs::write(&created, "package fun other(): Int = 0\n").unwrap();
    assert_eq!(
        session.reload(std::slice::from_ref(&created), Instant::now()),
        ReloadOutcome::Unchanged
    );
    assert!(
        session.watched().contains(&created),
        "the file was outlined, and is watched from now on"
    );

    // Saved again declaring `label`, which the path import had been giving: the package's
    // declaration comes first.
    std::fs::write(&created, "package fun label(): Int = 2\n").unwrap();
    assert_eq!(
        session.reload(std::slice::from_ref(&created), Instant::now()),
        ReloadOutcome::Started
    );
    match session.next_event() {
        Some(SessionEvent::Stopped(status)) => session.program_ended(status, true),
        other => panic!("expected the package's label to be used, got {:?}", other),
    }
    std::fs::remove_dir_all(&root).ok();
}

/// hot-reload: "Watching a Running Program" (D10 of `packages-and-imports`): a file the program
/// only outlines that stops outlining while the program runs fails the reload with `E2001`,
/// and the program keeps its code; once the file outlines again, declaring nothing the
/// program mentions, nothing is reloaded.
#[test]
fn a_sibling_that_stops_outlining_keeps_the_code() {
    let _lock = one_at_a_time();
    let root = workspace("stops_outlining", "fun main() { println(0); println(1) }\n");
    let draft = prism_resolver::absolute_path(&root.join("draft.prism"));
    std::fs::write(&draft, "fun draft(): Int = 1\n").unwrap();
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
    assert!(session.watched().contains(&draft), "an outlined file");

    // Mid-edit: a parenthesis that is never closed.
    session.overlay(draft.clone(), "fun draft( {\n".to_string());
    assert_eq!(
        session.reload(std::slice::from_ref(&draft), Instant::now()),
        ReloadOutcome::Failed
    );
    // The edit finished: the file outlines again, and no name the program mentions moved.
    session.overlay(draft.clone(), "fun draft(): Int = 2\n".to_string());
    assert_eq!(
        session.reload(std::slice::from_ref(&draft), Instant::now()),
        ReloadOutcome::Unchanged
    );
    session.resume();
    match session.next_event() {
        Some(SessionEvent::MainReturned(status)) => session.program_ended(status, false),
        other => panic!("expected main to return, got {:?}", other),
    }
    assert_eq!(session.live_modules(), Some(1), "no reload was applied");
    std::fs::remove_dir_all(&root).ok();
}

/// hot-reload: "A sibling that starts declaring a mentioned name reloads", for a name that
/// moves between two files of the entry's package while the program runs (D10 and D17 of
/// `packages-and-imports`). While both files declare it the reload fails, the two functions of
/// equal parameter types being ambiguous at the call (`E4012`, D8 of `overloads`), and the
/// program keeps its code; once the first file drops it, the reload is applied, and the
/// program's next call reaches the declaration of the second file, a new declaration since a
/// declaration's identity is its file.
#[test]
fn a_name_that_moves_between_files_of_a_package() {
    let _lock = one_at_a_time();
    // `main` returns only if `current` gives the moved declaration's value.
    let root = workspace(
        "name_moves",
        "fun zero(): Int = 0\nfun current(): Int = label()\n\
         fun main() { println(0); if (current() != 2) { println(1 / zero()) } }\n",
    );
    let first = prism_resolver::absolute_path(&root.join("first.prism"));
    let second = prism_resolver::absolute_path(&root.join("second.prism"));
    std::fs::write(&first, "package fun label(): Int = 1\n").unwrap();
    std::fs::write(&second, "package fun other(): Int = 0\n").unwrap();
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
    // The second file declares the name while the first still does: two functions of one
    // name and equal parameter types in two files of a package, which the call fits both.
    session.overlay(
        second.clone(),
        "package fun other(): Int = 0\npackage fun label(): Int = 2\n".to_string(),
    );
    assert_eq!(
        session.reload(std::slice::from_ref(&second), Instant::now()),
        ReloadOutcome::Failed
    );
    // The first file drops it: the name now resolves to the second file's declaration.
    session.overlay(first.clone(), "package fun unused(): Int = 1\n".to_string());
    assert_eq!(
        session.reload(std::slice::from_ref(&first), Instant::now()),
        ReloadOutcome::Requested
    );
    session.resume();
    match session.next_event() {
        Some(SessionEvent::MainReturned(status)) => session.program_ended(status, false),
        other => panic!("expected main to return, got {:?}", other),
    }
    assert_eq!(
        session.exit_status(),
        0,
        "the program called the moved declaration"
    );
    assert_eq!(session.live_modules(), Some(2), "one reload was applied");
    std::fs::remove_dir_all(&root).ok();
}

/// hot-reload: "The package of an unresolved import is awaited" (D10 of
/// `packages-and-imports`): an import of a package that has no directory fails the build with
/// `E1010`, and the session watches for the directory; once the package's file exists, `main`
/// runs without the entry being saved again. An import of a name the package does not declare
/// then awaits a file of the package's directory that declares it.
#[test]
fn the_package_of_an_unresolved_import_is_awaited() {
    let _lock = one_at_a_time();
    let program = |imports: &str, sum: &str| {
        format!(
            "{}\nfun zero(): Int = 0\nfun main() {{ if ({} != 0) {{ println(1 / zero()) }} }}\n",
            imports, sum
        )
    };
    let root = workspace(
        "awaited_package",
        &program("import extra.bonus", "bonus() - 1"),
    );
    let entry = prism_resolver::absolute_path(&root.join("main.prism"));
    let directory = prism_resolver::absolute_path(&root.join("extra"));
    let mut session = WatchSession::new(&entry, RunOptions::default());
    session.install_stop_handler();
    assert_eq!(session.start(), ReloadOutcome::Failed, "no package 'extra'");
    assert!(
        session.watched().contains(&directory),
        "the directory the package would be is awaited: {:?}",
        session.watched()
    );

    // The directory and the package's file are created: the watcher reports the directory.
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(
        directory.join("bonus.prism"),
        "package extra\npublic fun bonus(): Int = 1\n",
    )
    .unwrap();
    assert_eq!(
        session.reload(std::slice::from_ref(&directory), Instant::now()),
        ReloadOutcome::Started
    );
    assert_eq!(wait_for_return(&mut session), 0);

    // The entry now imports a name no file of the package declares.
    session.overlay(
        entry.clone(),
        program(
            "import extra.bonus\nimport extra.more",
            "bonus() + more() - 3",
        ),
    );
    assert_eq!(
        session.reload(std::slice::from_ref(&entry), Instant::now()),
        ReloadOutcome::Failed,
        "the package declares no 'more'"
    );
    assert!(
        session.watched_directories().contains(&directory),
        "a file created in the package's directory may declare the name"
    );
    let created = directory.join("more.prism");
    std::fs::write(&created, "package extra\npublic fun more(): Int = 2\n").unwrap();
    assert_eq!(
        session.reload(std::slice::from_ref(&created), Instant::now()),
        ReloadOutcome::Started
    );
    assert_eq!(wait_for_return(&mut session), 0);
    assert_eq!(session.exit_status(), 0);
    std::fs::remove_dir_all(&root).ok();
}
