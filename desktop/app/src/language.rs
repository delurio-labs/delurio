//! What delurio says of a folder as it is edited: `delurio lsp`'s own server, on a thread of this process or in the
//! pinned release's (`judges`), so that a finding, a definition or a completion here is what any other editor is given.
//! It finds in three tiers (F(desktop.local.edit) `editing`): as one types, on a pause for the unit, on a save for the
//! folder; the last two are checks in a process of their own.

use std::{
    collections::{BTreeMap, HashMap},
    fmt::Write as _,
    future::Future,
    io, thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use delurio_check::child::Program;
use delurio_desktop_source::Place;
use delurio_lsp::{
    Judging,
    uri::{path_of, uri_of},
};
use futures::{
    FutureExt as _, StreamExt as _,
    channel::{mpsc, oneshot},
};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, Global, SharedString, Task, component::input::Rope,
};
use lsp_server::{Connection, Message, Notification, Request, RequestId};
use lsp_types::{DiagnosticSeverity, NumberOrString, PublishDiagnosticsParams};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    judges::{self, Judge},
    places, release,
    words::words,
};

/// The server reads YAML on its thread, a level of the stack for each level of the file.
const STACK: usize = 256 * 1024 * 1024;

/// How often the ages on screen are said anew.
const AGES: Duration = Duration::from_secs(30);

/// How a check's process is started.
struct Checks(Program);

impl Global for Checks {}

/// Has every window opened from now on judge its folder, with `program` as what a check runs in. A window opened
/// before shows its files' text and says nothing of it.
pub fn check_with(program: Program, cx: &mut App) {
    cx.set_global(Checks(program));
}

/// Something found in a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// Where it is, in the text the server read last.
    pub(crate) range: lsp_types::Range,
    pub(crate) severity: DiagnosticSeverity,
    pub(crate) rule: SharedString,
    message: String,
    /// The tier that found it; none for what is said of the pin.
    tier: Option<String>,
    /// When its check read the text, once that is not the text on screen.
    old_since: Option<SystemTime>,
    /// The version that found it, where that is not the folder's pin, and why it is not.
    from: Option<String>,
}

/// What a finding says of itself apart from its message.
#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Data {
    #[serde(default)]
    stale: bool,
    #[serde(default)]
    checked_at: u64,
}

impl Found {
    fn of(said: lsp_types::Diagnostic) -> Self {
        let data: Data = said.data.and_then(|data| serde_json::from_value(data).ok()).unwrap_or_default();
        // `delurio T1`, or `delurio 0.29.0, no pin T1`; the pin's own finding has `delurio` alone
        let source = said.source.unwrap_or_default();
        let by = source.strip_prefix("delurio ").unwrap_or_default();
        let (from, tier) = by.rsplit_once(' ').unwrap_or(("", by));
        let word = |word: &str| (!word.is_empty()).then(|| word.to_owned());
        Self {
            range: said.range,
            severity: said.severity.unwrap_or(DiagnosticSeverity::ERROR),
            rule: match said.code {
                Some(NumberOrString::String(rule)) => rule.into(),
                Some(NumberOrString::Number(rule)) => rule.to_string().into(),
                None => SharedString::default(),
            },
            message: said.message,
            tier: word(tier),
            old_since: data.stale.then(|| UNIX_EPOCH + Duration::from_millis(data.checked_at)),
            from: word(from),
        }
    }

    /// The finding in words, its tier first, then its age when the text changed since its check.
    #[must_use]
    pub fn words(&self, now: SystemTime) -> String {
        self.said(now, &self.rule)
    }

    /// The same, with the place it is at.
    pub(crate) fn words_at(&self, place: &str, now: SystemTime) -> String {
        self.said(now, &format!("{}, {place}", self.rule))
    }

    /// What it finds, however old it is and whichever tier found it.
    pub(crate) fn about(&self) -> String {
        format!("{} {}", self.rule, self.message)
    }

    fn said(&self, now: SystemTime, rule: &str) -> String {
        let mut words = self.tier.clone().unwrap_or_default();
        if let Some(since) = self.old_since {
            let old = words!("Problems.age", age = age(now.duration_since(since).unwrap_or_default()));
            let _ = write!(words, ", {old}");
        }
        if let Some(from) = &self.from {
            let _ = write!(words, ", {}", said_from(from));
        }
        if !words.is_empty() {
            words.push_str(": ");
        }
        let _ = write!(words, "{} ({rule})", self.message);
        words
    }
}

