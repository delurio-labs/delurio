// A check child is held to its limits (`delurio_check::child`): RLIMIT_DATA as its tier's setting gives it (a unit's
// 2,048 MB, the folder's 4,096 MB), no core file, oom_score_adj 1000, and the folder's check on two threads. A shell
// stands for the child here: it reads its request, then prints what it is held to.

#![cfg(target_os = "linux")]

use std::sync::mpsc;
use std::time::Duration;

use delurio_check::child::{FOLDER_MEMORY_SETTING, Limit, Limits, Outcome, Program, hold_server, spawn};
use delurio_check::request::{Request, Run};

fn request() -> Request {
    Request {
        version: 1,
        run: Run::Check { folder: "/g/düzenle-日本語".to_string() },
        app: None,
        strict: true,
        baseline: None,
        buffers: Vec::new(),
    }
}

/// what a shell child said of the limits it runs under: its stdout, as the check's SARIF
fn held(limit: &Limit) -> String {
    let script = "cat >/dev/null; ulimit -d; ulimit -H -d; ulimit -c; cat /proc/self/oom_score_adj; \
                  echo \"threads=${DELURIO_CHECK_THREADS:-none}\"";
    let program = Program { path: "/bin/sh".into(), args: vec!["-c".to_string(), script.to_string()] };
    let (tx, rx) = mpsc::channel();
    spawn(&program, &request(), limit, move |outcome, _| tx.send(outcome).unwrap()).unwrap();
    match rx.recv_timeout(Duration::from_secs(30)).unwrap() {
        Outcome::Found { sarif, exit: 0 } => sarif,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_unit_s_check_is_held_to_its_memory_and_killed_first() {
    // the editor's own DELURIO_CHECK_THREADS (heavy.sh sets one) never reaches a unit's child
    let limits = Limits::default();
    assert_eq!(held(&limits.unit()), "2097152\n2097152\n0\n1000\nthreads=none\n");
}

#[test]
fn the_folder_s_check_is_held_to_its_own_on_two_threads() {
    let limits = Limits::default();
    let folder = limits.folder();
    assert_eq!(folder.setting, FOLDER_MEMORY_SETTING);
    assert_eq!(held(&folder), "4194304\n4194304\n0\n1000\nthreads=2\n");
    let small = Limits { folder_memory_mb: 1024, folder_threads: 1, ..Limits::default() };
    assert_eq!(held(&small.folder()), "1048576\n1048576\n0\n1000\nthreads=1\n");
}

#[test]
fn a_child_that_cannot_start_is_an_error_at_once() {
    let program = Program { path: "/nonexistent/delurio-ğ".into(), args: Vec::new() };
    assert!(spawn(&program, &request(), &Limits::default().unit(), |_, _| {}).is_err());
}

#[test]
fn a_server_is_held_to_its_memory_and_its_checks_to_their_own() {
    let mut shell = std::process::Command::new("/bin/sh");
    shell.args(["-c", "ulimit -S -d; ulimit -c; cat /proc/self/oom_score_adj; ulimit -S -d 4194304 && ulimit -S -d"]);
    hold_server(&mut shell, 2048);
    let said = shell.output().unwrap().stdout;
    assert_eq!(String::from_utf8(said).unwrap(), "2097152\n0\n1000\n4194304\n");
}
