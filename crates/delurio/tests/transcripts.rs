// The golden JSON-RPC transcripts of `delurio lsp` (F(lsp.serve); the desktop plan's §5.1: "golden JSON-RPC
// transcripts hold it, as the CLI's tests hold F(cli.check)"). Each file of `tests/transcripts/` is one walk of the
// flow: what the editor sends, what the server answers and sends, in the order they cross the wire, and what the
// editor writes to the disk between them. The test replays the editor's side against the server over an in-memory
// connection, on a copy of `tests/transcripts/folder` (a frozen project of Turkish and Japanese text, where bytes and
// UTF-16 code units differ), and holds each message the server sends to the transcript's, in order: one more, one
// fewer or one different fails it.
//
// A transcript is JSON:
//
// - `title`: the walk, in words; `reaches`: the states and the transitions of F(lsp.serve) it walks, named as
//   `delurio coverage` names them (`<state>|<event or always>|<alternative>`);
// - `project`: the text of the project's file (`delurio.yaml`) beside the folder's graphs, if it has one; `readOnly`:
//   the folder's files made read-only; `child`: the check child, `delurio` (this crate's binary, as `delurio lsp` starts
//   it) or a stand-in for a child that fails: `out-of-memory` (it says what a check out of its memory says) or `stops`
//   (it exits with no SARIF);
// - `exchange`: in order, `{ "editor": <message> }` (sent), `{ "server": <message> }` (held), `{ "write": <file>,
//   "text": <text> }` or `{ "remove": <file> }` (the editor's own writes, a pull, a branch switch), and last `{ "exit":
//   <code> }`, the server's exit code once the editor has sent `exit`.
//
// A walk whose checks start on a pause (`pauseMs` 50) sets `check.saveOnlyAfterMs` far over what a check takes: a
// loaded machine's slow check would otherwise wait for a save, and the server say so. The bound itself is held by
// `delurio-check`'s tests (`a_part_slower_than_the_bound_runs_on_save_only`).
//
// The texts say `$ROOT` for the folder's copy and `$VERSION` for this crate's version, and a T1 or T2 finding's age is
// `checked <age> ago`, so a transcript holds on any machine and through a release.
//
// `DELURIO_BLESS=1 cargo test -p delurio --test transcripts` writes the server's side again from what the server sends
// now: each editor message is sent, and what comes until the server is quiet (`DELURIO_BLESS_QUIET_MS`, 4000 by
// default) is written after it. Read the diff before it is committed: it is the server's behaviour.
//
// `the_transcripts_walk_every_transition_of_lsp_serve` (by hand, `--ignored`) writes what the transcripts reach as a
// coverage report and holds F(lsp.serve), which is one of delurio's own graphs, to it with `delurio coverage`:
// `DELURIO_LSP_SERVE_FLOW=<the flow's folder>`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::Duration;

use delurio_check::child::Program;
use delurio_core::check::VERSION;
use delurio_lsp::serve;
use lsp_server::{Connection, Message};
use serde_json::{Value, json};

/// how long a message the transcript holds may take: a check child under a loaded machine's other builds
const WAIT: Duration = Duration::from_secs(180);

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/transcripts")
}

fn bless() -> bool {
    std::env::var_os("DELURIO_BLESS").is_some_and(|v| v == "1")
}

fn quiet() -> Duration {
    let ms = std::env::var("DELURIO_BLESS_QUIET_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(4000);
    Duration::from_millis(ms)
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

/// the folder's copy for one transcript: a repository's root (`.git`), the frozen project, its project's file
fn folder(name: &str, transcript: &Value) -> String {
    let root = std::env::temp_dir().join(format!("delurio-transcript-{name}-{}", std::process::id()));
    if root.exists() {
        make_writable(&root);
        std::fs::remove_dir_all(&root).unwrap();
    }
    copy_dir(&dir().join("folder"), &root);
    std::fs::create_dir_all(root.join(".git")).unwrap();
    let root = root.to_string_lossy().into_owned();
    if let Some(project) = transcript.get("project").and_then(Value::as_str) {
        std::fs::write(format!("{root}/delurio.yaml"), placed(project, &root)).unwrap();
    }
    for file in transcript.get("readOnly").and_then(Value::as_array).into_iter().flatten() {
        let path = format!("{root}/{}", file.as_str().unwrap());
        let mut permissions = std::fs::metadata(&path).unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&path, permissions).unwrap();
    }
    root
}

#[allow(clippy::permissions_set_readonly_false)]
fn make_writable(root: &Path) {
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            make_writable(&path);
        } else if let Ok(meta) = std::fs::metadata(&path) {
            let mut permissions = meta.permissions();
            permissions.set_readonly(false);
            let _ = std::fs::set_permissions(&path, permissions);
        }
    }
}

/// a transcript's text on this machine: `$ROOT` the folder's copy, `$VERSION` this crate's version
fn placed(text: &str, root: &str) -> String {
    text.replace("$ROOT", root).replace("$VERSION", VERSION)
}