/// What is said of a version that is the folder's own copy, as the server says `no pin`.
const OWN_COPY: &str = "the folder's own copy";

/// Which version found it, and why it is not the folder's pin or not its release: the server's `0.29.0, no pin`, or
/// `0.29.0, not the pinned 0.28.0`, and [`OWN_COPY`].
fn said_from(from: &str) -> SharedString {
    let (version, why) = from.split_once(", ").unwrap_or((from, ""));
    match (why, why.strip_prefix("not the pinned ")) {
        (OWN_COPY, _) => words!("Problems.fromOwnCopy", version = version),
        ("no pin", _) => words!("Problems.fromNoPin", version = version),
        (_, Some(pinned)) => words!("Problems.fromNotPinned", version = version, pinned = pinned),
        _ => words!("Problems.from", version = from),
    }
}

pub(crate) fn age(age: Duration) -> SharedString {
    let minutes = age.as_secs() / 60;
    match minutes {
        0 => words!("Age.underAMinute"),
        1..60 => words!("Age.minutes", count = minutes),
        _ => words!("Age.hours", count = minutes / 60),
    }
}

/// What the server says unasked.
pub(crate) enum News {
    /// What it found in this file is not what it was, or is older.
    Found(String),
    /// Something of the folder, for the person to read.
    Said(String),
    /// Whether the whole folder was checked is not what it was.
    Checked,
    /// It ended, and says nothing any more.
    Stopped,
}

/// A file the server has the editor's text of.
struct Open {
    version: i32,
    text: Rope,
}

/// The server, as a folder's window talks to it. Files are named by their path from the folder, `/` between its parts.
pub(crate) struct Language {
    /// The path of the window's folder, as the server writes one.
    root: String,
    /// The version of the folder's own copy, where that is what judges: every finding says so.
    own_copy: Option<String>,
    server: Box<dyn Fn(Message)>,
    asked: i32,
    waiting: HashMap<RequestId, oneshot::Sender<Result<Value, String>>>,
    open: HashMap<String, Open>,
    found: BTreeMap<String, Vec<Found>>,
    /// Says the ages anew, while there are any.
    ages: Option<Task<()>>,
    /// Whether the whole folder was checked since the server read its pin.
    is_checked: bool,
    /// Whether the server says so itself. A release from before it could is taken to check on every save.
    tells_of_checks: bool,
}

impl EventEmitter<News> for Language {}

impl Language {
    /// Whether this app was told how to run a check ([`check_with`]). Without it, no server starts.
    pub(crate) fn can_start(cx: &App) -> bool {
        cx.has_global::<Checks>()
    }

    /// Starts the server `judge` names on the folder `served`, which is `folder` or, by its path from that, one in it.
    /// None when it cannot ([`Self::can_start`]).
    ///
    /// # Errors
    ///
    /// The system's error when it gives no thread or does not start the release, or that the folder's path is one the
    /// checker cannot read: it is not valid Unicode.
    pub(crate) fn start(folder: &Place, served: &str, judge: &Judge, cx: &mut App) -> io::Result<Option<Entity<Self>>> {
        let Some(Checks(program)) = cx.try_global::<Checks>() else { return Ok(None) };
        let program = program.clone();
        let root = folder.path().to_str().and_then(|path| path_of(&uri_of(path)));
        let root = root.ok_or_else(|| io::Error::other(words!("Problems.badPath").to_string()))?;

        let (tell, mut news) = mpsc::unbounded();
        // either ends once this end of the connection is gone, with the window or a pin that changed; one that ended
        // before is told of by the end of its news
        let send: Box<dyn Fn(Message)> = match judge {
            Judge::App => Box::new(serve_here(program, Judging::Pinned, tell)?),
            Judge::SessionOwn(_) => Box::new(serve_here(program, Judging::ThisSession, tell)?),
            Judge::OnSave(release) => Box::new(serve_here(program, Judging::OnSave(release.clone()), tell)?),
            Judge::Release(kept) => {
                let sender = release::serve(kept, tell)?;
                Box::new(move |message| drop(sender.send(message)))
            }
            Judge::OwnCopy(copy) => {
                let release = judges::release_of(copy);
                if judges::has_server(copy.version()) {
                    let sender = release::serve(&release, tell)?;
                    Box::new(move |message| drop(sender.send(message)))
                } else {
                    Box::new(serve_here(program, Judging::OnSave(release), tell)?)
                }
            }
            Judge::Absent(version) => return Err(io::Error::other(format!("{version} is not here"))),
        };
        let own_copy = if let Judge::OwnCopy(copy) = judge { Some(copy.version().to_owned()) } else { None };
        let served = if served.is_empty() { root.clone() } else { format!("{root}/{served}") };

        Ok(Some(cx.new(|cx| {
            cx.spawn(async move |language, cx| {
                while let Some(message) = news.next().await {
                    if language.update(cx, |language: &mut Self, cx| language.hear(message, cx)).is_err() {
                        return;
                    }
                }
                let _ = language.update(cx, Self::stopped);
            })
            .detach();
            let mut language = Self {
                root,
                own_copy,
                server: send,
                asked: 0,
                waiting: HashMap::new(),
                open: HashMap::new(),
                found: BTreeMap::new(),
                ages: None,
                is_checked: false,
                tells_of_checks: !matches!(judge, Judge::Release(_) | Judge::OwnCopy(_)),
            };
            drop(language.ask(
                "initialize",
                json!({
                    "rootUri": uri_of(&served),
                    "capabilities": { "experimental": {
                        (delurio_lsp::AGES_CAPABILITY): true,
                        (delurio_lsp::KINDS_CAPABILITY): true,
                        (delurio_lsp::FOLDER_CHECKS_CAPABILITY): true,
                    } },
                }),
            ));
            language.tell("initialized", json!({}));
            language
        })))
    }

