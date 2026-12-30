//! `delurio lsp`: the language server of delurio-graph/0, over stdio (F(lsp.serve); the desktop plan's §5.1 and §5.3).
//! The person's editor or agent starts it and speaks the Language Server Protocol to it; it answers from the folder
//! with the editor's unsaved buffers laid over it (delurio-lang's `Workspace`), in the version its pin names.
//!
//! - **Its version** is `serverInfo`'s, delurio-core's (`server-names-its-version`); positions are UTF-16 code units,
//!   LSP's default (`places-right-in-every-script`).
//! - **The pin** (`pin`): a folder pinned to this version, or to none, is served; with none, every finding says so and
//!   names the version that gave it (`unpinned-findings-say-so`). A folder pinned to another version gets one
//!   `window/showMessage` and one finding on the pin's line, and nothing else (`other-pin-names-the-version-to-start`).
//!   An edit of the project's file, or a change of it on the disk, reads the pin again; the buffers stay
//!   (`pin-changes-are-followed`).
//! - **Findings in three tiers** (`findings`): T0 on every change, in this process (delurio-lang's `T0`: the file's own
//!   findings and its flow folder's load); T1 on a pause in typing, the check of the part being edited in a child
//!   (delurio-check's `Checks`, held to its memory: `a-check-never-takes-the-server-down`); T2 on save, the folder's
//!   check in a child. A check's result is kept by the texts it read (`cache`), and a child's SARIF is read back and
//!   placed on ranges in the text it read. A T1 or T2 finding older than the text says its tier and its age
//!   (`stale-findings-say-their-age`).
//! - **What it is held to** (`Judging`): the pin, unless the editor that starts it says otherwise, as only the desktop
//!   does: a folder pinned to another version is served for a session, every finding saying which version gave it and
//!   which is pinned; or it is judged by the pinned release's own check on save, where that release has no server.
//! - **Answers** (`serving`'s ASK and RENAME): definition, references, hover, the outline, completion (with
//!   `completionItem/resolve`), rename with `prepareRename`, and the views' `delurio/model` and `delurio/screens`, each
//!   delurio-lang's.

mod findings;
mod pin;
pub mod uri;

use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, select, unbounded};
use lsp_server::{Connection, ErrorCode, Message, Notification, Request, RequestId, Response, ResponseError};
use serde_json::{Value, json};

use delurio_check::cache::{Cache, Key};
use delurio_check::checks::{Checks, Done, Finished, SaveOnly, Started, Why};
use delurio_check::child::{
    FOLDER_MEMORY_SETTING, FOLDER_THREADS_SETTING, Limits, Outcome, Program, Release, SAVE_ONLY_SETTING,
    UNIT_MEMORY_SETTING, thousands,
};
use delurio_check::plan::{Part, Plan, Reads};
use delurio_check::request::{Buffers, Request as CheckRequest, Settings};
use delurio_core::check::{Level, VERSION};
use delurio_core::nodepath::{basename, cwd, dirname, join2};
use delurio_core::sources::{self, Disk, Sources};
use delurio_lang::complete::{self, Item, What};
use delurio_lang::workspace::{Change, key};
use delurio_lang::{Age, Encoding, Index, Kind, Position, Range, Snapshot, T0, Tier, Workspace};
use delurio_lang::{find, hover, outline, rename, views};

use findings::{Findings, Tiered};
use pin::Pin;
use uri::{path_of, uri_of};

pub const LSP_USAGE: &str = "  delurio lsp [--stdio]
    the language server of delurio-graph/0 over stdio, for an editor or an agent: findings as one types (T0), on a
    pause (T1, the unit's check) and on save (T2, the folder's), definition, references, hover, the outline, completion
    and rename; a folder pinned to another release is served nothing but the release to start";

/// the setting that says how long typing must pause before the unit's check runs (T1), in ms
pub const PAUSE_SETTING: &str = "check.pauseMs";
/// how long typing must pause before the unit's check runs, unless the setting says otherwise
const PAUSE: Duration = Duration::from_millis(500);
/// the setting that says what a save checks: `folder`, the whole folder (T2), or `unit`, the part the saved file is of
/// (T1), for an agent that saves at every edit, where the folder's check would run each time
pub const ON_SAVE_SETTING: &str = "check.onSave";
/// the setting that says the least level a finding is published at: `note`, `warning` or `error`
pub const LEAST_SETTING: &str = "findings.least";
/// the setting that says what becomes of a finding older than the text: `age`, it says its age in its words, or
/// `hide`, it is left out until its check has read the text as it is, for a client that reads each new wording as a
/// new finding
pub const STALE_SETTING: &str = "findings.stale";
/// what an editor says at `initialize`, under its capabilities' `experimental`, to be given a finding's age apart from
/// its words (`findings`)
pub const AGES_CAPABILITY: &str = "delurioFindingAges";

/// the experimental client capability of an editor that says what each name of an outline is in the graphs' own words:
/// each symbol then has `delurioKind` ("state", "guard"), since LSP's kinds have no such words and give two of them the
/// same number
pub const KINDS_CAPABILITY: &str = "delurioSymbolKinds";
/// the experimental client capability of an editor that says whether the folder was checked: a check that finds nothing
/// publishes nothing, so the editor is sent `FOLDER_CHECKED`
pub const FOLDER_CHECKS_CAPABILITY: &str = "delurioFolderChecks";
/// the notification of whether what is published holds what the whole folder's check found (T2): `isChecked` is true once
/// such a check ended, and false again when the pin changed and what was found went with it
pub const FOLDER_CHECKED: &str = "delurio/folderChecked";
/// the least memory a check child is given: under it the child cannot even be started (the kernel ends an `execve`
/// that cannot map the binary with SIGSEGV), so a setting below it is not taken
pub const MIN_MEMORY_MB: u64 = 256;
/// the stack of the thread that prepares a check: it reads YAML as the check does, on the check's stack
const STACK: usize = 256 * 1024 * 1024;
/// the positions the server speaks: LSP's default (F(lsp.serve) `starting`)
const ENC: Encoding = Encoding::Utf16;

/// `delurio lsp`: serves an editor over stdio until it shuts the server down; the exit code. `program` is how a check
/// child of this process is started (`check_program`).
pub fn lsp_main(args: &[String], program: Program) -> i32 {
    if let Some(other) = args.iter().find(|a| *a != "--stdio") {
        eprintln!("delurio lsp: {other} is not a flag of it\n{LSP_USAGE}");
        return 1;
    }
    let (connection, io) = Connection::stdio();
    let code = serve(&connection, program);
    drop(connection);
    let _ = io.join();
    code
}

