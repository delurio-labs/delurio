// `delurio lsp` (F(lsp.serve)), driven as an editor drives it, over an in-memory connection, with this crate's binary as
// its check child: its version at `initialize`; findings in three tiers on a Turkish and Japanese flow (T0 as one
// types, T1 on a pause, T2 on save), each saying its tier, and a T2 finding older than the text saying its age and
// moving with its token; a folder with no pin served and every finding saying so; a folder pinned to another version
// served nothing but one message and one finding on the pin's line, then served once the pin is edited to this
// version, with the unsaved text kept; the same folder served for a session, every finding naming both versions, and
// judged by a pinned release that has no server, on save alone; the answers; and a check that runs out of its memory said in one finding while
// the server serves on.

use std::collections::VecDeque;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use delurio_check::child::{Program, Release};
use delurio_core::check::VERSION;
use delurio_lsp::uri::uri_of;
use delurio_lsp::{Judging, serve_as};
use lsp_server::{Connection, Message, Notification, Request, RequestId, Response};
use serde_json::{Value, json};

/// a flow in Turkish and Japanese: its ids break the schema (T0's findings), and `yalnız` is reached by no transition,
/// which only the whole check finds (state-unreachable, T1 and T2)
const FLOW: &str = "schema: delurio-graph/0
kind: flow
id: deneme.düzenle
title: Düzenle 日本語
initial: başla
states:
  başla:
    title: Başla
    on:
      GIT: { target: bitti }
  yalnız:
    title: Yalnız 日本語
    on:
      GERI: { target: başla }
  bitti:
    type: final
    title: Bitti
";

/// `yalnız:` on line 11 (0-based 10): from its third character, six UTF-16 units (seven bytes)
fn yalniz() -> Value {
    json!({ "start": { "line": 10, "character": 2 }, "end": { "line": 10, "character": 8 } })
}

const WAIT: Duration = Duration::from_secs(120);

