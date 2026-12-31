//! The asking machine, as the engine meets it through the tunnel: what it may ask here, and what it is answered
//! (D:tunnel-only-allowed-addresses, D:cli-commands-stay-home, D:cli-secrets-only-when-asked). The engine can open a
//! connection to a listed address, have a command of a binding run by its number, ask a value by its name, take a
//! fixture, and hand over what it found. Nothing else is answered.
//!
//! The requests, each a POST with a JSON body, on the HTTP/2 connection the edge holds as its client:
//!
//! | path | asks | answers |
//! |---|---|---|
//! | `/v1/command` | `binding`, `number`, `scenario`, `as`, `walk` | `ok`, `why`, `kept` |
//! | `/v1/value` | `binding`, `name`, `scenario`, `as`, `walk` | `value`, `secret` |
//! | `/v1/attachment` | `binding`, `number`, `scenario`, `as`, `walk` | `files: [{ name, data }]`, base64 |
//! | `/v1/baseline` | `binding`, `state`, `theme`, `width`, `sha256` | `baseline`: `same`, `none`, or `other` with `data` |
//! | `/v1/picture` | the same, with `picture` and `data` | 204 |
//! | `/v1/flow` | a `FlowResult` | 204 |
//! | `/v1/state` | a `RunState` | 204 |
//!
//! `/v1/baseline` and `/v1/picture` are a gallery's, and are not there in a replay. A refusal is 422 with `error`. `number` counts from 0 a binding's commands (every map with `run`), or its attachments
//! (every `attach`), in the order of the binding as it is read with what it extends, a map before what it holds,
//! leaving out `apps`, `data`, `vars` (a scenario's too), `accounts`, `browser` and `commands`, which hold only words.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::allow::Allowed;
use crate::binding::{Binding, BindingError, Kept, Walk, mask};
use crate::command::{Ended, run};
use crate::gallery::{Baselines, Gallery, Taken};

/// the most a command's output may be, as the engine keeps it
const MAX_OUTPUT: usize = 16 * 1024 * 1024;
/// the most one attachment may weigh, its files together: it crosses in one answer
const MAX_ATTACHMENT: usize = 32 * 1024 * 1024;

/// The paths the engine's requests are at, all POST.
pub mod path {
    /// run a binding's command
    pub const COMMAND: &str = "/v1/command";
    /// give a value by its name
    pub const VALUE: &str = "/v1/value";
    /// give what an `attach` puts into a file input
    pub const ATTACHMENT: &str = "/v1/attachment";
    /// give the baseline of a gallery's capture
    pub const BASELINE: &str = "/v1/baseline";
    /// take one picture of a gallery
    pub const PICTURE: &str = "/v1/picture";
    /// take one flow's result
    pub const FLOW: &str = "/v1/flow";
    /// take where the run is
    pub const STATE: &str = "/v1/state";
}

/// A request about one command or attachment of a binding.
#[derive(Debug, Deserialize)]
struct Numbered {
    /// the binding, as its path was sent
    binding: String,
    /// which of its commands, or of its attachments
    number: usize,
    #[serde(flatten)]
    walk: Walk,
}

#[derive(Debug, Deserialize)]
struct Named {
    binding: String,
    name: String,
    #[serde(flatten)]
    walk: Walk,
}

/// What a command came to.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Ran {
    /// whether it exited 0 and its output holds what the binding expects
    pub ok: bool,
    /// why not, every secret in it masked
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// what the binding keeps of its output for the walk's later steps
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub kept: Kept,
}

/// One step that does not match.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    /// the walk, by its title
    pub walk: String,
    /// the step, by its state's title
    pub step: String,
    /// what the graph expects
    #[serde(default)]
    pub expected: String,
    /// what the app showed
    #[serde(default)]
    pub showed: String,
}

/// A walk that was not made and is no problem: its scenario is skipped, or none leads to it.
#[derive(Debug, Clone, Deserialize)]
pub struct NotWalked {
    /// the walk, by its title
    pub walk: String,
    /// why it was not made
    #[serde(default)]
    pub why: String,
}

/// How a flow's replay came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    /// every step matched
    Matched,
    /// a step did not
    Mismatch,
    /// it could not be walked
    CouldNotRun,
}

/// A picture of a step that did not pass.
#[derive(Debug, Clone, Deserialize)]
pub struct Picture {
    /// its bytes' sha256, which names it
    pub sha256: String,
    /// image/png or image/jpeg
    #[serde(rename = "type")]
    pub kind: String,
    /// its bytes, base64
    pub data: String,
}