/// how this process starts a check child: itself, with the words it was started with before `args` (none for the
/// binary; under Node, the npm package's script and Node's own flags), then `__check`
pub fn check_program(args: &[String]) -> Program {
    let fallback = || Program::this().unwrap_or(Program { path: "delurio".into(), args: vec!["__check".to_string()] });
    let Ok(path) = std::env::current_exe() else { return fallback() };
    let mut argv: Vec<String> = std::env::args_os().map(|a| a.to_string_lossy().into_owned()).collect();
    // a library Node loads on musl is not given the process's words: Linux keeps them
    if argv.is_empty()
        && let Ok(line) = std::fs::read("/proc/self/cmdline")
    {
        argv = line
            .split(|b| *b == 0)
            .filter(|w| !w.is_empty())
            .map(|w| String::from_utf8_lossy(w).into_owned())
            .collect();
    }
    let before = argv.len().saturating_sub(args.len());
    if before == 0 || argv[before..] != *args {
        return fallback();
    }
    let mut words: Vec<String> = argv[1..before].to_vec();
    words.push("__check".to_string());
    Program { path, args: words }
}

/// Which version's findings the server gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Judging {
    /// this version's, in a folder that pins it or pins none; a folder pinned to another is not served
    Pinned,
    /// this version's in a folder pinned to another too, as its person asked for this session: every finding then names
    /// both versions
    ThisSession,
    /// those of this release alone, which the folder pins and which has no server: its own check on save, and nothing
    /// as one types. The answers are this version's, which judge nothing.
    OnSave(Release),
}

/// serves an editor on `connection` from its `initialize` to its `exit`: 0 after a `shutdown`, else 1
pub fn serve(connection: &Connection, program: Program) -> i32 {
    serve_as(connection, program, Judging::Pinned)
}

/// The same, the folder judged as `judging` says.
pub fn serve_as(connection: &Connection, program: Program, judging: Judging) -> i32 {
    let (id, params) = match connection.initialize_start() {
        Ok(started) => started,
        Err(e) => {
            eprintln!("delurio lsp: {e}");
            return 1;
        }
    };
    let init = Init::of(&params);
    if let Err(e) = connection.initialize_finish(id, initialize_result()) {
        eprintln!("delurio lsp: {e}");
        return 1;
    }
    let mut server = Server::new(connection, init, program, judging);
    server.start();
    server.run()
}

/// what the server answers `initialize` with (F(lsp.serve) `starting`'s response)
fn initialize_result() -> Value {
    json!({
        "capabilities": {
            "positionEncoding": "utf-16",
            "textDocumentSync": { "openClose": true, "change": 2, "save": { "includeText": false } },
            "definitionProvider": true,
            "referencesProvider": true,
            "hoverProvider": true,
            "documentSymbolProvider": true,
            "completionProvider": { "resolveProvider": true, "triggerCharacters": [":", " ", "."] },
            "renameProvider": { "prepareProvider": true },
            "experimental": { "delurio": { "modelVersion": views::MODEL_VERSION } }
        },
        "serverInfo": { "name": "delurio", "version": VERSION }
    })
}

/// what the editor said at `initialize`
struct Init {
    /// the workspace folder, absolute
    folder: String,
    /// whether it lets the server ask it to watch files (`workspace/didChangeWatchedFiles`'s dynamic registration)
    watch: bool,
    /// whether it says a finding's age itself (`AGES_CAPABILITY`)
    ages_apart: bool,
    /// whether it takes a symbol's kind in the graphs' words (`KINDS_CAPABILITY`)
    kinds: bool,
    /// whether it is told that the folder was checked (`FOLDER_CHECKS_CAPABILITY`)
    folder_checks: bool,
    limits: Limits,
    pause: Duration,
    /// whether a save checks the saved file's part alone (`ON_SAVE_SETTING`)
    save_unit: bool,
    /// the least level published (`LEAST_SETTING`)
    least: Level,
    /// whether a finding older than the text is left out (`STALE_SETTING`)
    hide_stale: bool,
    /// what the server says of the settings it did not take, once it has started
    said: Vec<String>,
}

impl Init {
    fn of(params: &Value) -> Init {
        let folder = params
            .pointer("/workspaceFolders/0/uri")
            .and_then(Value::as_str)
            .or_else(|| params.get("rootUri").and_then(Value::as_str))
            .and_then(path_of)
            .or_else(|| params.get("rootPath").and_then(Value::as_str).map(key))
            .unwrap_or_else(cwd);
        let watch = params
            .pointer("/capabilities/workspace/didChangeWatchedFiles/dynamicRegistration")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let asks_for = |capability: &str| {
            let said = params.pointer(&format!("/capabilities/experimental/{capability}"));
            said.and_then(Value::as_bool).unwrap_or(false)
        };
        let (ages_apart, kinds) = (asks_for(AGES_CAPABILITY), asks_for(KINDS_CAPABILITY));
        let folder_checks = asks_for(FOLDER_CHECKS_CAPABILITY);
        let options = params.get("initializationOptions").cloned().unwrap_or(Value::Null);
        // a setting by its name (`check.unitMemoryMb`), or nested (`{ check: { unitMemoryMb } }`)
        let given = |name: &str| {
            options
                .get(name)
                .or_else(|| options.pointer(&format!("/{}", name.replace('.', "/"))))
                .filter(|v| !v.is_null())
        };
        let setting = |name: &str| given(name).and_then(Value::as_u64);
        let mut limits = Limits::default();
        let mut said = Vec::new();
        // a memory too small for any check to start in is not taken (an editor's setting left unset may come as 0)
        let mut memory = |name: &str, default: u64| match setting(name) {
            Some(mb) if mb < MIN_MEMORY_MB => {
                said.push(format!(
                    "{name} {mb} is under {MIN_MEMORY_MB} MB, where no check can start: {} MB holds",
                    thousands(default)
                ));
                default
            }
            Some(mb) => mb,
            None => default,
        };
        limits.unit_memory_mb = memory(UNIT_MEMORY_SETTING, limits.unit_memory_mb);
        limits.folder_memory_mb = memory(FOLDER_MEMORY_SETTING, limits.folder_memory_mb);
        if let Some(threads) = setting(FOLDER_THREADS_SETTING).and_then(|t| u32::try_from(t).ok()) {
            limits.folder_threads = threads.max(1);
        }
        if let Some(ms) = setting(SAVE_ONLY_SETTING) {
            limits.save_only_after = Duration::from_millis(ms);
        }
        let pause = setting(PAUSE_SETTING).map_or(PAUSE, Duration::from_millis);
        // which of its words a setting has, the first where it is not given or has another
        let mut word = |name: &str, words: &[&str]| -> usize {
            let Some(v) = given(name) else { return 0 };
            words.iter().position(|w| v.as_str() == Some(w)).unwrap_or_else(|| {
                said.push(format!("{name} {v} is none of {}: {} holds", words.join(", "), words[0]));
                0
            })
        };
        let save_unit = word(ON_SAVE_SETTING, &["folder", "unit"]) == 1;
        let least = [Level::Note, Level::Warning, Level::Error][word(LEAST_SETTING, &["note", "warning", "error"])];
        let hide_stale = word(STALE_SETTING, &["age", "hide"]) == 1;
        Init { folder, watch, ages_apart, kinds, folder_checks, limits, pause, save_unit, least, hide_stale, said }
    }
}