fn folder(name: &str, files: &[(&str, &str)]) -> String {
    let root = std::env::temp_dir().join(format!("delurio-lsp-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join(".git")).unwrap();
    for (path, text) in files {
        let at = root.join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }
    root.to_string_lossy().into_owned()
}

fn this_binary() -> Program {
    Program { path: env!("CARGO_BIN_EXE_delurio").into(), args: vec!["__check".to_string()] }
}

struct Client {
    conn: Connection,
    server: Option<JoinHandle<i32>>,
    next: i32,
    /// what the server sent that no wait has taken yet
    kept: VecDeque<Message>,
}

impl Client {
    fn start(root: &str, options: Value, program: Program) -> (Client, Value) {
        Client::start_as(root, options, program, json!({}))
    }

    /// `start`, of an editor that says it takes these of delurio's own additions
    fn start_as(root: &str, options: Value, program: Program, experimental: Value) -> (Client, Value) {
        Client::start_judging(root, options, program, experimental, Judging::Pinned)
    }

    fn start_judging(
        root: &str,
        options: Value,
        program: Program,
        experimental: Value,
        judging: Judging,
    ) -> (Client, Value) {
        let (server, client) = Connection::memory();
        let stack = std::thread::Builder::new().stack_size(256 * 1024 * 1024);
        let handle = stack.spawn(move || serve_as(&server, program, judging)).unwrap();
        let mut c = Client { conn: client, server: Some(handle), next: 0, kept: VecDeque::new() };
        let init = c.request(
            "initialize",
            json!({
                "processId": null,
                "rootUri": uri_of(root),
                "capabilities": { "general": { "positionEncodings": ["utf-16"] }, "experimental": experimental },
                "initializationOptions": options,
            }),
        );
        c.notify("initialized", json!({}));
        (c, init.response_result.unwrap())
    }

    fn notify(&self, method: &str, params: Value) {
        self.conn.sender.send(Notification::new(method.to_string(), params).into()).unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Response {
        self.next += 1;
        let id = RequestId::from(self.next);
        self.conn.sender.send(Request::new(id.clone(), method.to_string(), params).into()).unwrap();
        let deadline = Instant::now() + WAIT;
        loop {
            match self.conn.receiver.recv_deadline(deadline).expect("the server answers") {
                Message::Response(r) if r.id == id => return r,
                other => self.kept.push_back(other),
            }
        }
    }

    /// the first notification sent, now or later, that `what` holds; the others stay for later waits
    fn until(&mut self, what: impl Fn(&Notification) -> bool) -> Notification {
        let held = |m: &Message| matches!(m, Message::Notification(n) if what(n));
        if let Some(at) = self.kept.iter().position(held) {
            let Some(Message::Notification(n)) = self.kept.remove(at) else { unreachable!() };
            return n;
        }
        let deadline = Instant::now() + WAIT;
        loop {
            match self.conn.receiver.recv_deadline(deadline) {
                Ok(Message::Notification(n)) if what(&n) => return n,
                Ok(other) => self.kept.push_back(other),
                Err(_) => panic!("no such notification came in {WAIT:?}; the others: {:#?}", self.kept),
            }
        }
    }

    /// the diagnostics of `uri` once `what` holds of them
    fn diagnostics(&mut self, uri: &str, what: impl Fn(&[Value]) -> bool) -> Vec<Value> {
        let n = self.until(|n| {
            n.method == "textDocument/publishDiagnostics"
                && n.params["uri"] == uri
                && what(n.params["diagnostics"].as_array().unwrap())
        });
        n.params["diagnostics"].as_array().unwrap().clone()
    }

    /// whatever the server sent before it answers a request sent now: a notification a former message caused is
    /// sent before that answer
    fn drain(&mut self) -> Vec<Message> {
        self.request(
            "textDocument/hover",
            json!({ "textDocument": { "uri": "file:///nowhere" }, "position": { "line": 0, "character": 0 } }),
        );
        self.kept.drain(..).collect()
    }

    fn open(&self, path: &str, text: &str) {
        self.notify(
            "textDocument/didOpen",
            json!({ "textDocument": { "uri": uri_of(path), "languageId": "yaml", "version": 1, "text": text } }),
        );
    }

    fn change(&self, path: &str, version: i32, range: Value, text: &str) {
        self.notify(
            "textDocument/didChange",
            json!({ "textDocument": { "uri": uri_of(path), "version": version }, "contentChanges": [{ "range": range, "text": text }] }),
        );
    }

    fn shutdown(mut self) -> i32 {
        let r = self.request("shutdown", Value::Null);
        assert!(r.response_result.is_ok());
        self.notify("exit", Value::Null);
        self.server.take().unwrap().join().unwrap()
    }
}

fn codes(diagnostics: &[Value]) -> Vec<&str> {
    diagnostics.iter().map(|d| d["code"].as_str().unwrap()).collect()
}

fn with_code<'a>(diagnostics: &'a [Value], code: &str) -> &'a Value {
    diagnostics.iter().find(|d| d["code"] == code).unwrap_or_else(|| panic!("no {code} in {diagnostics:#?}"))
}

fn at_end_of_line(line: u32, character: u32) -> Value {
    json!({ "start": { "line": line, "character": character }, "end": { "line": line, "character": character } })
}

#[test]
fn a_folder_with_no_pin_is_served_in_tiers_each_saying_so() {
    let root = folder("nopin", &[("g/düzenle-日本語/flow.yaml", FLOW)]);
    let flow = format!("{root}/g/düzenle-日本語/flow.yaml");
    let uri = uri_of(&flow);
    // no pause in this test: T1 waits a minute, so what comes is T0's and T2's
    let (mut c, init) = Client::start(&root, json!({ "check": { "pauseMs": 60000 } }), this_binary());
    assert_eq!(init["serverInfo"], json!({ "name": "delurio", "version": VERSION }));
    assert_eq!(init["capabilities"]["positionEncoding"], "utf-16");

    // T0 on opening: the schema's findings, every one saying the version that gave it and that there is no pin
    c.open(&flow, FLOW);
    let t0 = c.diagnostics(&uri, |d| !d.is_empty());
    assert_eq!(codes(&t0), ["schema"; 5]);
    let label = format!("delurio {VERSION}, no pin T0");
    assert!(t0.iter().all(|d| d["source"] == label.as_str()), "{t0:#?}");
    let named = t0.iter().find(|d| d["message"].as_str().unwrap().contains("\"yalnız\" is not allowed")).unwrap();
    assert_eq!(named["range"], yalniz());

    // T2 on save: the folder's check, which also finds what no one file says
    c.notify("textDocument/didSave", json!({ "textDocument": { "uri": uri } }));
    let t2 = c.diagnostics(&uri, |d| codes(d).contains(&"state-unreachable"));
    let unreachable = with_code(&t2, "state-unreachable");
    assert_eq!(unreachable["source"], format!("delurio {VERSION}, no pin T2"));
    assert_eq!(unreachable["range"], yalniz());
    assert_eq!(unreachable["data"]["stale"], false);
    // T0 gives the schema's findings of the open file: not twice
    assert_eq!(codes(&t2).iter().filter(|c| **c == "schema").count(), 5);

    // a word typed before it on its line: the T2 finding is older than the text, says so, and moves with its token
    c.change(&flow, 2, at_end_of_line(10, 2), "ş");
    let typed = c
        .diagnostics(&uri, |d| codes(d).contains(&"state-unreachable") && d.iter().any(|d| d["data"]["stale"] == true));
    let moved = with_code(&typed, "state-unreachable");
    let message = moved["message"].as_str().unwrap();
    assert!(message.contains("(T2, checked ") && message.ends_with(" ago: the text changed since)"), "{message}");
    assert_eq!(moved["range"]["start"], json!({ "line": 10, "character": 3 }));
    assert_eq!(moved["range"]["end"], json!({ "line": 10, "character": 9 }));
    assert_eq!(c.shutdown(), 0);
}

#[test]
fn a_saved_pin_checks_the_folder_and_an_editor_that_asks_is_told_whether_it_was_checked() {
    let own = format!("delurio: {VERSION}\ngraphs: [g]\n");
    let root = folder("pinsave", &[("delurio.yaml", "delurio: 0.26.0\ngraphs: [g]\n"), ("g/düzenle/flow.yaml", FLOW)]);
    let (pin, flow) = (format!("{root}/delurio.yaml"), format!("{root}/g/düzenle/flow.yaml"));
    let asks = json!({ (delurio_lsp::FOLDER_CHECKS_CAPABILITY): true });
    let (mut c, _) = Client::start_as(&root, json!({}), this_binary(), asks);
    c.open(&pin, "delurio: 0.26.0\ngraphs: [g]\n");

    // the pin is read as it is typed, and nothing is checked yet; saved, it is no other pin than the one read
    let range = json!({ "start": { "line": 0, "character": 9 }, "end": { "line": 0, "character": 15 } });
    c.change(&pin, 2, range, VERSION);
    c.diagnostics(&uri_of(&pin), <[Value]>::is_empty);
    std::fs::write(&pin, own).unwrap();
    c.notify("textDocument/didSave", json!({ "textDocument": { "uri": uri_of(&pin) } }));
    let checked =
        |is: bool| move |n: &Notification| n.method == delurio_lsp::FOLDER_CHECKED && n.params["isChecked"] == is;
    let found = c.diagnostics(&uri_of(&flow), |d| codes(d).contains(&"state-unreachable"));
    assert_eq!(with_code(&found, "state-unreachable")["source"], "delurio T2");
    c.until(checked(true));

    // another pin takes back what was found, and that it was checked
    let range = json!({ "start": { "line": 1, "character": 9 }, "end": { "line": 1, "character": 10 } });
    c.change(&pin, 3, range, "h");
    c.until(checked(false));
    assert_eq!(c.shutdown(), 0);
}

#[test]
fn a_pause_checks_the_unit_being_edited() {
    let root = folder(
        "pause",
        &[("g/düzenle/flow.yaml", FLOW), ("g/başka/flow.yaml", &FLOW.replace("deneme.düzenle", "deneme.baska"))],
    );
    let flow = format!("{root}/g/düzenle/flow.yaml");
    let uri = uri_of(&flow);
    let (mut c, _) = Client::start(&root, json!({ "check.pauseMs": 50 }), this_binary());
    c.open(&flow, FLOW);
    c.diagnostics(&uri, |d| !d.is_empty());
    c.change(&flow, 2, at_end_of_line(17, 0), "# ğ\n");
    let t1 = c.diagnostics(&uri, |d| codes(d).contains(&"state-unreachable"));
    let unreachable = with_code(&t1, "state-unreachable");
    assert_eq!(unreachable["source"], format!("delurio {VERSION}, no pin T1"));
    assert_eq!(unreachable["range"], yalniz());
    assert_eq!(unreachable["data"]["tier"], "T1");
    // the other unit's file is not this unit's check's: nothing of it was published
    let other = uri_of(&format!("{root}/g/başka/flow.yaml"));
    assert!(c.drain().iter().all(|m| !matches!(m, Message::Notification(n) if n.params["uri"] == other.as_str())));
    assert_eq!(c.shutdown(), 0);
}

/// what must exist for `deneme.baska`, one thing not made yet: a gap, which the check says as a note
const NEEDS: &str = "schema: delurio-graph/0
kind: needs
id: deneme.baska
status: proposed
needs:
  - id: not-yet
    need: Something not made yet.
    missing: nobody made it
";

/// the product's list of what is missing, which a gap has to be on
const GAPS: &str = "schema: delurio-graph/0
kind: gaps
id: deneme
status: proposed
gaps:
  deneme.baska: [not-yet]
";

#[test]
fn a_save_checks_its_unit_alone_where_the_client_asks_and_leaves_out_what_it_asks() {
    let plain = FLOW.replace("deneme.düzenle", "deneme.baska");
    let root = folder(
        "save-unit",
        &[("g/needs.gaps.yaml", GAPS), ("g/a/flow.yaml", &plain), ("g/a/needs.yaml", NEEDS), ("g/b/flow.yaml", FLOW)],
    );
    let (flow, needs) = (format!("{root}/g/a/flow.yaml"), format!("{root}/g/a/needs.yaml"));
    let (uri, needs_uri) = (uri_of(&flow), uri_of(&needs));
    let gaps = |m: &[Message]| {
        m.iter()
            .filter(|m| matches!(m, Message::Notification(n) if n.params["uri"] == needs_uri.as_str()))
            .filter(|m| format!("{m:?}").contains("need-gap"))
            .count()
    };
    // no pause in this test: what comes after a save is the save's
    let on_save = |findings: Value| json!({ "check": { "pauseMs": 60000, "onSave": "unit" }, "findings": findings });

    // the saved file's part alone, its gap said
    let (mut c, _) = Client::start(&root, on_save(json!({})), this_binary());
    c.open(&flow, &plain);
    c.notify("textDocument/didSave", json!({ "textDocument": { "uri": uri } }));
    let t1 = c.diagnostics(&uri, |d| codes(d).contains(&"state-unreachable"));
    assert_eq!(with_code(&t1, "state-unreachable")["data"]["tier"], "T1");
    c.diagnostics(&needs_uri, |d| codes(d).contains(&"need-gap"));
    let other = uri_of(&format!("{root}/g/b/flow.yaml"));
    assert!(c.drain().iter().all(|m| !matches!(m, Message::Notification(n) if n.params["uri"] == other.as_str())));
    assert_eq!(c.shutdown(), 0);

    // no note, and a finding older than the text is taken back rather than said again with its age
    let (mut c, _) = Client::start(&root, on_save(json!({ "least": "warning", "stale": "hide" })), this_binary());
    c.open(&flow, &plain);
    c.notify("textDocument/didSave", json!({ "textDocument": { "uri": uri } }));
    c.diagnostics(&uri, |d| codes(d).contains(&"state-unreachable"));
    c.change(&flow, 2, at_end_of_line(17, 0), "# ğ\n");
    let typed = c.diagnostics(&uri, |d| !codes(d).contains(&"state-unreachable"));
    assert!(codes(&typed).iter().all(|c| *c == "schema"), "{typed:#?}");
    // and comes back once its check has read the text
    c.notify("textDocument/didSave", json!({ "textDocument": { "uri": uri } }));
    let again = c.diagnostics(&uri, |d| codes(d).contains(&"state-unreachable"));
    assert_eq!(with_code(&again, "state-unreachable")["data"]["stale"], false);
    assert_eq!(gaps(&c.drain()), 0);
    assert_eq!(c.shutdown(), 0);

    // a word the setting does not have is said, and its default holds
    let (mut c, _) = Client::start(&root, json!({ "check.onSave": "file" }), this_binary());
    let said = c.until(|n| n.method == "window/logMessage" && n.params.to_string().contains("check.onSave"));
    assert_eq!(said.params["message"], "check.onSave \"file\" is none of folder, unit: folder holds");
    assert_eq!(c.shutdown(), 0);
}

#[test]
fn a_folder_pinned_to_another_version_gets_only_the_version_to_start_until_the_pin_changes() {
    let root = folder("other", &[("delurio.yaml", "delurio: 0.26.0\ngraphs: [g]\n"), ("g/düzenle/flow.yaml", FLOW)]);
    let pin = format!("{root}/delurio.yaml");
    let flow = format!("{root}/g/düzenle/flow.yaml");
    let (mut c, _) = Client::start(&root, json!({}), this_binary());
    let said = c.until(|n| n.method == "window/showMessage");
    let words = format!("this folder pins 0.26.0; this server is {VERSION}: start the pinned version's server");
    assert!(said.params["message"].as_str().unwrap().starts_with(&words), "{said:?}");
    let on_pin = c.diagnostics(&uri_of(&pin), |d| !d.is_empty());
    assert_eq!(on_pin.len(), 1);
    assert_eq!(on_pin[0]["code"], "pin");
    assert_eq!(on_pin[0]["range"]["start"], json!({ "line": 0, "character": 0 }));
    assert!(on_pin[0]["message"].as_str().unwrap().starts_with(&words));

    // its files: no finding, and empty answers
    let unsaved = FLOW.replace("    title: Bitti\n", "    title: Bitti\n  yeni日本:\n    title: Yeni\n");
    c.open(&flow, &unsaved);
    let asked = c.request(
        "textDocument/definition",
        json!({ "textDocument": { "uri": uri_of(&flow) }, "position": { "line": 9, "character": 22 } }),
    );
    assert_eq!(asked.response_result.unwrap(), Value::Null);
    assert!(
        c.drain()
            .iter()
            .all(|m| !matches!(m, Message::Notification(n) if n.method == "textDocument/publishDiagnostics"))
    );

    // the pin edited to this version: the folder is served, from the unsaved text
    c.open(&pin, "delurio: 0.26.0\ngraphs: [g]\n");
    let range = json!({ "start": { "line": 0, "character": 9 }, "end": { "line": 0, "character": 15 } });
    c.notify(
        "textDocument/didChange",
        json!({ "textDocument": { "uri": uri_of(&pin), "version": 2 }, "contentChanges": [{ "range": range, "text": VERSION }] }),
    );
    c.diagnostics(&uri_of(&pin), <[Value]>::is_empty);
    let served = c.diagnostics(&uri_of(&flow), |d| !d.is_empty());
    assert!(served.iter().any(|d| d["message"].as_str().unwrap().contains("\"yeni日本\"")), "{served:#?}");
    assert!(served.iter().all(|d| d["source"] == "delurio T0"));
    assert_eq!(c.shutdown(), 0);
}

/// whether it is a notification of this method
fn said(message: &Message, method: &str) -> bool {
    matches!(message, Message::Notification(n) if n.method == method)
}

#[test]
fn a_folder_pinned_to_another_version_is_served_for_a_session_and_every_finding_says_so() {
    let root = folder("session", &[("delurio.yaml", "delurio: 0.27.0\ngraphs: [.]\n"), ("deneme/flow.yaml", FLOW)]);
    let flow = format!("{root}/deneme/flow.yaml");
    let uri = uri_of(&flow);
    let (mut c, _) = Client::start_judging(&root, json!({}), this_binary(), json!({}), Judging::ThisSession);
    c.open(&flow, FLOW);
    let t0 = c.diagnostics(&uri, |d| !d.is_empty());
    assert!(t0.iter().all(|d| d["source"] == format!("delurio {VERSION}, not the pinned 0.27.0 T0")), "{t0:#?}");
    c.notify("textDocument/didSave", json!({ "textDocument": { "uri": uri } }));
    let t2 = c.diagnostics(&uri, |d| codes(d).contains(&"state-unreachable"));
    let source = &with_code(&t2, "state-unreachable")["source"];
    assert_eq!(source, &format!("delurio {VERSION}, not the pinned 0.27.0 T2"));
    assert!(!c.drain().iter().any(|m| said(m, "window/showMessage")), "nothing is refused");
    assert_eq!(c.shutdown(), 0);
}

/// A release's binary: a script that writes down what it is asked, then runs this one's check in its place, whose
/// SARIF says the release's version as `says`.
#[cfg(unix)]
fn release(root: &str, version: &str, says: &str) -> Release {
    use std::os::unix::fs::PermissionsExt;
    let binary = std::path::Path::new(root).join("release.sh");
    let this = env!("CARGO_BIN_EXE_delurio");
    let script = format!(
        "#!/bin/sh\necho \"$@\" >> \"$0.asked\"\n\"{this}\" \"$@\" --no-switch 2>/dev/null \
         | sed 's/\"version\": \"{VERSION}\"/\"version\": \"{says}\"/'\n"
    );
    std::fs::write(&binary, script).unwrap();
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).unwrap();
    Release { version: version.to_string(), binary: "/bin/sh".into(), args: vec![binary.to_str().unwrap().to_string()] }
}