/// One flow's result (F(cli.replay) `replaying`: flow by flow).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlowResult {
    /// the binding it was replayed by, as its path was sent
    pub binding: String,
    /// how it came out
    pub outcome: Outcome,
    /// how many walks were made
    #[serde(default)]
    pub walks: u32,
    /// how many steps they had
    #[serde(default)]
    pub steps: u32,
    /// each step that did not match, or why it could not run
    #[serde(default)]
    pub problems: Vec<Problem>,
    /// each walk that was not made, which `walks` does not count
    #[serde(default)]
    pub not_walked: Vec<NotWalked>,
    /// the replay's reports, by name (replay.md, replay.json, coverage.json)
    #[serde(default)]
    pub reports: BTreeMap<String, String>,
    /// the pictures of the steps that did not pass
    #[serde(default)]
    pub pictures: Vec<Picture>,
    /// of a gallery: its states and captures, whose pictures came before it
    #[serde(default)]
    pub gallery: Option<Gallery>,
}

/// Where the run is, as our edge says it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum RunState {
    /// it waits its turn in the cloud's queue
    Queued {
        /// how many runs are ahead of it
        #[serde(default)]
        ahead: u32,
    },
    /// an engine has it
    Running,
    /// it ended
    Ended {
        /// why it failed, when it did (D:ReplayRun.failure)
        #[serde(default)]
        failure: Option<String>,
    },
}

/// What the engine handed over.
#[derive(Debug, Clone)]
pub enum Event {
    /// a flow's result
    Flow(Box<FlowResult>),
    /// a picture of a gallery
    Picture(Box<Taken>),
    /// where the run is
    State(RunState),
}

/// An answer to one request: its status and its JSON body.
pub struct Answer {
    /// the HTTP status
    pub status: u16,
    /// the body
    pub body: Vec<u8>,
}

impl Answer {
    fn json(status: u16, body: &impl Serialize) -> Self {
        Self { status, body: serde_json::to_vec(body).unwrap_or_default() }
    }
    fn refused(status: u16, why: &str) -> Self {
        Self::json(status, &serde_json::json!({ "error": why }))
    }
}

/// What this machine answers with, for one run.
pub struct Home {
    /// the addresses the engine's browser may reach
    pub allowed: Allowed,
    /// the bindings sent, by the path they were sent under
    bindings: HashMap<String, Binding>,
    /// where the baselines are, for a gallery
    baselines: Option<Baselines>,
    /// what each walk's commands kept, by binding and walk
    kept: Mutex<HashMap<(String, String), Kept>>,
    events: mpsc::Sender<Event>,
}

impl Home {
    /// A machine that answers for these bindings, and hands what the engine says to `events`.
    pub fn new(allowed: Allowed, bindings: HashMap<String, Binding>, events: mpsc::Sender<Event>) -> Self {
        Self { allowed, bindings, baselines: None, kept: Mutex::new(HashMap::new()), events }
    }

    /// The same machine, asked for a gallery: it answers for these baselines too.
    pub fn with_baselines(mut self, baselines: Option<Baselines>) -> Self {
        self.baselines = baselines;
        self
    }

    fn binding(&self, name: &str) -> Result<&Binding, BindingError> {
        self.bindings.get(name).ok_or_else(|| BindingError(format!("{name} is no binding of this replay")))
    }

    fn kept(&self, binding: &str, walk: &Walk) -> Kept {
        let all = self.kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        all.get(&(binding.to_string(), walk.walk.clone())).cloned().unwrap_or_default()
    }

    async fn command(&self, p: Numbered, stop: &CancellationToken) -> Result<Ran, BindingError> {
        let binding = self.binding(&p.binding)?;
        let filled = binding.command(p.number, &p.walk, &self.kept(&p.binding, &p.walk))?;
        let failed = |why: String| Ran { ok: false, why: Some(mask(&why, &filled.secrets)), kept: Kept::new() };
        let shown = filled.argv.join(" ");
        let out = match run(&filled.argv, &binding.root, binding.command_time(), MAX_OUTPUT, stop).await {
            Ended::Failed(why) => return Ok(failed(format!("{shown} failed: {why}"))),
            Ended::Done(out) => String::from_utf8_lossy(&out).into_owned(),
        };
        if let Some(expect) = filled.expect.as_ref().filter(|e| !out.contains(e.as_str())) {
            let lines: Vec<&str> = out.trim().lines().collect();
            let end = lines[lines.len().saturating_sub(2)..].join(" ");
            let end: String = end.chars().take(500).collect();
            return Ok(failed(format!("{shown} answered without {expect}: {end}")));
        }
        let kept: Kept = filled.keep.iter().map(|n| (n.clone(), without_line_break(&out).to_string())).collect();
        if !kept.is_empty() {
            let mut all = self.kept.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            all.entry((p.binding, p.walk.walk)).or_default().extend(kept.clone());
        }
        Ok(Ran { ok: true, why: None, kept })
    }