/// a check a child runs for the server
struct Pending {
    key: Key,
    /// the buffers it read, and when
    snap: Snapshot,
    age: Age,
    /// the file it was asked for: where a check that gave no findings says why
    file: String,
}

/// what a check is asked with, a pause's (T1) or a save's (T2): on a large folder that reads and hashes hundreds of
/// files, so a thread of its own does it (`Server::prepare`) and no key waits for it
struct Prepared {
    /// which of the checks being prepared it is (`Server::preparing`)
    id: u64,
    asked: Asked,
    snap: Snapshot,
    age: Age,
    file: String,
    /// what asked for it
    why: Why,
}

enum Asked {
    /// T1: how the folder is checked as its buffers are, and the part that gives the file's findings, what its check
    /// reads, its request and its key; None where the file is of no part
    Part(Plan, Option<(Part, Reads, CheckRequest, Key)>),
    /// T2: the request and the key of the folder's check on its saved files
    Folder(CheckRequest, Key),
}

/// a check being prepared
struct Preparing {
    tier: Tier,
    /// the files whose text changed since it began
    changed: BTreeSet<String>,
}

enum Event {
    Message(Message),
    Prepared(Box<Prepared>),
    Done(Done),
    Pause,
    Gone,
}

struct Server<'c> {
    connection: &'c Connection,
    folder: String,
    watch: bool,
    kinds: bool,
    folder_checks: bool,
    /// whether a check of the whole folder ended since the pin was read
    folder_checked: bool,
    program: Program,
    judging: Judging,
    limits: Limits,
    pause_after: Duration,
    save_unit: bool,
    /// the folder's pin; None before it is read
    pin: Option<Pin>,
    /// the graphs folder served and the check's settings; None while the folder is not served
    served: Option<(String, Settings)>,
    ws: Workspace,
    /// the URI the editor gave each open file, by its path
    uris: HashMap<String, String>,
    t0: T0,
    index: Index,
    plan: Option<Plan>,
    checks: Checks,
    done: Receiver<Done>,
    cache: Cache,
    pending: HashMap<u64, Pending>,
    /// the file a pause in typing checks, and when
    pause: Option<(Instant, String)>,
    /// the checks being prepared, by id
    preparing: HashMap<u64, Preparing>,
    next_prepared: u64,
    prepared: (Sender<Box<Prepared>>, Receiver<Box<Prepared>>),
    findings: Findings,
    /// the parts already told to run on save only, and why
    said_save_only: HashMap<Part, SaveOnly>,
    /// the settings not taken, said once the server has started
    not_taken: Vec<String>,
    next_request: u64,
}