#[cfg(unix)]
#[test]
fn a_release_with_no_server_judges_on_save_alone() {
    for (version, last) in [("0.26.1", ""), ("0.27.0", " --no-switch")] {
        let files = [
            ("delurio.yaml", &*format!("delurio: {version}\ngraphs: [.]\ncheck: {{ strict: true }}\n")),
            ("deneme/flow.yaml", FLOW),
        ];
        let root = folder("on-save", &files);
        let flow = format!("{root}/deneme/flow.yaml");
        let uri = uri_of(&flow);
        let judging = Judging::OnSave(release(&root, version, version));
        let options = json!({ "check.pauseMs": 0 });
        let (mut c, _) = Client::start_judging(&root, options, this_binary(), json!({}), judging);
        c.open(&flow, FLOW);
        c.change(&flow, 2, at_end_of_line(2, 0), "# ğ\n");
        // the answers are there, and no finding of this version's
        let asked = json!({ "textDocument": { "uri": uri } });
        let outline = c.request("textDocument/documentSymbol", asked.clone()).response_result.unwrap();
        assert!(!outline.as_array().unwrap().is_empty());
        std::thread::sleep(Duration::from_millis(300));
        let sent = c.drain();
        assert!(!sent.iter().any(|m| said(m, "textDocument/publishDiagnostics")), "{sent:#?}");

        // a save has the release check the saved files
        std::fs::write(&flow, FLOW.replacen("kind: flow\n", "kind: flow\n# ğ\n", 1)).unwrap();
        c.notify("textDocument/didSave", asked);
        let t2 = c.diagnostics(&uri, |d| !d.is_empty());
        assert!(t2.iter().all(|d| d["source"] == "delurio T2"), "{t2:#?}");
        assert!(codes(&t2).contains(&"schema"), "its schema findings come from it too: {t2:#?}");
        assert_eq!(with_code(&t2, "state-unreachable")["range"]["start"]["line"], json!(11));
        let asked = std::fs::read_to_string(format!("{root}/release.sh.asked")).unwrap();
        assert_eq!(asked, format!("check {root} --format sarif --strict --app {root}{last}\n"));
        assert_eq!(c.shutdown(), 0);
    }
}