    async fn attachment(&self, p: Numbered, stop: &CancellationToken) -> Result<serde_json::Value, BindingError> {
        let binding = self.binding(&p.binding)?;
        let kept = self.kept(&p.binding, &p.walk);
        let files = match binding.attached_by(p.number, &p.walk, &kept)? {
            Some(filled) => {
                match run(&filled.argv, &binding.root, binding.command_time(), MAX_ATTACHMENT, stop).await {
                    // the engine names it, by the binding's own fileName
                    Ended::Done(bytes) => vec![(String::new(), bytes)],
                    Ended::Failed(why) => {
                        let why = format!("{} failed: {why}", filled.argv.join(" "));
                        return Err(BindingError(mask(&why, &filled.secrets)));
                    }
                }
            }
            None => binding.fixtures(p.number, &p.walk, &kept, MAX_ATTACHMENT as u64)?,
        };
        let files: Vec<_> =
            files.iter().map(|(name, b)| serde_json::json!({ "name": name, "data": BASE64.encode(b) })).collect();
        Ok(serde_json::json!({ "files": files }))
    }

    /// Answers one request of the engine's; `stop` ends the command it runs.
    pub async fn answer(&self, path: &str, body: &[u8], stop: &CancellationToken) -> Answer {
        fn read<T: for<'a> Deserialize<'a>>(body: &[u8]) -> Result<T, Answer> {
            // serde's words may quote the body: only that it could not be read is said
            serde_json::from_slice(body).map_err(|_| Answer::refused(400, "the request is not one this delurio knows"))
        }
        fn answered<T: Serialize>(r: Result<T, BindingError>) -> Answer {
            match r {
                Ok(v) => Answer::json(200, &v),
                Err(e) => Answer::refused(422, &e.0),
            }
        }
        let event = match path {
            path::COMMAND => match read(body) {
                Ok(p) => return answered(self.command(p, stop).await),
                Err(a) => return a,
            },
            path::ATTACHMENT => match read(body) {
                Ok(p) => return answered(self.attachment(p, stop).await),
                Err(a) => return a,
            },
            path::VALUE => {
                let n: Named = match read(body) {
                    Ok(n) => n,
                    Err(a) => return a,
                };
                let given = self.binding(&n.binding).and_then(|b| b.value(&n.name, &n.walk));
                return answered(given.map(|g| serde_json::json!({ "value": g.value, "secret": g.secret })));
            }
            path::BASELINE if let Some(baselines) = &self.baselines => match read(body) {
                Ok(asked) => return answered(baselines.answer(&asked)),
                Err(a) => return a,
            },
            path::PICTURE if let Some(baselines) = &self.baselines => match read(body).map(|p| baselines.take(p)) {
                Ok(Ok(taken)) => Ok(Event::Picture(Box::new(taken))),
                Ok(Err(e)) => return Answer::refused(422, &e.0),
                Err(a) => return a,
            },
            path::FLOW => read(body).map(|f| Event::Flow(Box::new(f))),
            path::STATE => read(body).map(Event::State),
            _ => return Answer::refused(404, "there is nothing here"),
        };
        match event {
            Ok(event) => match self.events.send(event).await {
                Ok(()) => Answer { status: 204, body: Vec::new() },
                Err(_) => Answer::refused(410, "the replay is over here"),
            },
            Err(a) => a,
        }
    }
}