    fn tell(&self, method: &str, params: Value) {
        (self.server)(Notification::new(method.to_owned(), params).into());
    }

    /// The server's answer, null when it has none.
    pub(crate) fn ask(&mut self, method: &str, params: Value) -> impl Future<Output = Value> + use<> {
        self.ask_or_why(method, params).map(Result::unwrap_or_default)
    }

    /// The server's answer, or its words for why it gives none.
    fn ask_or_why(&mut self, method: &str, params: Value) -> impl Future<Output = Result<Value, String>> + use<> {
        self.asked += 1;
        let id = RequestId::from(self.asked);
        let (answer, answered) = oneshot::channel();
        self.waiting.insert(id.clone(), answer);
        (self.server)(Request::new(id, method.to_owned(), params).into());
        answered.map(|answer| answer.unwrap_or_else(|_| Err(words!("Problems.checkerStopped").to_string())))
    }

    /// The server's answer about a file.
    pub(crate) fn ask_about(
        &mut self,
        file: &str,
        method: &str,
        mut params: Value,
    ) -> impl Future<Output = Value> + use<> {
        params["textDocument"] = json!({ "uri": self.uri(file) });
        self.ask(method, params)
    }

    /// The same, or why there is none.
    pub(crate) fn ask_about_or_why(
        &mut self,
        file: &str,
        method: &str,
        mut params: Value,
    ) -> impl Future<Output = Result<Value, String>> + use<> {
        params["textDocument"] = json!({ "uri": self.uri(file) });
        self.ask_or_why(method, params)
    }

    /// The flow of a flow.yaml as the graph view draws it, or why there is none. It is asked for by a name beside the
    /// file: for the file's own, releases up to 0.33.0 answer with the first flow that one names.
    pub(crate) fn ask_for_flow(&mut self, file: &str) -> impl Future<Output = Result<Value, String>> + use<> {
        let beside = file.strip_suffix(".yaml").unwrap_or(file);
        let start = json!({ "position": { "line": 0, "character": 0 } });
        self.ask_about_or_why(beside, "delurio/model", start)
    }

    fn uri(&self, file: &str) -> String {
        uri_of(&format!("{}/{file}", self.root))
    }

    /// The server's words with the folder's files named by their path from it, as the window names them.
    pub(crate) fn plainly(&self, words: &str) -> String {
        words.replace(&format!("{}/", self.root), "")
    }

    /// The file at a `file:` URI, when it is in the folder.
    pub(crate) fn file_at(&self, uri: &str) -> Option<String> {
        let path = path_of(uri)?;
        Some(path.strip_prefix(&self.root)?.strip_prefix('/')?.to_owned())
    }