impl<'c> Server<'c> {
    fn new(connection: &'c Connection, init: Init, program: Program, judging: Judging) -> Server<'c> {
        let (checks, done) = Server::checks(&program, &judging, &init.limits);
        Server {
            connection,
            ws: Workspace::on_disk(&init.folder),
            folder: init.folder,
            watch: init.watch,
            kinds: init.kinds,
            folder_checks: init.folder_checks,
            folder_checked: false,
            program,
            judging,
            limits: init.limits,
            pause_after: init.pause,
            save_unit: init.save_unit,
            pin: None,
            served: None,
            uris: HashMap::new(),
            t0: T0::new(),
            index: Index::new(),
            plan: None,
            checks,
            done,
            cache: Cache::default(),
            pending: HashMap::new(),
            pause: None,
            preparing: HashMap::new(),
            next_prepared: 0,
            prepared: unbounded(),
            findings: Findings::new(cwd(), init.ages_apart, init.least, init.hide_stale),
            said_save_only: HashMap::new(),
            not_taken: init.said,
            next_request: 0,
        }
    }

    fn checks(program: &Program, judging: &Judging, limits: &Limits) -> (Checks, Receiver<Done>) {
        let (tx, rx) = unbounded();
        let done = move |done| {
            let _ = tx.send(done);
        };
        let checks = match judging {
            Judging::Pinned | Judging::ThisSession => Checks::new(program.clone(), limits.clone(), done),
            Judging::OnSave(release) => Checks::of_release(release.clone(), limits.clone(), done),
        };
        (checks, rx)
    }

    /// after `initialized`: the files watched, the pin read
    fn start(&mut self) {
        if self.watch {
            self.next_request += 1;
            let registration = json!({ "registrations": [{
                "id": "delurio-files",
                "method": "workspace/didChangeWatchedFiles",
                "registerOptions": { "watchers": [{ "globPattern": "**/*" }] }
            }] });
            let id = RequestId::from(format!("delurio-{}", self.next_request));
            self.send(Request::new(id, "client/registerCapability".to_string(), registration).into());
        }
        for line in std::mem::take(&mut self.not_taken) {
            // a warning in the editor's log of the server
            self.notify("window/logMessage", json!({ "type": 2, "message": line }));
        }
        self.read_pin();
    }

    fn run(&mut self) -> i32 {
        const LONG: Duration = Duration::from_secs(24 * 3600);
        loop {
            let wait = self.pause.as_ref().map_or(LONG, |(at, _)| at.saturating_duration_since(Instant::now()));
            let event = select! {
                recv(self.connection.receiver) -> m => m.map_or(Event::Gone, Event::Message),
                recv(self.done) -> d => d.map_or(Event::Gone, Event::Done),
                recv(self.prepared.1) -> p => p.map_or(Event::Gone, Event::Prepared),
                default(wait) => Event::Pause,
            };
            match event {
                Event::Gone => return 1,
                Event::Pause => {
                    if let Some((_, file)) = self.pause.take() {
                        self.paused(&file);
                    }
                }
                Event::Done(done) => self.finished(done),
                Event::Prepared(prepared) => self.prepared(*prepared),
                Event::Message(Message::Request(request)) => match self.connection.handle_shutdown(&request) {
                    Ok(true) => return 0,
                    Ok(false) => self.request(request),
                    Err(e) => {
                        eprintln!("delurio lsp: {e}");
                        return 1;
                    }
                },
                Event::Message(Message::Notification(n)) => {
                    if n.method == "exit" {
                        // an exit with no shutdown before it
                        return 1;
                    }
                    self.notification(n);
                }
                Event::Message(Message::Response(_)) => {}
            }
        }
    }

    fn send(&self, message: Message) {
        let _ = self.connection.sender.send(message);
    }

    fn notify(&self, method: &str, params: Value) {
        self.send(Notification::new(method.to_string(), params).into());
    }

    /// a line in the editor's log of the server (`window/logMessage`, info)
    fn log(&self, message: &str) {
        self.notify("window/logMessage", json!({ "type": 3, "message": message }));
    }

    /// a line there that says why no finding comes (error)
    fn log_error(&self, message: &str) {
        self.notify("window/logMessage", json!({ "type": 1, "message": message }));
    }

    fn root(&self) -> Option<&str> {
        self.served.as_ref().map(|(root, _)| root.as_str())
    }

    fn in_root(&self, path: &str) -> bool {
        self.root().is_some_and(|root| path == root || path.strip_prefix(root).is_some_and(|r| r.starts_with('/')))
    }

    fn uri(&self, path: &str) -> String {
        self.uris.get(path).cloned().unwrap_or_else(|| uri_of(path))
    }

    // the pin (F(lsp.serve) `readingPin`)

    /// reads the folder's pin, through the buffers; where it changed, the server starts or stops serving the folder,
    /// and the buffers stay
    fn read_pin(&mut self) {
        let snap = self.ws.snapshot();
        let read = pin::read(&self.folder, snap.sources());
        if self.pin.as_ref() == Some(&read) {
            return;
        }
        let before = self.pin.replace(read);
        self.set_folder_checked(false);
        let pin = self.pin.as_ref().expect("just read");
        if let Some(before) = &before {
            let version = |p: &Pin| match p {
                Pin::Own(c) | Pin::Other(c) => c.version.clone(),
                Pin::None => "none".to_string(),
                Pin::Broken(_) => "unreadable".to_string(),
            };
            self.log(&format!("pin {} → {}", version(before), version(pin)));
        }
        // whatever ran was the old pin's
        let (checks, done) = Server::checks(&self.program, &self.judging, &self.limits);
        (self.checks, self.done) = (checks, done);
        self.pending.clear();
        self.preparing.clear();
        self.cache.clear();
        self.pause = None;
        self.said_save_only.clear();
        // what the editor was sent stays known, so a finding of the old pin is taken back
        let published = std::mem::take(&mut self.findings.published);
        self.findings = self.findings.emptied();
        self.findings.published = published;
        self.served = pin.served(&self.folder, &self.judging);
        let message = pin.message(&self.folder);
        let refusal = pin.refusal();
        match self.served.clone() {
            Some((root, _)) => {
                if self.ws.root() != root {
                    self.rebuild_workspace(&root);
                }
                self.t0 = T0::new();
                self.index = Index::new();
                let snap = self.ws.snapshot();
                self.index.read_all(&mut self.t0, &snap);
                self.plan = Some(Plan::of(&root, &snap.sources()));
                let open: Vec<String> = snap.documents().map(|d| d.path.clone()).collect();
                for path in open {
                    self.t0_of(&path);
                }
            }
            None => {
                self.index = Index::new();
                self.plan = None;
                if let Some(finding) = refusal {
                    let snap = self.ws.snapshot();
                    self.findings.refusal = Some(self.t0.place(&snap, finding, Tier::T0, Age::of(&snap)));
                }
                if let Some(message) = message {
                    self.notify("window/showMessage", json!({ "type": 2, "message": message }));
                }
            }
        }
        self.publish_all();
    }

    /// the workspace on another graphs folder, with the same buffers
    fn rebuild_workspace(&mut self, root: &str) {
        let old = std::mem::replace(&mut self.ws, Workspace::on_disk(root));
        let snap = old.snapshot();
        for doc in snap.documents() {
            self.ws.open(&doc.path, doc.text.clone(), doc.version);
        }
    }

    fn is_pin_file(&self, path: &str) -> bool {
        basename(path) == delurio_core::config::FILE || self.pin.as_ref().and_then(Pin::file) == Some(path)
    }

    // the editor's notifications

    fn notification(&mut self, n: Notification) {
        let params = &n.params;
        let path = params.pointer("/textDocument/uri").and_then(Value::as_str).and_then(path_of);
        match (n.method.as_str(), path) {
            ("textDocument/didOpen", Some(path)) => {
                let uri = params.pointer("/textDocument/uri").and_then(Value::as_str).unwrap_or_default();
                self.uris.insert(path.clone(), uri.to_string());
                let text = params.pointer("/textDocument/text").and_then(Value::as_str).unwrap_or_default();
                let version = version_of(params);
                let new = !sources::is_file(&path);
                self.ws.open(&path, text, version);
                if self.is_pin_file(&path) {
                    self.read_pin();
                }
                if self.served.is_some() && self.in_root(&path) {
                    if new {
                        self.refresh_plan();
                    }
                    self.t0_of(&path);
                    self.publish([path]);
                }
            }
            ("textDocument/didChange", Some(path)) => {
                let changes = changes_of(params);
                if !self.ws.change(&path, &changes, version_of(params), ENC) {
                    return;
                }
                if self.is_pin_file(&path) {
                    self.read_pin();
                }
                if self.served.is_none() {
                    return;
                }
                self.text_changed(&path);
                if !self.in_root(&path) {
                    return;
                }
                self.t0_of(&path);
                self.pause = Some((Instant::now() + self.pause_after, path.clone()));
                self.publish_changed(&path);
            }
            ("textDocument/didSave", Some(path)) => {
                if self.is_pin_file(&path) {
                    self.read_pin();
                }
                if self.served.is_none() {
                    return;
                }
                // a pin is of no part, and may be outside the graphs: what it changes is how the folder is checked
                if self.is_pin_file(&path) {
                    self.check_whole(&path);
                } else if self.in_root(&path) {
                    self.saved(&path);
                }
            }
            ("textDocument/didClose", Some(path)) => {
                self.ws.close(&path);
                self.uris.remove(&path);
                if self.is_pin_file(&path) {
                    self.read_pin();
                }
                // T0 reads open files: a closed one's findings, and its flow folder's load where no file of it is open,
                // are left to T1 and T2
                let mut paths = BTreeSet::new();
                if self.findings.t0.remove(&path).is_some() {
                    paths.insert(path.clone());
                }
                let snap = self.ws.snapshot();
                if let Some(dir) = self.flow_folder_of(&path, &snap)
                    && !snap.documents().any(|d| d.path.starts_with(&format!("{dir}/")))
                    && let Some(Some(load)) = self.findings.loads.remove(&dir)
                {
                    paths.insert(load.path().to_string());
                }
                self.publish(paths);
            }
            ("workspace/didChangeWatchedFiles", _) => {
                let changes = params.get("changes").and_then(Value::as_array).cloned().unwrap_or_default();
                let mut pin = false;
                let mut made_or_gone = false;
                let mut paths = Vec::new();
                for change in &changes {
                    let Some(path) = change.get("uri").and_then(Value::as_str).and_then(path_of) else { continue };
                    // 1 made, 2 changed, 3 deleted
                    made_or_gone |= change.get("type").and_then(Value::as_u64) != Some(2);
                    let held = self.held_by(&path);
                    made_or_gone |= !held.is_empty();
                    for path in std::iter::once(path).chain(held) {
                        self.ws.changed_on_disk(&path);
                        pin |= self.is_pin_file(&path);
                        paths.push(path);
                    }
                }
                if pin {
                    self.read_pin();
                }
                if self.served.is_none() || paths.is_empty() {
                    return;
                }
                if made_or_gone {
                    self.refresh_plan();
                }
                let snap = self.ws.snapshot();
                for path in &paths {
                    self.text_changed(path);
                    if !self.in_root(path) {
                        // what a check reads outside the folder is not in its key
                        self.cache.clear();
                    } else if self.ws.document(path).is_none() {
                        self.t0.forget(path);
                        let symbols = if sources::reading(snap.sources(), || sources::is_file(path)) {
                            self.t0.symbols(&snap, path)
                        } else {
                            Vec::new()
                        };
                        self.index.set(path, symbols);
                    }
                }
            }
            _ => {}
        }
    }

    /// the graph files under a path that is a folder, or was one: made, moved or deleted whole, it is all the editor
    /// names
    fn held_by(&self, path: &str) -> BTreeSet<String> {
        let mut held: BTreeSet<String> = self.index.files_under(path).map(str::to_string).collect();
        if sources::is_dir(path) {
            let mut now = Vec::new();
            delurio_core::check::graph_files(path, &mut now);
            held.extend(now.iter().map(|f| key(f)));
        }
        held
    }

    fn refresh_plan(&mut self) {
        if let Some(root) = self.root().map(str::to_string) {
            self.plan = Some(Plan::of(&root, &self.ws.snapshot().sources()));
        }
    }

    /// T0 on a file of the folder: its own findings, its flow folder's load, its symbols in the index
    fn t0_of(&mut self, path: &str) {
        if !self.in_root(path) {
            return;
        }
        let snap = self.ws.snapshot();
        let graph_file = matches!(
            path.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).as_deref(),
            Some("yaml" | "yml" | "json")
        );
        if !graph_file {
            return;
        }
        let symbols = self.t0.symbols(&snap, path);
        self.index.set(path, symbols);
        if self.is_judged_on_save() {
            return;
        }
        let found = self.t0.diagnostics(&snap, path);
        self.findings.t0.insert(path.to_string(), found);
        if let Some(dir) = self.flow_folder_of(path, &snap) {
            let age = Age::of(&snap);
            let load = self.t0.load(&snap, &dir).finding.map(|f| self.t0.place(&snap, f, Tier::T0, age));
            self.findings.loads.insert(dir, load);
        }
    }