/// A command's output as a `keep` gives it: without the one line break a program ends its last line with.
fn without_line_break(out: &str) -> &str {
    out.strip_suffix('\n').map_or(out, |line| line.strip_suffix('\r').unwrap_or(line))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::allow::Address;
    use crate::testing::Folder;

    fn home(f: &Folder) -> (Home, mpsc::Receiver<Event>) {
        let (tx, rx) = mpsc::channel(8);
        let b = Binding::read(&f.path("b.binding.yaml")).unwrap();
        let allowed = Allowed::new([Address::parse("localhost:1").unwrap()]).unwrap();
        (Home::new(allowed, HashMap::from([("b.binding.yaml".to_string(), b)]), tx), rx)
    }
    fn folder() -> Folder {
        Folder::with(&[
            (
                "b.binding.yaml",
                "kind: binding
flow: x
data: { secret: { dotenv: s.env } }
scenarios:
  a:
    given: {}
    setup:
      - run: [sh, -c, 'echo made-7']
        keep: { made: stdout }
      - run: [sh, -c, 'test \"$0\" = made-7 && echo right', '{made}']
        expect: right
      - run: [sh, -c, 'echo \"denied for $0\" >&2; exit 1', '{secret.PASS}']
      - run: [echo, no]
        expect: 'yes {secret.PASS}'
",
            ),
            ("s.env", "PASS=hunter2\n"),
        ])
    }
    async fn ask(h: &Home, path: &str, body: serde_json::Value) -> (u16, serde_json::Value) {
        let a = h.answer(path, body.to_string().as_bytes(), &CancellationToken::new()).await;
        (a.status, serde_json::from_slice(&a.body).unwrap_or_default())
    }
    fn setup(i: usize, walk: &str) -> serde_json::Value {
        serde_json::json!({ "binding": "b.binding.yaml", "number": i, "scenario": "a", "walk": walk })
    }

    #[tokio::test]
    async fn a_command_runs_by_its_number_and_its_walk_keeps_its_output() {
        let f = folder();
        let (h, _rx) = home(&f);
        assert_eq!(
            ask(&h, path::COMMAND, setup(0, "w1")).await,
            (200, serde_json::json!({ "ok": true, "kept": { "made": "made-7" } }))
        );
        assert_eq!(ask(&h, path::COMMAND, setup(1, "w1")).await.1["ok"], true);
        // another walk kept nothing
        assert_eq!(ask(&h, path::COMMAND, setup(1, "w2")).await.0, 422);
    }

    #[tokio::test]
    async fn what_a_command_says_has_no_secret_in_it() {
        let f = folder();
        let (h, _rx) = home(&f);
        for i in [2, 3] {
            let (status, said) = ask(&h, path::COMMAND, setup(i, "w1")).await;
            assert_eq!((status, &said["ok"]), (200, &serde_json::json!(false)));
            let why = said["why"].as_str().unwrap();
            assert!(why.contains("•••") && !why.contains("hunter2"), "{why}");
        }
    }

    #[tokio::test]
    async fn the_engine_sends_no_command_and_no_argument() {
        let f = folder();
        let (h, _rx) = home(&f);
        let mut sent = setup(0, "w1");
        sent["run"] = serde_json::json!(["touch", f.path("pwned")]);
        sent["number"] = 9.into();
        assert_eq!(ask(&h, path::COMMAND, sent).await.0, 422);
        assert!(!f.path("pwned").exists());
        let mut other = setup(0, "w1");
        other["binding"] = "../other.binding.yaml".into();
        assert_eq!(ask(&h, path::COMMAND, other).await.0, 422);
        assert_eq!(ask(&h, "/v1/shell", serde_json::json!({})).await.0, 404);
    }

    #[tokio::test]
    async fn results_and_states_are_handed_on() {
        let f = folder();
        let (h, mut rx) = home(&f);
        assert_eq!(ask(&h, path::STATE, serde_json::json!({ "state": "queued", "ahead": 2 })).await.0, 204);
        assert!(matches!(rx.recv().await, Some(Event::State(RunState::Queued { ahead: 2 }))));
        assert_eq!(
            ask(&h, path::FLOW, serde_json::json!({ "binding": "b.binding.yaml", "outcome": "mismatch" })).await.0,
            204
        );
        assert!(matches!(rx.recv().await, Some(Event::Flow(r)) if r.outcome == Outcome::Mismatch));
        assert_eq!(ask(&h, path::STATE, serde_json::json!({ "state": "exploded" })).await.0, 400);
        drop(rx);
        assert_eq!(ask(&h, path::STATE, serde_json::json!({ "state": "running" })).await.0, 410);
    }

    #[tokio::test]
    async fn a_gallery_asks_for_its_baselines_and_a_replay_does_not() {
        let f = folder();
        let (h, _rx) = home(&f);
        let asked = serde_json::json!({ "binding": "b.binding.yaml", "state": "cart", "theme": "dark", "width": 390, "sha256": "x" });
        assert_eq!(ask(&h, path::BASELINE, asked.clone()).await.0, 404);
        let bytes = b"\x89PNG\r\n\x1a\n";
        let mut picture = asked.clone();
        picture["picture"] = "capture".into();
        picture["data"] = BASE64.encode(bytes).into();
        picture["sha256"] = crate::gallery::sha256(bytes).into();
        assert_eq!(ask(&h, path::PICTURE, picture.clone()).await.0, 404);

        let (h, mut rx) = home(&f);
        let baselines = Baselines::of(&f.path(""), &h.bindings).unwrap();
        let h = h.with_baselines(Some(baselines));
        assert_eq!(ask(&h, path::BASELINE, asked.clone()).await, (200, serde_json::json!({ "baseline": "none" })));
        assert_eq!(ask(&h, path::PICTURE, picture.clone()).await.0, 204);
        assert!(matches!(rx.recv().await, Some(Event::Picture(p)) if p.binding == "b.binding.yaml"));
        picture["state"] = "../up".into();
        assert_eq!(ask(&h, path::PICTURE, picture).await.0, 422);
        // a folder of that name where the file is looked for: said in this machine's own words
        std::fs::create_dir_all(f.path("gallery/x/cart/dark-390.png")).unwrap();
        let (status, said) = ask(&h, path::BASELINE, asked).await;
        assert_eq!(status, 422);
        assert_eq!(said["error"], "gallery/x/cart/dark-390.png is not a file");
    }
}