#[cfg(unix)]
#[test]
fn a_binary_that_is_not_the_pinned_release_gives_no_finding_of_its_own() {
    let root = folder("not-it", &[("delurio.yaml", "delurio: 0.27.0\ngraphs: [.]\n"), ("deneme/flow.yaml", FLOW)]);
    let flow = format!("{root}/deneme/flow.yaml");
    let uri = uri_of(&flow);
    let judging = Judging::OnSave(release(&root, "0.27.0", "0.26.0"));
    let (mut c, _) = Client::start_judging(&root, json!({}), this_binary(), json!({}), judging);
    c.open(&flow, FLOW);
    c.notify("textDocument/didSave", json!({ "textDocument": { "uri": uri } }));
    let found = c.diagnostics(&uri, |d| !d.is_empty());
    assert_eq!(codes(&found), ["CHECK_FAILED"]);
    assert_eq!(found[0]["message"], "what is kept as the pinned release says it is 0.26.0");
    assert_eq!(c.shutdown(), 0);
}

#[test]
fn the_answers_come_from_the_buffers() {
    let root = folder(
        "answers",
        &[("delurio.yaml", &format!("delurio: {VERSION}\ngraphs: [g]\n")), ("g/düzenle/flow.yaml", FLOW)],
    );
    let flow = format!("{root}/g/düzenle/flow.yaml");
    let uri = uri_of(&flow);
    let (mut c, _) = Client::start(&root, json!({}), this_binary());
    c.open(&flow, FLOW);
    // `bitti` after `target: ` on line 10 (0-based 9) goes to its state's key, line 15 (0-based 14)
    let at = |line: u32, character: u32| json!({ "textDocument": { "uri": uri }, "position": { "line": line, "character": character } });
    let definition = c.request("textDocument/definition", at(9, 22)).response_result.unwrap();
    assert_eq!(
        definition,
        json!([{ "uri": uri, "range": { "start": { "line": 14, "character": 2 }, "end": { "line": 14, "character": 7 } } }])
    );
    let mut references = at(14, 3);
    references["context"] = json!({ "includeDeclaration": true });
    assert_eq!(c.request("textDocument/references", references).response_result.unwrap().as_array().unwrap().len(), 2);
    let hover = c.request("textDocument/hover", at(9, 22)).response_result.unwrap();
    assert!(hover["contents"]["value"].as_str().unwrap().contains("Bitti"), "{hover}");
    let outline =
        c.request("textDocument/documentSymbol", json!({ "textDocument": { "uri": uri } })).response_result.unwrap();
    let names: Vec<&str> = outline.as_array().unwrap().iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["başla", "yalnız", "bitti"]);
    let completion = c.request("textDocument/completion", at(9, 22)).response_result.unwrap();
    assert!(completion["items"].as_array().unwrap().iter().any(|i| i["label"] == "bitti"), "{completion}");
    let prepared = c.request("textDocument/prepareRename", at(9, 22)).response_result.unwrap();
    assert_eq!(prepared["placeholder"], "bitti");
    let mut renamed = at(9, 22);
    renamed["newName"] = json!("done");
    let edit = c.request("textDocument/rename", renamed).response_result.unwrap();
    assert_eq!(edit["changes"][&uri].as_array().unwrap().len(), 2, "{edit}");
    let model = c.request("delurio/model", at(9, 22)).response_result.unwrap();
    assert_eq!(model["states"].as_array().unwrap().len(), 3);
    assert_eq!(model["at"], "bitti");
    assert_eq!(model["states"][2]["place"]["uri"], uri.as_str());
    assert_eq!(c.request("delurio/nothing", json!({})).response_result.unwrap_err().code, -32601);
    assert_eq!(c.shutdown(), 0);
}