    /// whether another release gives the findings, on save, and this version none of its own
    fn is_judged_on_save(&self) -> bool {
        matches!(self.judging, Judging::OnSave(_))
    }

    /// the flow folder a file is of: the nearest folder at or above it in the folder that holds a flow.yaml
    fn flow_folder_of(&self, path: &str, snap: &Snapshot) -> Option<String> {
        let mut dir = dirname(path);
        snap.reading(|| {
            while self.in_root(&dir) {
                if sources::is_file(&join2(&dir, "flow.yaml")) {
                    return Some(dir);
                }
                let up = dirname(&dir);
                if up == dir {
                    break;
                }
                dir = up;
            }
            None
        })
    }

    // T1 and T2 (F(lsp.serve) `checkingUnit`, `checkingFolder`)

    /// a file's text changed: the checks that read it are of an older text, those running and those being prepared
    fn text_changed(&mut self, path: &str) {
        self.checks.changed(path);
        for preparing in self.preparing.values_mut() {
            preparing.changed.insert(path.to_string());
        }
    }

    /// a check asked for by `file`, prepared by `read` on a thread of its own; it comes back to `prepared`
    fn prepare(
        &mut self,
        tier: Tier,
        why: Why,
        file: &str,
        read: impl FnOnce(&Snapshot, &str) -> Asked + Send + 'static,
    ) {
        let snap = self.ws.snapshot();
        let age = Age::of(&snap);
        self.next_prepared += 1;
        let id = self.next_prepared;
        let (tx, file) = (self.prepared.0.clone(), file.to_string());
        let run = move || {
            let asked = read(&snap, &file);
            // the server may have ended meanwhile
            let _ = tx.send(Box::new(Prepared { id, asked, snap, age, file, why }));
        };
        match std::thread::Builder::new().name("delurio-prepare".to_string()).stack_size(STACK).spawn(run) {
            Ok(_) => {
                self.preparing.insert(id, Preparing { tier, changed: BTreeSet::new() });
            }
            Err(e) => self.log_error(&format!("{}: the check could not be started: {e}", tier.as_str())),
        }
    }

    /// a check is prepared: a pause's or a save's, unless the pin it was asked under changed, or a later save asked
    /// again
    fn prepared(&mut self, prepared: Prepared) {
        let Prepared { id, asked, snap, age, file, why } = prepared;
        let Some(preparing) = self.preparing.remove(&id) else { return };
        match asked {
            Asked::Part(plan, check) => {
                if preparing.changed.is_empty() {
                    self.plan = Some(plan);
                }
                // one whose files changed meanwhile is not started, as a running one is killed by such a change
                // (`Checks::changed`): the pause after that change asks again
                if let Some((part, reads, request, key)) = check
                    && !preparing.changed.iter().any(|path| reads.holds(path))
                {
                    self.check_part(part, reads, &request, why, Pending { key, snap, age, file });
                }
            }
            Asked::Folder(request, key) => self.check_folder(&request, Pending { key, snap, age, file }),
        }
    }

    /// a pause in typing: T1, the check of the part being edited
    fn paused(&mut self, file: &str) {
        if self.is_judged_on_save() {
            return;
        }
        self.ask_part(file, Why::Paused);
    }

    /// T1 of the part `file` is of, for a pause or a save
    fn ask_part(&mut self, file: &str, why: Why) {
        let Some((root, settings)) = self.served.clone() else { return };
        self.prepare(Tier::T1, why, file, move |snap, file| {
            let sources = snap.sources();
            let plan = Plan::of(&root, &sources);
            let check = plan.part_of(file).map(|part| {
                let reads = plan.reads(&part, &sources);
                let buffers: Buffers = snap.documents().map(|d| (d.path.clone(), Some(d.text.clone()))).collect();
                let request = CheckRequest::part(&plan, &part, &reads, &buffers, &settings);
                let key = Key::of(&request, &reads, &sources);
                (part, reads, request, key)
            });
            Asked::Part(plan, check)
        });
    }