    fn hear(&mut self, message: Message, cx: &mut Context<'_, Self>) {
        match message {
            Message::Response(response) => {
                if let Some(answer) = self.waiting.remove(&response.id) {
                    // whoever asked may have gone on
                    let _ = answer.send(response.response_result.map_err(|error| error.message));
                }
            }
            Message::Notification(said) if said.method == "textDocument/publishDiagnostics" => {
                let Ok(said) = serde_json::from_value::<PublishDiagnosticsParams>(said.params) else { return };
                let Some(file) = self.file_at(said.uri.as_str()) else { return };
                let mut found: Vec<_> = said.diagnostics.into_iter().map(Found::of).collect();
                if let Some(version) = &self.own_copy {
                    for found in &mut found {
                        found.from = Some(format!("{version}, {OWN_COPY}"));
                    }
                }
                found.sort_by_key(|found| (found.range.start, found.range.end));
                self.found.insert(file.clone(), found);
                self.follow_ages(cx);
                cx.emit(News::Found(file));
            }
            Message::Notification(said) if said.method == delurio_lsp::FOLDER_CHECKED => {
                self.tells_of_checks = true;
                self.is_checked = said.params["isChecked"] == true;
                cx.emit(News::Checked);
            }
            // what it shows, and of what it logs the errors: a check that did not start finds nothing
            Message::Notification(said)
                if said.method == "window/showMessage"
                    || said.method == "window/logMessage" && said.params["type"] == 1 =>
            {
                if let Some(words) = said.params["message"].as_str() {
                    cx.emit(News::Said(words.to_owned()));
                }
            }
            Message::Notification(_) | Message::Request(_) => {}
        }
    }

    fn stopped(&mut self, cx: &mut Context<'_, Self>) {
        self.waiting.clear();
        for file in std::mem::take(&mut self.found).into_keys() {
            cx.emit(News::Found(file));
        }
        cx.emit(News::Stopped);
    }

    /// Says the ages anew from time to time, for as long as there are any.
    fn follow_ages(&mut self, cx: &mut Context<'_, Self>) {
        if self.ages.is_some() || self.old().is_empty() {
            return;
        }
        self.ages = Some(cx.spawn(async move |language, cx| {
            loop {
                cx.background_executor().timer(AGES).await;
                let goes_on = language.update(cx, |language, cx| {
                    let old = language.old();
                    if old.is_empty() {
                        language.ages = None;
                    }
                    for file in &old {
                        cx.emit(News::Found(file.clone()));
                    }
                    !old.is_empty()
                });
                if !goes_on.unwrap_or_default() {
                    break;
                }
            }
        }));
    }

    /// The files with a finding older than their text.
    fn old(&self) -> Vec<String> {
        let is_old = |found: &[Found]| found.iter().any(|found| found.old_since.is_some());
        self.found.iter().filter(|(_, found)| is_old(found)).map(|(file, _)| file.clone()).collect()
    }

    /// What was found in a file, from its top.
    pub(crate) fn found(&self, file: &str) -> &[Found] {
        self.found.get(file).map_or(&[], Vec::as_slice)
    }

    /// What was found in the folder, file by file.
    pub(crate) fn all_found(&self) -> impl Iterator<Item = (&str, &[Found])> {
        self.found.iter().map(|(file, found)| (file.as_str(), found.as_slice()))
    }

    /// Gives the server the file's text as it is on screen, whether or not it had one before.
    pub(crate) fn see(&mut self, file: &str, text: &Rope) {
        let uri = self.uri(file);
        let Some(open) = self.open.get_mut(file) else {
            let document = json!({ "uri": uri, "languageId": "yaml", "version": 0, "text": text.to_string() });
            self.open.insert(file.to_owned(), Open { version: 0, text: text.clone() });
            self.tell("textDocument/didOpen", json!({ "textDocument": document }));
            return;
        };
        if open.text == *text {
            return;
        }
        // only what changed: a finding of an older text moves with the words around it
        let (bytes, words) = places::change(&open.text, text);
        let range =
            lsp_types::Range::new(places::place_of(&open.text, bytes.start), places::place_of(&open.text, bytes.end));
        open.version = open.version.wrapping_add(1);
        open.text = text.clone();
        let document = json!({ "uri": uri, "version": open.version });
        self.tell(
            "textDocument/didChange",
            json!({ "textDocument": document, "contentChanges": [{ "range": range, "text": text.slice(words).to_string() }] }),
        );
    }

