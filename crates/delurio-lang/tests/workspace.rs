// The workspace: buffers over a folder on the disk, read by delurio-core through the snapshot's sources, and a
// snapshot that a later change does not reach, taken to another thread.

// a load here returns delurio-core's error as it is, not boxed, as the crate does
#![allow(clippy::result_large_err)]

use std::sync::Arc;

use delurio_core::graph::load;
use delurio_core::schemas::validate_file;
use delurio_lang::pos::{Encoding, Position, Range};
use delurio_lang::workspace::{Change, Snapshot, Workspace};

/// a folder under the temp dir, with a Turkish and Japanese name, removed when dropped
struct Folder(std::path::PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let top = std::env::temp_dir().join(format!("delurio-lang-{name}-{}", std::process::id()));
        let dir = top.join("akış 日本");
        std::fs::create_dir_all(&dir).expect("a folder");
        let flow = "schema: delurio-graph/0\nkind: flow\nid: demo\ninitial: a\nstates:\n  a: { on: { GO: b } }\n  b: { type: final }\n";
        std::fs::write(dir.join("flow.yaml"), flow).expect("written");
        Folder(top)
    }
    fn dir(&self) -> String {
        self.0.join("akış 日本").to_string_lossy().into_owned()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

#[test]
fn a_snapshot_is_send_and_sync() {
    fn send_sync<T: Send + Sync + 'static>() {}
    send_sync::<Snapshot>();
    send_sync::<Workspace>();
}

#[test]
fn the_checker_reads_a_buffer_through_the_snapshot() {
    let folder = Folder::new("buffer");
    let dir = folder.dir();
    let flow = format!("{dir}/flow.yaml");
    let mut ws = Workspace::on_disk(&dir);
    let disk = ws.snapshot();
    // the buffer sends to a state that is not there, and names a key no flow has
    let text = "schema: delurio-graph/0\nkind: flow\nid: demo\ninitial: a\nstates:\n  a: { on: { GO: ç } }\n  b: { type: final, yok: 1 }\n";
    ws.open(&flow, text, 1);
    let open = ws.snapshot();
    assert!(open.generation() > disk.generation());
    assert_eq!(open.text(&flow).as_deref(), Some(text));
    assert!(disk.text(&flow).is_some_and(|t| t.contains("GO: b")));
    let err = open.reading(|| load(&dir)).expect_err("a target that is not there");
    assert_eq!(err.message, "state a goes to ç, which does not exist");
    assert!(disk.reading(|| load(&dir)).is_ok());
    let findings = open.reading(|| validate_file(&flow));
    assert!(findings.iter().any(|f| f.message.contains("yok")), "{findings:?}");
    assert!(disk.reading(|| validate_file(&flow)).is_empty());
    // closed, the file reads from the disk again
    ws.close(&flow);
    assert!(ws.snapshot().reading(|| load(&dir)).is_ok());
}

#[test]
fn a_change_after_the_snapshot_does_not_reach_it() {
    let folder = Folder::new("later");
    let dir = folder.dir();
    let flow = format!("{dir}/flow.yaml");
    let mut ws = Workspace::on_disk(&dir);
    let text = std::fs::read_to_string(&flow).expect("the flow");
    ws.open(&flow, text.as_str(), 1);
    let before = ws.snapshot();
    // `GO: b` becomes `GO: ğ`, by UTF-16 position: "  a: { on: { GO: " is 17 units on line 5
    let change = Change { range: Some(Range::new(Position::new(5, 17), Position::new(5, 18))), text: "ğ".into() };
    assert!(ws.change(&flow, &[change], 2, Encoding::Utf16));
    let after = ws.snapshot();
    assert!(after.text(&flow).is_some_and(|t| t.contains("GO: ğ }")));
    assert_eq!(ws.document(&flow).map(|d| d.version), Some(2));
    // the snapshot taken before goes to another thread and still reads the text it was taken with
    let worker =
        std::thread::spawn(move || before.reading(|| load(&dir).map(|g| g.flow().initial().map(String::from))));
    assert_eq!(worker.join().expect("the thread").expect("loads"), Some("a".to_string()));
    assert!(after.reading(|| load(&folder.dir())).is_err());
    // a change to a path with no buffer changes nothing
    let other = format!("{}/ui.yaml", folder.dir());
    assert!(!ws.change(&other, &[Change { range: None, text: String::new() }], 1, Encoding::Utf16));
    assert!(Arc::strong_count(&ws.document(&flow).cloned().expect("open")) >= 1);
}