    /// T1 of a part, prepared: its findings where they are kept, else a child for them
    fn check_part(&mut self, part: Part, reads: Reads, request: &CheckRequest, why: Why, pending: Pending) {
        let Some((root, _)) = self.served.clone() else { return };
        if let Some(outcome) = self.cache.get(&pending.key) {
            self.found(Tiered::part(part), outcome, &pending.snap, pending.age, &pending.file);
            return;
        }
        match self.checks.part(&part, reads, request, why) {
            Ok(Started::Running(id)) => {
                self.said_save_only.remove(&part);
                self.pending.insert(id, pending);
            }
            Ok(Started::SaveOnly(why)) => {
                if self.said_save_only.insert(part.clone(), why) != Some(why) {
                    let what = match &part {
                        Part::Unit(unit) => {
                            format!("the unit {}", unit.strip_prefix(&format!("{root}/")).unwrap_or(unit))
                        }
                        Part::Shared => "the shared files".to_string(),
                        Part::Whole => "the folder".to_string(),
                    };
                    let because = match why {
                        SaveOnly::Slow(took) => format!(
                            "its last check took {:.1} s, more than {SAVE_ONLY_SETTING} ({} ms)",
                            took.as_secs_f64(),
                            self.limits.save_only_after.as_millis()
                        ),
                        SaveOnly::TooLarge => "its last check ran out of its memory (CHECK_TOO_LARGE)".to_string(),
                    };
                    self.log(&format!("T1: {what} is checked on save only: {because}"));
                }
            }
            Ok(Started::Queued) => {}
            Err(e) => self.log_error(&format!("T1: the check could not be started: {e}")),
        }
    }

    /// a save: T2, the folder's check on its saved files; a save being prepared is of the files before this one. Where
    /// a save checks the file's part alone (`ON_SAVE_SETTING`), T1, which a part too slow for a pause runs too; another
    /// release, which judges on save alone, checks the folder all the same.
    fn saved(&mut self, file: &str) {
        if self.save_unit && !self.is_judged_on_save() {
            // the pause this save ends asks for the same check
            self.pause = None;
            self.ask_part(file, Why::Saved);
            return;
        }
        self.check_whole(file);
    }

    /// T2, asked for by the save of `file`
    fn check_whole(&mut self, file: &str) {
        let Some((root, settings)) = self.served.clone() else { return };
        self.preparing.retain(|_, p| p.tier != Tier::T2);
        self.prepare(Tier::T2, Why::Saved, file, move |_, _| {
            let disk: std::sync::Arc<dyn Sources> = std::sync::Arc::new(Disk);
            let plan = Plan::of(&root, &disk);
            let request = CheckRequest::folder(&plan, &settings);
            let key = Key::of(&request, &plan.reads(&Part::Whole, &disk), &disk);
            Asked::Folder(request, key)
        });
    }

    /// T2, prepared: its findings where they are kept, else a child for them
    fn check_folder(&mut self, request: &CheckRequest, pending: Pending) {
        if let Some(outcome) = self.cache.get(&pending.key) {
            self.found(Tiered::folder(), outcome, &pending.snap, pending.age, &pending.file);
            return;
        }
        match self.checks.folder(request) {
            Ok(Started::Running(id)) => {
                self.pending.insert(id, pending);
            }
            Ok(_) => {}
            Err(e) => self.log_error(&format!("T2: the check could not be started: {e}")),
        }
    }

    /// a child ended
    fn finished(&mut self, done: Done) {
        let id = done.id;
        let pending = self.pending.remove(&id);
        let Some(finished) = self.checks.finished(done) else { return };
        let Some(pending) = pending else { return };
        match finished {
            Finished::Part { part, outcome, .. } => {
                self.cache.put(pending.key, &outcome);
                self.found(Tiered::part(part), outcome, &pending.snap, pending.age, &pending.file);
            }
            Finished::Folder { outcome, stale, again, .. } => {
                // a save being prepared came while it ran, as one that queued did
                if !stale && !self.preparing.values().any(|p| p.tier == Tier::T2) {
                    self.cache.put(pending.key, &outcome);
                }
                self.found(Tiered::folder(), outcome, &pending.snap, pending.age, &pending.file);
                if again {
                    self.check_whole(&pending.file);
                }
            }
        }
    }

    /// a check's outcome, placed in the text it read, as its tier's findings
    fn found(&mut self, mut tiered: Tiered, outcome: Outcome, snap: &Snapshot, age: Age, file: &str) {
        tiered.age = Some(age);
        match &outcome {
            Outcome::Found { sarif, .. } => match delurio_check::sarif::read(sarif, &cwd()) {
                Ok(found) if self.is_of_another(&found.version) => {
                    let why = format!("what is kept as the pinned release says it is {}", found.version);
                    tiered.failed = Some(self.failure(snap, age, tiered.tier, file, "CHECK_FAILED", why));
                }
                Ok(found) => {
                    for said in &found.said {
                        self.log(&format!("{}: {said}", tiered.tier.as_str()));
                    }
                    for r in found.results {
                        let d = self.t0.place(snap, r, tiered.tier, age);
                        tiered.by_file.entry(d.path().to_string()).or_default().push(d);
                    }
                }
                Err(why) => tiered.failed = Some(self.failure(snap, age, tiered.tier, file, "CHECK_FAILED", why)),
            },
            Outcome::Killed => return,
            other => {
                let code = other.code().unwrap_or("CHECK_FAILED");
                let message = other.message().unwrap_or_default();
                tiered.failed = Some(self.failure(snap, age, tiered.tier, file, code, message));
            }
        }
        let is_checked = tiered.tier == Tier::T2 && tiered.failed.is_none();
        self.findings.put(tiered);
        self.publish_all();
        if is_checked {
            self.set_folder_checked(true);
        }
    }

    /// tells an editor that asked whether the whole folder was checked, when that is not what it was told last
    fn set_folder_checked(&mut self, is_checked: bool) {
        if std::mem::replace(&mut self.folder_checked, is_checked) != is_checked && self.folder_checks {
            self.notify(FOLDER_CHECKED, json!({ "isChecked": is_checked }));
        }
    }

    /// whether a check that came back is not of the release that judges on save
    fn is_of_another(&self, version: &str) -> bool {
        matches!(&self.judging, Judging::OnSave(release) if release.version != version)
    }

    /// the one finding a check that gave none says: at the top of the file it was asked for
    fn failure(
        &mut self,
        snap: &Snapshot,
        age: Age,
        tier: Tier,
        file: &str,
        code: &str,
        message: String,
    ) -> delurio_lang::Diagnostic {
        let finding = delurio_core::check::CheckResult {
            rule: code.to_string(),
            level: Level::Warning,
            file: file.to_string(),
            line: 1,
            column: 1,
            message,
            graph: String::new(),
            element: String::new(),
            notes: Vec::new(),
            baseline_state: None,
        };
        self.t0.place(snap, finding, tier, age)
    }

    // publishing

    fn publish_all(&mut self) {
        let mut paths: BTreeSet<String> = self.findings.files();
        paths.extend(self.findings.published.keys().cloned());
        self.publish(paths);
    }

    /// after a change of `path`: its findings, and those of every file whose T1 or T2 findings it makes stale
    fn publish_changed(&mut self, path: &str) {
        let snap = self.ws.snapshot();
        let plan = self.plan.as_ref();
        let mut paths = BTreeSet::from([path.to_string()]);
        for (p, published) in &self.findings.published {
            if !published.stale && self.findings.shown(p, plan).iter().any(|d| d.tier != Tier::T0 && d.stale(&snap)) {
                paths.insert(p.clone());
            }
        }
        self.publish(paths);
    }

