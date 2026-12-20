// The check reads an editor's unsaved buffers through `delurio_core::sources` (the desktop editor's `Sources`): a
// buffer over the disk, a flow only in buffers, a deleted file, and the threads the check starts, on a copy of
// examples/notes under a Turkish and Japanese path.

// a file read here returns the crate's error as it is, not boxed, as the crate does
#![allow(clippy::result_large_err)]

use std::path::Path;
use std::sync::Arc;

use delurio_core::check::{check_main, graph_dirs};
use delurio_core::graph::{load, read_error, read_file};
use delurio_core::needs::read_needs;
use delurio_core::sources::{self, Overlay, Sources};

/// a copy of examples/notes under `<temp>/<name>-<pid>/ğüşıİ 日本語/notes`, removed when dropped
struct Notes {
    top: String,
    dir: String,
}

impl Notes {
    fn new(name: &str) -> Notes {
        fn copy(from: &Path, to: &Path) {
            std::fs::create_dir_all(to).expect("a folder");
            for e in std::fs::read_dir(from).expect("a folder").flatten() {
                let at = to.join(e.file_name());
                if e.path().is_dir() {
                    copy(&e.path(), &at);
                } else {
                    std::fs::copy(e.path(), at).expect("a copy");
                }
            }
        }
        let top = std::env::temp_dir().join(format!("delurio-sources-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        let dir = top.join("ğüşıİ 日本語").join("notes");
        copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/notes"), &dir);
        Notes { top: top.to_string_lossy().into_owned(), dir: dir.to_string_lossy().into_owned() }
    }

    fn path(&self, file: &str) -> String {
        format!("{}/{file}", self.dir)
    }

    fn text(&self, file: &str) -> String {
        std::fs::read_to_string(self.path(file)).expect("the file")
    }
}

impl Drop for Notes {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.top);
    }
}

fn reading<T>(o: Overlay, run: impl FnOnce() -> T) -> T {
    sources::reading(Arc::new(o) as Arc<dyn Sources>, run)
}

#[test]
fn a_buffer_is_read_over_the_disk() {
    let n = Notes::new("over");
    let flow = n.text("edit/flow.yaml");
    let edited = flow.replace("title: Edit a note", "title: Notu düzenle (未保存)");
    assert_ne!(flow, edited);
    let mut o = Overlay::on_disk();
    o.put(&n.path("edit/flow.yaml"), edited.as_str());
    let (title, text) = reading(o, || {
        let g = load(&n.path("edit")).expect("the edited flow loads");
        (g.flow().value().get_str("title").map(str::to_string), read_file(&n.path("edit"), "flow.yaml").unwrap())
    });
    assert_eq!(title.as_deref(), Some("Notu düzenle (未保存)"));
    assert_eq!(text, edited);
    // the disk is as it was, and outside `reading` it is what is read
    assert_eq!(n.text("edit/flow.yaml"), flow);
    let g = load(&n.path("edit")).unwrap();
    assert_eq!(g.flow().value().get_str("title"), Some("Edit a note"));
}

#[test]
fn a_flow_only_in_buffers_is_found_and_loaded() {
    let n = Notes::new("only");
    let mut o = Overlay::on_disk();
    // `edit` again, as a new flow in a folder the disk does not have
    for file in ["flow.yaml", "ui.yaml", "catalog/en.json"] {
        let text = n.text(&format!("edit/{file}"));
        let text = text.replace("example.editNote", "example.yeniNot");
        o.put(&n.path(&format!("yeni not/{file}")), text);
    }
    assert!(!Path::new(&n.path("yeni not")).exists());
    let before = graph_dirs(&n.dir);
    let (dirs, id) = reading(o, || {
        let g = load(&n.path("yeni not")).expect("the flow in buffers loads");
        (graph_dirs(&n.dir), g.flow().id_text())
    });
    assert_eq!(id, "example.yeniNot");
    let added: Vec<&String> = dirs.iter().filter(|d| !before.contains(d)).collect();
    assert_eq!(added, [&n.path("yeni not")]);
}

#[test]
fn a_deleted_file_is_gone() {
    let n = Notes::new("gone");
    assert!(read_needs(&n.path("restore")).unwrap().is_some());
    let mut o = Overlay::on_disk();
    o.delete(&n.path("restore/needs.yaml"));
    o.delete(&n.path("archive/flow.yaml"));
    let (needs, error, dirs) = reading(o, || {
        let needs = read_needs(&n.path("restore")).unwrap();
        let error = read_file(&n.path("archive"), "flow.yaml").unwrap_err().message;
        (needs.is_none(), error, graph_dirs(&n.dir))
    });
    assert!(needs, "restore's needs.yaml is gone");
    // the words a missing file has on the disk
    let missing = std::fs::read(n.path("archive/none.yaml")).unwrap_err();
    assert_eq!(error, read_error(&missing, &n.path("archive/flow.yaml")));
    assert!(error.starts_with("ENOENT: no such file or directory, open '"), "{error}");
    assert!(!dirs.contains(&n.path("archive")), "archive is no graph without its flow.yaml");
    assert!(dirs.contains(&n.path("edit")));
    // the disk still has both
    assert!(Path::new(&n.path("restore/needs.yaml")).exists() && Path::new(&n.path("archive/flow.yaml")).exists());
}

// `check` reads the buffers on every thread it checks graphs on: notes holds three graphs, so on a machine of two
// cores or more each is checked on a thread of its own
#[test]
fn the_check_reads_the_buffers_on_its_threads() {
    let n = Notes::new("check");
    let check = |o: Overlay, out: &str| {
        let args: Vec<String> =
            [n.dir.as_str(), "--strict", "--no-app", "--format", "sarif", "--output", out].map(String::from).into();
        let code = reading(o, || check_main(&args));
        (code, std::fs::read_to_string(out).expect("the SARIF file"))
    };
    let out = format!("{}/out.sarif", n.top);
    let (code, sarif) = check(Overlay::on_disk(), &out);
    assert_eq!(code, 0, "{sarif}");
    let mut o = Overlay::on_disk();
    let flow = n.text("edit/flow.yaml");
    o.put(&n.path("edit/flow.yaml"), flow.replacen("      SAVE: saving", "      SAVE: nowhere", 1));
    let (code, sarif) = check(o, &out);
    assert_eq!(code, 1, "{sarif}");
    assert!(sarif.contains("nowhere"), "the finding names the state the buffer names: {sarif}");
    // the disk's files are as they were
    assert_eq!(n.text("edit/flow.yaml"), flow);
}