#[test]
fn an_outline_says_each_kind_in_the_graphs_words_to_an_editor_that_asks() {
    let root = folder(
        "kinds",
        &[("delurio.yaml", &format!("delurio: {VERSION}\ngraphs: [g]\n")), ("g/düzenle/flow.yaml", FLOW)],
    );
    let flow = format!("{root}/g/düzenle/flow.yaml");
    let asks = json!({ (delurio_lsp::KINDS_CAPABILITY): true });
    for (experimental, kind) in [(asks, Some("state")), (json!({}), None)] {
        let (mut c, _) = Client::start_as(&root, json!({}), this_binary(), experimental);
        c.open(&flow, FLOW);
        let of = json!({ "textDocument": { "uri": uri_of(&flow) } });
        let outline = c.request("textDocument/documentSymbol", of).response_result.unwrap();
        assert_eq!(outline[0]["delurioKind"].as_str(), kind, "{outline}");
        assert_eq!(c.shutdown(), 0);
    }
}

#[cfg(unix)]
#[test]
fn a_check_that_runs_out_of_memory_says_so_and_the_server_serves_on() {
    let root = folder("toolarge", &[("g/düzenle/flow.yaml", FLOW)]);
    let flow = format!("{root}/g/düzenle/flow.yaml");
    let uri = uri_of(&flow);
    // a child that aborts as a check out of its memory does
    let script = "cat >/dev/null; echo 'memory allocation of 1073741824 bytes failed' >&2; exit 134";
    let program = Program { path: "/bin/sh".into(), args: vec!["-c".to_string(), script.to_string()] };
    let (mut c, _) = Client::start(&root, json!({ "check.pauseMs": 50, "check.unitMemoryMb": 1024 }), program);
    c.open(&flow, FLOW);
    c.change(&flow, 2, at_end_of_line(17, 0), "# ı\n");
    let said = c.diagnostics(&uri, |d| codes(d).contains(&"CHECK_TOO_LARGE"));
    let too_large = with_code(&said, "CHECK_TOO_LARGE");
    assert_eq!(
        too_large["message"],
        "CHECK_TOO_LARGE: this check needs more memory than its 1,024 MB: raise the setting check.unitMemoryMb"
    );
    assert_eq!(too_large["range"]["start"], json!({ "line": 0, "character": 0 }));
    // the next pause: the unit is checked on save only, and the editor's log says so once
    c.change(&flow, 3, at_end_of_line(18, 0), "# İ\n");
    let log =
        c.until(|n| n.method == "window/logMessage" && n.params["message"].as_str().unwrap().contains("on save only"));
    assert!(log.params["message"].as_str().unwrap().contains("CHECK_TOO_LARGE"));
    let hover = c.request(
        "textDocument/hover",
        json!({ "textDocument": { "uri": uri }, "position": { "line": 9, "character": 22 } }),
    );
    assert!(hover.response_result.unwrap()["contents"].is_object());
    assert_eq!(c.shutdown(), 0);
}