/// a message's text as a transcript says it: the inverse of `placed`, and a finding's age as `<age>`
fn said(text: &str, root: &str) -> String {
    let text = text.replace(root, "$ROOT").replace(VERSION, "$VERSION");
    // `checked 14 s ago`, `checked 2 min ago`
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(at) = rest.find("checked ") {
        let after = &rest[at + "checked ".len()..];
        let age = after.find(" ago").filter(|end| {
            let words: Vec<&str> = after[..*end].split(' ').collect();
            matches!(words.as_slice(), [n, "s" | "min" | "h"] if n.chars().all(|c| c.is_ascii_digit()))
        });
        match age {
            Some(end) => {
                out.push_str(&rest[..at]);
                out.push_str("checked <age>");
                rest = &after[end..];
            }
            None => {
                out.push_str(&rest[..at + "checked ".len()]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn map_strings(value: &Value, f: &dyn Fn(&str) -> String) -> Value {
    match value {
        Value::String(s) => Value::String(f(s)),
        Value::Array(items) => Value::Array(items.iter().map(|v| map_strings(v, f)).collect()),
        Value::Object(map) => Value::Object(map.iter().map(|(k, v)| (f(k), map_strings(v, f))).collect()),
        other => other.clone(),
    }
}

fn child(transcript: &Value) -> Program {
    let sh = |script: &str| Program { path: "/bin/sh".into(), args: vec!["-c".to_string(), script.to_string()] };
    match transcript.get("child").and_then(Value::as_str).unwrap_or("delurio") {
        "delurio" => Program { path: env!("CARGO_BIN_EXE_delurio").into(), args: vec!["__check".to_string()] },
        // what a check that outgrows its RLIMIT_DATA says as it aborts
        "out-of-memory" => sh("cat >/dev/null; echo 'memory allocation of 1073741824 bytes failed' >&2; exit 134"),
        "stops" => sh("cat >/dev/null; exit 3"),
        other => panic!("no such child: {other}"),
    }
}

struct Run {
    conn: Connection,
    server: Option<JoinHandle<i32>>,
    root: String,
}

impl Run {
    fn start(root: String, program: Program) -> Run {
        let (server, conn) = Connection::memory();
        let handle =
            std::thread::Builder::new().stack_size(256 * 1024 * 1024).spawn(move || serve(&server, program)).unwrap();
        Run { conn, server: Some(handle), root }
    }

    fn send(&self, message: &Value) {
        let text = placed(&message.to_string(), &self.root);
        let message: Message = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
        self.conn.sender.send(message).unwrap();
    }

    /// the next message the server sends, as a transcript says it
    fn next(&self, within: Duration) -> Option<Value> {
        let message = self.conn.receiver.recv_timeout(within).ok()?;
        let mut value = serde_json::to_value(&message).unwrap();
        // what `Message::write` puts on the wire beside it
        value["jsonrpc"] = json!("2.0");
        Some(map_strings(&value, &|s| said(s, &self.root)))
    }

    fn disk(&self, step: &Value) {
        if let Some(file) = step.get("write").and_then(Value::as_str) {
            let text = step.get("text").and_then(Value::as_str).unwrap();
            std::fs::write(format!("{}/{file}", self.root), placed(text, &self.root)).unwrap();
        } else if let Some(file) = step.get("remove").and_then(Value::as_str) {
            std::fs::remove_file(format!("{}/{file}", self.root)).unwrap();
        }
    }

    fn exit(mut self) -> (i32, Vec<Value>) {
        let code = self.server.take().unwrap().join().unwrap();
        let mut more = Vec::new();
        while let Some(m) = self.next(Duration::ZERO) {
            more.push(m);
        }
        (code, more)
    }
}

fn read(name: &str) -> Value {
    let path = dir().join(format!("{name}.json"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap()
}

/// a transcript as its file has it: its keys in the order a reader wants them, the exchange last
fn transcript_text(transcript: &Value) -> String {
    const ORDER: [&str; 6] = ["title", "reaches", "project", "readOnly", "child", "exchange"];
    let map = transcript.as_object().unwrap();
    assert!(map.keys().all(|k| ORDER.contains(&k.as_str())), "a key a transcript does not have: {:?}", map.keys());
    let fields: Vec<String> = ORDER
        .iter()
        .filter_map(|k| map.get(*k).map(|v| format!("  {}: {}", json!(k), pretty(v).replace('\n', "\n  "))))
        .collect();
    format!("{{\n{}\n}}\n", fields.join(",\n"))
}

/// replays the transcript `name`, or writes its server's side again (`DELURIO_BLESS=1`)
fn transcript(name: &str) {
    let mut transcript = read(name);
    let root = folder(name, &transcript);
    let run = Run::start(root.clone(), child(&transcript));
    let exchange = transcript["exchange"].as_array().unwrap().clone();
    let blessing = bless();
    let mut written: Vec<Value> = Vec::new();
    let mut exit = None;
    for (i, step) in exchange.iter().enumerate() {
        if let Some(message) = step.get("editor") {
            run.send(message);
            if blessing {
                written.push(step.clone());
                // what the server sends now, until it is quiet; after `exit`, nothing more is read
                if message.get("method").and_then(Value::as_str) != Some("exit") {
                    while let Some(m) = run.next(quiet()) {
                        written.push(json!({ "server": m }));
                    }
                }
            }
        } else if let Some(expected) = step.get("server") {
            if blessing {
                continue;
            }
            let Some(got) = run.next(WAIT) else {
                panic!(
                    "{name}, step {i}: the server sent nothing in {WAIT:?}; the transcript holds\n{}",
                    pretty(expected)
                )
            };
            assert!(
                got == *expected,
                "{name}, step {i}: the server sent\n{}\nwhere the transcript holds\n{}",
                pretty(&got),
                pretty(expected)
            );
        } else if step.get("write").is_some() || step.get("remove").is_some() {
            run.disk(step);
            if blessing {
                written.push(step.clone());
            }
        } else if let Some(code) = step.get("exit") {
            exit = Some(code.clone());
        } else {
            panic!("{name}, step {i}: not a step of a transcript: {step}");
        }
    }
    let (code, more) = run.exit();
    make_writable(Path::new(&root));
    let _ = std::fs::remove_dir_all(&root);
    if blessing {
        written.push(json!({ "exit": code }));
        transcript["exchange"] = Value::Array(written);
        let path = dir().join(format!("{name}.json"));
        std::fs::write(&path, transcript_text(&transcript)).unwrap();
        return;
    }
    assert!(
        more.is_empty(),
        "{name}: the server sent more than the transcript holds:\n{}",
        pretty(&Value::Array(more))
    );
    assert_eq!(Some(json!(code)), exit, "{name}: the server's exit code");
}

/// every transcript of the folder, by name
fn names() -> BTreeSet<String> {
    std::fs::read_dir(dir())
        .unwrap()
        .filter_map(|e| {
            let name = e.unwrap().file_name().to_string_lossy().into_owned();
            name.strip_suffix(".json").map(str::to_string)
        })
        .collect()
}

macro_rules! transcripts {
    ($($test:ident: $name:literal,)*) => {
        $(
            #[test]
            fn $test() {
                transcript($name);
            }
        )*

        #[test]
        fn every_transcript_is_replayed() {
            let replayed: BTreeSet<String> = [$($name),*].into_iter().map(str::to_string).collect();
            assert_eq!(names(), replayed, "a transcript of tests/transcripts that no test replays, or the other way");
        }
    };
}

transcripts! {
    a_folder_pinned_to_this_version_is_checked_as_one_types_pauses_and_saves: "pinned-type-pause-save",
    the_answers_come_from_the_buffers: "pinned-answers",
    a_rename_writes_every_place_or_says_why_not: "pinned-rename",
    a_folder_with_no_pin_is_served_and_every_finding_says_so: "no-pin",
    a_folder_pinned_to_another_version_gets_only_the_version_to_start: "other-pin",
    the_pin_is_read_again_when_a_pull_changes_it: "pin-pulled",
    a_unit_too_large_to_check_as_one_types_is_checked_on_save: "unit-too-large",
    a_check_that_stops_says_so_and_the_server_serves_on: "check-stops",
}

#[test]
#[ignore = "by hand: F(lsp.serve) is one of delurio's own graphs; DELURIO_LSP_SERVE_FLOW=<its folder>"]
fn the_transcripts_walk_every_transition_of_lsp_serve() {
    let Some(flow) = std::env::var_os("DELURIO_LSP_SERVE_FLOW") else {
        panic!("DELURIO_LSP_SERVE_FLOW=<the folder of F(lsp.serve)>");
    };
    let mut states = BTreeSet::new();
    let mut transitions = BTreeSet::new();
    for name in names() {
        let transcript = read(&name);
        let reaches = &transcript["reaches"];
        states.extend(reaches["states"].as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_string()));
        transitions.extend(reaches["transitions"].as_array().unwrap().iter().map(|t| t.as_str().unwrap().to_string()));
    }
    let report = json!({
        "schema": "delurio-coverage/0",
        "flows": { "delurio.lsp.serve": { "states": states, "transitions": transitions } }
    });
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("lsp-serve-coverage");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(work.join("lsp.serve")).unwrap();
    let file = work.join("coverage.json");
    std::fs::write(&file, pretty(&report)).unwrap();
    // the flow without its needs: while they say `missing`, `coverage` leaves out every state they are evidence of, and
    // these transcripts are what builds them, so the flow is held to them whole
    std::fs::copy(Path::new(&flow).join("flow.yaml"), work.join("lsp.serve/flow.yaml")).unwrap();
    let args = [
        work.join("lsp.serve").to_string_lossy().into_owned(),
        "--report".to_string(),
        file.to_string_lossy().into_owned(),
    ];
    assert_eq!(
        delurio_core::coverage::coverage_main(&args),
        0,
        "F(lsp.serve) has states or transitions no transcript walks"
    );
}