    fn publish(&mut self, paths: impl IntoIterator<Item = String>) {
        let snap = self.ws.snapshot();
        let label = match (&self.pin, &self.judging) {
            (Some(Pin::None), _) => Some(format!("{VERSION}, no pin")),
            (Some(Pin::Other(config)), Judging::ThisSession) => {
                Some(format!("{VERSION}, not the pinned {}", config.version))
            }
            _ => None,
        };
        for path in paths {
            let uri = self.uri(&path);
            let (diagnostics, stale) = self.findings.lsp(&path, self.plan.as_ref(), &snap, label.as_deref());
            if !self.findings.changed(&path, &diagnostics, stale) {
                continue;
            }
            let mut params = json!({ "uri": uri, "diagnostics": diagnostics });
            if let Some(doc) = self.ws.document(&path) {
                params["version"] = json!(doc.version);
            }
            self.notify("textDocument/publishDiagnostics", params);
        }
    }

    // the editor's requests (F(lsp.serve) `serving`'s ASK and RENAME)

    fn request(&mut self, request: Request) {
        let id = request.id.clone();
        let result = if self.served.is_some() {
            self.answer(&request.method, &request.params)
        } else {
            // a folder not served: the answer is empty (F(lsp.serve) `refusing`)
            match request.method.as_str() {
                "textDocument/definition"
                | "textDocument/references"
                | "textDocument/hover"
                | "textDocument/documentSymbol"
                | "textDocument/completion"
                | "completionItem/resolve"
                | "textDocument/prepareRename"
                | "textDocument/rename"
                | "delurio/model"
                | "delurio/screens" => {
                    if request.method == "completionItem/resolve" {
                        Ok(request.params.clone())
                    } else {
                        Ok(Value::Null)
                    }
                }
                other => Err(not_found(other)),
            }
        };
        let response = match result {
            Ok(value) => Response::new_ok(id, value),
            Err(error) => Response { id, response_result: Err(error) },
        };
        self.send(response.into());
    }

    fn answer(&mut self, method: &str, params: &Value) -> Result<Value, ResponseError> {
        let snap = self.ws.snapshot();
        let at = |params: &Value| -> Option<(String, usize)> {
            let path = params.pointer("/textDocument/uri").and_then(Value::as_str).and_then(path_of)?;
            let p = params.get("position")?;
            let pos = Position::new(
                u32::try_from(p.get("line")?.as_u64()?).ok()?,
                u32::try_from(p.get("character")?.as_u64()?).ok()?,
            );
            let offset = find::offset_in(&snap, &path, pos, ENC)?;
            Some((path, offset))
        };
        let location = |l: &find::Location| -> Option<Value> {
            Some(json!({ "uri": self.uri(&l.path), "range": range(l.range_in(&snap, ENC)?) }))
        };
        Ok(match method {
            "textDocument/definition" => {
                let Some((path, offset)) = at(params) else { return Ok(Value::Null) };
                let found: Vec<Value> =
                    find::definition(&self.index, &path, offset).iter().filter_map(location).collect();
                if found.is_empty() { Value::Null } else { Value::Array(found) }
            }
            "textDocument/references" => {
                let Some((path, offset)) = at(params) else { return Ok(Value::Null) };
                let given = params.pointer("/context/includeDeclaration").and_then(Value::as_bool).unwrap_or(false);
                Value::Array(find::references(&self.index, &path, offset, given).iter().filter_map(location).collect())
            }
            "textDocument/hover" => {
                let Some((path, offset)) = at(params) else { return Ok(Value::Null) };
                match hover::hover(&self.index, &mut self.t0, &snap, &path, offset) {
                    None => Value::Null,
                    Some(h) => {
                        let r = find::Location { path: path.clone(), bytes: h.bytes }.range_in(&snap, ENC);
                        json!({ "contents": { "kind": "markdown", "value": h.markdown }, "range": r.map(range) })
                    }
                }
            }
            "textDocument/documentSymbol" => {
                let Some(path) = params.pointer("/textDocument/uri").and_then(Value::as_str).and_then(path_of) else {
                    return Ok(Value::Null);
                };
                let names = outline::outline(&mut self.t0, &snap, &path);
                Value::Array(names.iter().filter_map(|o| symbol(o, &path, &snap, self.kinds)).collect())
            }
            "textDocument/completion" => {
                let Some((path, offset)) = at(params) else { return Ok(Value::Null) };
                let Some(c) = complete::complete(&self.index, &mut self.t0, &snap, &path, offset) else {
                    return Ok(Value::Null);
                };
                let Some(r) = (find::Location { path: path.clone(), bytes: c.bytes }).range_in(&snap, ENC) else {
                    return Ok(Value::Null);
                };
                let items: Vec<Value> =
                    c.items.iter().enumerate().map(|(i, item)| completion_item(i, item, r)).collect();
                json!({ "isIncomplete": false, "items": items })
            }
            "completionItem/resolve" => {
                let mut item = params.clone();
                let given = params.pointer("/data/given").and_then(|g| {
                    let path = g.get("path")?.as_str()?.to_string();
                    let start = usize::try_from(g.get("start")?.as_u64()?).ok()?;
                    let end = usize::try_from(g.get("end")?.as_u64()?).ok()?;
                    Some(find::Location { path, bytes: start..end })
                });
                if let Some(given) = given {
                    let probe = Item {
                        label: String::new(),
                        what: What::Key,
                        detail: None,
                        documentation: None,
                        insert: String::new(),
                        given: Some(given),
                    };
                    if let Some(words) = complete::describe(&self.index, &mut self.t0, &snap, &probe) {
                        item["documentation"] = json!({ "kind": "markdown", "value": words });
                    }
                }
                item
            }
            "textDocument/prepareRename" => {
                let Some((path, offset)) = at(params) else { return Ok(Value::Null) };
                let read_only = self.read_only();
                match rename::prepare(&self.index, &snap, &path, offset, &read_only) {
                    Ok((place, _, name)) => match place.range_in(&snap, ENC) {
                        Some(r) => json!({ "range": range(r), "placeholder": name }),
                        None => Value::Null,
                    },
                    Err(refusal) => return Err(failed(refusal.message(&snap))),
                }
            }
            "textDocument/rename" => {
                let Some((path, offset)) = at(params) else { return Ok(Value::Null) };
                let to = params.get("newName").and_then(Value::as_str).unwrap_or_default();
                let read_only = self.read_only();
                match rename::rename(&self.index, &snap, &path, offset, to, &read_only) {
                    Ok(done) => {
                        let mut changes = serde_json::Map::new();
                        for place in &done.places {
                            let Some(r) = place.range_in(&snap, ENC) else { continue };
                            let edits = changes.entry(self.uri(&place.path)).or_insert_with(|| json!([]));
                            if let Some(edits) = edits.as_array_mut() {
                                edits.push(json!({ "range": range(r), "newText": done.to }));
                            }
                        }
                        json!({ "changes": changes })
                    }
                    Err(refusal) => return Err(failed(refusal.message(&snap))),
                }
            }
            "delurio/model" | "delurio/screens" => {
                let Some(path) = params.pointer("/textDocument/uri").and_then(Value::as_str).and_then(path_of) else {
                    return Err(invalid("a textDocument with a file: uri"));
                };
                let offset = at(params).map(|(_, o)| o);
                let answer = if method == "delurio/model" {
                    views::model(&self.index, &mut self.t0, &snap, &path, offset).map(serde_json::to_value)
                } else {
                    views::screens(&self.index, &snap, &path, offset).map(serde_json::to_value)
                };
                match answer {
                    Ok(Ok(mut value)) => {
                        self.places(&mut value, &snap);
                        value
                    }
                    Ok(Err(e)) => return Err(failed(e.to_string())),
                    Err(why) => return Err(failed(why)),
                }
            }
            other => return Err(not_found(other)),
        })
    }