#[test]
fn the_pin_is_read_again_when_its_file_changes_on_the_disk() {
    let own = format!("delurio: {VERSION}\ngraphs: [g]\n");
    let root = folder("pull", &[("delurio.yaml", &own), ("g/düzenle/flow.yaml", FLOW)]);
    let pin = format!("{root}/delurio.yaml");
    let flow = format!("{root}/g/düzenle/flow.yaml");
    let uri = uri_of(&flow);
    let (mut c, _) = Client::start(&root, json!({}), this_binary());
    c.open(&flow, FLOW);
    let own_t0 = c.diagnostics(&uri, |d| !d.is_empty());
    assert!(own_t0.iter().all(|d| d["source"] == "delurio T0"));
    let watched = |c: &Client, kind: u32| {
        c.notify("workspace/didChangeWatchedFiles", json!({ "changes": [{ "uri": uri_of(&pin), "type": kind }] }));
    };

    // a pull pins another version: the folder's findings are taken back, and the version to start is said
    std::fs::write(&pin, "delurio: 0.26.0\ngraphs: [g]\n").unwrap();
    watched(&c, 2);
    c.until(|n| n.method == "window/showMessage" && n.params["message"].as_str().unwrap().contains("pins 0.26.0"));
    c.diagnostics(&uri, <[Value]>::is_empty);
    assert_eq!(codes(&c.diagnostics(&uri_of(&pin), |d| !d.is_empty())), ["pin"]);

    // a project's file that cannot be read: its error, and no version checks the folder
    std::fs::write(&pin, "delurio: [\n").unwrap();
    watched(&c, 2);
    let broken = c.diagnostics(&uri_of(&pin), |d| codes(d) == ["load"]);
    assert!(broken[0]["message"].as_str().unwrap().contains("its pin cannot be read"), "{broken:#?}");

    // the file deleted: no pin; the folder is served with this version, and every finding says so; the buffer stayed
    std::fs::remove_file(&pin).unwrap();
    watched(&c, 3);
    c.diagnostics(&uri_of(&pin), <[Value]>::is_empty);
    let unpinned = c.diagnostics(&uri, |d| !d.is_empty());
    let label = format!("delurio {VERSION}, no pin T0");
    assert!(unpinned.iter().all(|d| d["source"] == label.as_str()), "{unpinned:#?}");
    assert_eq!(unpinned.len(), own_t0.len());
    assert_eq!(c.shutdown(), 0);
}