    /// Says that a file was saved: the folder is checked.
    pub(crate) fn saved(&mut self, file: &str) {
        // an older release does not say when its check ended, and does not check when a pin is saved
        if !self.tells_of_checks && !judges::is_pin_file(file) {
            self.is_checked = true;
        }
        self.tell("textDocument/didSave", json!({ "textDocument": { "uri": self.uri(file) } }));
    }

    /// Whether the whole folder was checked since the server read its pin.
    pub(crate) fn is_checked(&self) -> bool {
        self.is_checked
    }

    /// Says that a file was closed, its edits with it.
    pub(crate) fn close(&mut self, file: &str) {
        if self.open.remove(file).is_some() {
            self.tell("textDocument/didClose", json!({ "textDocument": { "uri": self.uri(file) } }));
        }
    }

    /// Says that a file above the folder, by its whole path, may have changed on disk.
    pub(crate) fn changed_above(&self, file: &str) {
        let change = json!({ "uri": uri_of(file), "type": Change::Changed as u8 });
        self.tell("workspace/didChangeWatchedFiles", json!({ "changes": [change] }));
    }

    /// Says that these files, or folders with all that they hold, changed on disk. The text of an open one is the
    /// editor's.
    pub(crate) fn changed_on_disk(&self, changes: &[(String, Change)]) {
        let changes = changes.iter().filter(|(file, _)| !self.open.contains_key(file));
        let changes: Vec<_> = changes
            .map(|(file, change)| {
                let uri = if file.is_empty() { uri_of(&self.root) } else { self.uri(file) };
                json!({ "uri": uri, "type": *change as u8 })
            })
            .collect();
        if !changes.is_empty() {
            self.tell("workspace/didChangeWatchedFiles", json!({ "changes": changes }));
        }
    }
}

/// Starts this app's own server, on a thread. What it says goes to `tell`, which is closed when it ends.
fn serve_here(
    program: Program,
    judging: Judging,
    tell: mpsc::UnboundedSender<Message>,
) -> io::Result<impl Fn(Message) + use<>> {
    let (server, Connection { sender, receiver }) = Connection::memory();
    thread::Builder::new().name("language".to_owned()).stack_size(STACK).spawn(move || {
        delurio_lsp::serve_as(&server, program, judging);
    })?;
    thread::Builder::new().name("language-news".to_owned()).spawn(move || {
        for message in receiver {
            if tell.unbounded_send(message).is_err() {
                break;
            }
        }
    })?;
    Ok(move |message| drop(sender.send(message)))
}

/// What became of a file on disk, as LSP numbers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    /// It is there, and may be new.
    Made = 1,
    /// Its text changed.
    Changed = 2,
    Deleted = 3,
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::Found;

    fn found(source: &str, stale: bool) -> Found {
        let said = serde_json::json!({
            "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 1 } },
            "severity": 2,
            "code": "state-unreachable",
            "source": source,
            "message": "nothing leads to it",
            "data": { "tier": "T1", "stale": stale, "checkedAt": 60_000 },
        });
        Found::of(serde_json::from_value(said).expect("a diagnostic"))
    }

    #[test]
    fn a_finding_says_its_tier_its_age_and_a_version_not_pinned() {
        for (source, stale, minutes, words) in [
            ("delurio T1", false, 9, "T1: nothing leads to it (state-unreachable)"),
            ("delurio T1", true, 0, "T1, under a minute old: nothing leads to it (state-unreachable)"),
            ("delurio T2", true, 2, "T2, 2 minutes old: nothing leads to it (state-unreachable)"),
            ("delurio T2", true, 61, "T2, 1 hour old: nothing leads to it (state-unreachable)"),
            ("delurio 0.29.0, no pin T1", false, 0, "T1, from 0.29.0, no pin: nothing leads to it (state-unreachable)"),
            (
                "delurio 0.29.0, no pin T1",
                true,
                1,
                "T1, 1 minute old, from 0.29.0, no pin: nothing leads to it (state-unreachable)",
            ),
            (
                "delurio 0.29.0, not the pinned 0.28.0 T0",
                false,
                0,
                "T0, from 0.29.0, not the pinned 0.28.0: nothing leads to it (state-unreachable)",
            ),
            ("delurio", false, 0, "nothing leads to it (state-unreachable)"),
        ] {
            let now = UNIX_EPOCH + Duration::from_secs(60 + minutes * 60);
            assert_eq!(found(source, stale).words(now), words);
        }
    }
}