    /// a view's places, `{ path, bytes }` as delurio-lang gives them, as LSP's `{ uri, range }`
    fn places(&self, value: &mut Value, snap: &Snapshot) {
        match value {
            Value::Object(map) => {
                let place = map.get("path").and_then(Value::as_str).zip(map.get("bytes")).and_then(|(path, bytes)| {
                    let start = usize::try_from(bytes.get("start")?.as_u64()?).ok()?;
                    let end = usize::try_from(bytes.get("end")?.as_u64()?).ok()?;
                    let r = find::Location { path: path.to_string(), bytes: start..end }.range_in(snap, ENC)?;
                    Some(json!({ "uri": self.uri(path), "range": range(r) }))
                });
                match place {
                    Some(place) if map.len() == 2 => *value = place,
                    _ => map.values_mut().for_each(|v| self.places(v, snap)),
                }
            }
            Value::Array(items) => items.iter_mut().for_each(|v| self.places(v, snap)),
            _ => {}
        }
    }

    /// the files a rename does not write: outside the folder served, or not writable
    fn read_only(&self) -> impl Fn(&str) -> bool + use<'_> {
        move |path: &str| !self.in_root(path) || std::fs::metadata(path).is_ok_and(|m| m.permissions().readonly())
    }
}

fn version_of(params: &Value) -> i32 {
    params.pointer("/textDocument/version").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()).unwrap_or(0)
}

/// an LSP `didChange`'s changes: a range and its text, or the whole text
fn changes_of(params: &Value) -> Vec<Change> {
    let position = |v: &Value| -> Option<Position> {
        Some(Position::new(
            u32::try_from(v.get("line")?.as_u64()?).ok()?,
            u32::try_from(v.get("character")?.as_u64()?).ok()?,
        ))
    };
    params
        .get("contentChanges")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|c| Change {
            range: c.get("range").and_then(|r| Some(Range::new(position(r.get("start")?)?, position(r.get("end")?)?))),
            text: c.get("text").and_then(Value::as_str).unwrap_or_default().to_string(),
        })
        .collect()
}

pub(crate) fn range(r: Range) -> Value {
    json!({
        "start": { "line": r.start.line, "character": r.start.character },
        "end": { "line": r.end.line, "character": r.end.character }
    })
}

fn not_found(method: &str) -> ResponseError {
    ResponseError {
        code: ErrorCode::MethodNotFound as i32,
        message: format!("{method} is not a request of delurio lsp"),
        data: None,
    }
}

fn failed(message: String) -> ResponseError {
    ResponseError { code: ErrorCode::RequestFailed as i32, message, data: None }
}

fn invalid(what: &str) -> ResponseError {
    ResponseError { code: ErrorCode::InvalidParams as i32, message: format!("it takes {what}"), data: None }
}

/// LSP's SymbolKind for an outline's name
fn symbol_kind(kind: Kind) -> u32 {
    match kind {
        Kind::Flow => 2,                   // Module
        Kind::Domain | Kind::Nav => 3,     // Namespace
        Kind::State => 5,                  // Class
        Kind::Event => 24,                 // Event
        Kind::Guard | Kind::Action => 12,  // Function
        Kind::Effect => 6,                 // Method
        Kind::Variable | Kind::Name => 13, // Variable
        Kind::Node => 19,                  // Object
        Kind::CatalogKey => 15,            // String
        Kind::Entity => 23,                // Struct
        Kind::Invariant => 14,             // Constant
        Kind::Page => 1,                   // File
        Kind::Frame => 4,                  // Package
    }
}

/// LSP's CompletionItemKind for an item
fn completion_kind(what: What) -> u32 {
    match what {
        What::Id(kind) => match kind {
            Kind::Flow => 9,                  // Module
            Kind::Domain | Kind::Nav => 9,    // Module
            Kind::State => 7,                 // Class
            Kind::Event => 23,                // Event
            Kind::Guard | Kind::Action => 3,  // Function
            Kind::Effect => 2,                // Method
            Kind::Variable | Kind::Name => 6, // Variable
            Kind::Node => 5,                  // Field
            Kind::CatalogKey => 1,            // Text
            Kind::Entity => 22,               // Struct
            Kind::Invariant => 21,            // Constant
            Kind::Page => 17,                 // File
            Kind::Frame => 19,                // Folder
        },
        What::Key => 10,   // Property
        What::Value => 12, // Value
        What::Role => 20,  // EnumMember
    }
}

fn completion_item(i: usize, item: &Item, r: Range) -> Value {
    let mut out = json!({
        "label": item.label,
        "kind": completion_kind(item.what),
        "sortText": format!("{i:06}"),
        "filterText": item.label,
        "textEdit": { "range": range(r), "newText": item.insert },
    });
    if let Some(detail) = &item.detail {
        out["detail"] = json!(detail);
    }
    if let Some(doc) = &item.documentation {
        out["documentation"] = json!({ "kind": "markdown", "value": doc });
    }
    if let Some(given) = &item.given {
        out["data"] = json!({ "given": { "path": given.path, "start": given.bytes.start, "end": given.bytes.end } });
    }
    out
}

fn symbol(o: &outline::Outline, path: &str, snap: &Snapshot, kinds: bool) -> Option<Value> {
    let at = |bytes: &std::ops::Range<usize>| {
        find::Location { path: path.to_string(), bytes: bytes.clone() }.range_in(snap, ENC)
    };
    let mut out = json!({
        "name": o.name,
        "kind": symbol_kind(o.kind),
        "range": range(at(&o.bytes)?),
        "selectionRange": range(at(&o.name_bytes)?),
    });
    if kinds {
        out["delurioKind"] = json!(o.kind.as_str());
    }
    if let Some(detail) = &o.detail {
        out["detail"] = json!(detail);
    }
    if !o.children.is_empty() {
        out["children"] = Value::Array(o.children.iter().filter_map(|c| symbol(c, path, snap, kinds)).collect());
    }
    Some(out)
}