#[test]
fn a_folder_moved_on_the_disk_takes_its_names_along() {
    let user = "schema: delurio-graph/0\nkind: ui\nid: deneme.düzenle.ui\nflow: deneme.düzenle\nnodes: {}\n";
    let root = folder("moved", &[("g/düzenle/flow.yaml", FLOW), ("g/ekran/ui.yaml", user)]);
    let (old, new) = (format!("{root}/g/düzenle"), format!("{root}/g/değiştir"));
    let ui = format!("{root}/g/ekran/ui.yaml");
    let (mut c, _) = Client::start(&root, json!({}), this_binary());
    c.open(&ui, user);
    let given_in = |c: &mut Client| {
        let asked = json!({ "textDocument": { "uri": uri_of(&ui) }, "position": { "line": 3, "character": 8 } });
        c.request("textDocument/definition", asked).response_result.unwrap()[0]["uri"].clone()
    };
    assert_eq!(given_in(&mut c), uri_of(&format!("{old}/flow.yaml")));

    // an editor names the folders alone
    std::fs::rename(&old, &new).unwrap();
    c.notify(
        "workspace/didChangeWatchedFiles",
        json!({ "changes": [{ "uri": uri_of(&old), "type": 3 }, { "uri": uri_of(&new), "type": 1 }] }),
    );
    assert_eq!(given_in(&mut c), uri_of(&format!("{new}/flow.yaml")));
    assert_eq!(c.shutdown(), 0);
}
