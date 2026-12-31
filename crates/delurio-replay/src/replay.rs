//! `delurio replay` (F(cli.replay)): the checkout's graphs replayed by delurio's engine on the app that runs here. It
//! exits 0 only when every step matched, 1 when one did not, 2 when it could not run or was refused, 130 when it was
//! interrupted; whatever happened, what it started comes down.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use delurio_core::check::graph_files;
use delurio_core::config::{self, Config};
use delurio_core::js::Value;
use delurio_core::yaml::read_yaml;
use serde::Deserialize;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::allow::{Address, Allowed};
use crate::app::{READY_WITHIN, ready_address, start};
use crate::binding::{Binding, normal};
use crate::ci;
use crate::command::Group;
use crate::engine;
use crate::gallery::{Baselines, Gallery, Out};
use crate::home::{Event, FlowResult, Home, Outcome, RunState};
use crate::keep::Keep;
use crate::kept::{Keeps, steps_of};
use crate::login::access_token;
use crate::panel::{Answer, Panel, is_loopback};
use crate::report;
use crate::tunnel::{DialError, TunnelError, keep_open};

/// the most the graphs and bindings of one replay weigh together, as the panel takes a request
const MAX_FILES: usize = 6 * 1024 * 1024;
/// the most one of them weighs
const MAX_FILE: usize = 1024 * 1024;

mod here;

/// `delurio replay`'s usage
pub const REPLAY_USAGE: &str =
    "  delurio replay [flow]... --project <id> [--start \"<command>\"] [--ready <address>]... [--allow <host:port>]...
                 [--bindings <folder>]... [--out <folder>] [--queue-timeout <seconds>] [--no-pictures]
                 [--here [--pictures]] [--gallery [--update-baselines] [--a11y report|fail|off]]
    have delurio's engine walk the app that runs here, through one connection this machine opens, and hold it to the
    graphs; every flow with a binding, or the ones named. The engine reaches the bindings' apps and each --allow,
    nothing else. --project (or DELURIO_PROJECT) is the panel's project. --start brings the app up first and takes it
    down after, once each --ready address (the bindings' apps unless given) answers. A person signs in once with
    delurio login; a CI job needs no secret. Reports go to .delurio/replay unless --out says otherwise.
    --here walks the app on this machine instead, in its own Chromium: the engine's program is fetched once and its
    signature checked, no connection to delurio's is opened, and the report alone goes to the panel, with the pictures of
    failed steps only where --pictures asks for them.
    --gallery captures every state of the flows with a screen instead, in each theme and width of the binding's gallery,
    scans each for WCAG 2.2 AA, and holds each capture to its baseline, a file of this checkout; its page and pictures go
    to .delurio/gallery. --update-baselines makes the captures the baselines once every flow is walked. --a11y fail fails
    on a finding, off scans nothing.
    exit: 0 every step matched, or every capture is its baseline's, 1 one did not or is not, 2 it could not run,
    130 interrupted";

/// How a replay ends.
#[derive(Debug, Clone, PartialEq, Eq)]
enum End {
    Matched,
    Mismatch,
    /// refused, or could not run, and why
    Not(String),
    Interrupted,
}

impl End {
    fn code(&self) -> i32 {
        match self {
            Self::Matched => 0,
            Self::Mismatch => 1,
            Self::Not(_) => 2,
            Self::Interrupted => 130,
        }
    }
}

/// what the command line asks for
#[derive(Debug, PartialEq, Eq)]
struct Asked {
    flows: Vec<String>,
    project: String,
    start: Option<String>,
    ready: Vec<Url>,
    allow: Vec<Address>,
    bindings: Vec<String>,
    out: Option<String>,
    queue: Duration,
    pictures: bool,
    /// walked on this machine, and not through the tunnel
    here: bool,
    gallery: Option<AskedGallery>,
}

/// what `--gallery` asks for
#[derive(Debug, Clone, PartialEq, Eq)]
struct AskedGallery {
    /// the captures become the baselines
    update: bool,
    /// what a WCAG finding does: `report`, `fail` or `off`
    a11y: String,
}

fn asked(args: &[String], env: impl Fn(&str) -> Option<String>) -> Result<Asked, String> {
    let mut a = Asked {
        flows: Vec::new(),
        project: String::new(),
        start: None,
        ready: Vec::new(),
        allow: Vec::new(),
        bindings: Vec::new(),
        out: None,
        queue: Duration::from_secs(1800),
        pictures: true,
        here: false,
        gallery: None,
    };
    let (mut gallery, mut update, mut a11y, mut pictures) = (false, false, None, None);
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().cloned().ok_or_else(|| format!("{arg} takes a value"));
        match arg.as_str() {
            "--project" => a.project = value()?,
            "--start" => a.start = Some(value()?),
            "--ready" => {
                let v = value()?;
                a.ready.push(ready_address(&v).ok_or_else(|| format!("--ready {v} is not an address"))?);
            }
            "--allow" => {
                let v = value()?;
                a.allow.push(Address::parse(&v).ok_or_else(|| {
                    format!("--allow {v} is not an address: write host:port, such as localhost:8080")
                })?);
            }
            "--bindings" => a.bindings.push(value()?),
            "--out" => a.out = Some(value()?),
            "--queue-timeout" => {
                let v = value()?;
                let seconds = v.parse().ok().filter(|s| *s > 0);
                a.queue = Duration::from_secs(
                    seconds.ok_or_else(|| format!("--queue-timeout {v} is not a number of seconds"))?,
                );
            }
            "--no-pictures" => pictures = Some(false),
            "--pictures" => pictures = Some(true),
            "--here" => a.here = true,
            "--gallery" => gallery = true,
            "--update-baselines" => update = true,
            "--a11y" => {
                let v = value()?;
                if !matches!(v.as_str(), "report" | "fail" | "off") {
                    return Err(format!("--a11y {v}: report, fail or off"));
                }
                a11y = Some(v);
            }
            flag if flag.starts_with('-') => return Err(format!("{flag} is not known here")),
            flow => a.flows.push(flow.to_string()),
        }
    }
    // from a run walked here no picture of a page leaves this machine unless it is asked for
    a.pictures = pictures.unwrap_or(!a.here);
    if gallery && a.here {
        return Err("--gallery is not taken on this machine yet: leave out --here".into());
    }
    if gallery {
        a.gallery = Some(AskedGallery { update, a11y: a11y.unwrap_or_else(|| "report".into()) });
    } else if update || a11y.is_some() {
        return Err(format!("{} is for --gallery", if update { "--update-baselines" } else { "--a11y" }));
    }
    if a.project.is_empty() {
        a.project = env("DELURIO_PROJECT")
            .filter(|p| !p.is_empty())
            .ok_or("--project <id> is missing (or DELURIO_PROJECT): the project's id is in its address in the panel")?;
    }
    Ok(a)
}

/// the checkout: its root and its commit
fn checkout(at: &str) -> Result<(PathBuf, String), String> {
    let git = |args: &[&str]| {
        let out = Command::new("git").args(args).current_dir(at).output().ok().filter(|o| o.status.success())?;
        Some(String::from_utf8(out.stdout).ok()?.trim_end().to_string())
    };
    let root = git(&["rev-parse", "--show-toplevel"]).ok_or("this is not a git checkout")?;
    let commit = git(&["rev-parse", "--verify", "HEAD^{commit}"]).ok_or("the checkout has no commit yet")?;
    let root = Path::new(&root).canonicalize().map_err(|e| format!("{root}: {e}"))?;
    Ok((root, commit))
}

fn yaml_files(folder: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let read = std::fs::read_dir(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    let mut entries: Vec<_> = read.flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        // a link is not followed: it may lead out of the checkout
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() && !name.starts_with('.') && name != "node_modules" {
            yaml_files(&entry.path(), out)?;
        } else if kind.is_file() && name.ends_with(".yaml") {
            out.push(entry.path());
        }
    }
    Ok(())
}

/// what a replay sends of the checkout, and what it keeps of it to answer the engine
#[derive(Debug)]
struct Sent {
    /// each file's text by its path from the checkout's root
    files: BTreeMap<String, String>,
    /// the bindings replayed, by path
    bindings: HashMap<String, Binding>,
    /// the name each binding's report goes by: its flow, or its own file's name where a flow has several
    names: BTreeMap<String, String>,
    /// the flows replayed, each with its folder and its bindings
    flows: Vec<engine::Flow>,
    /// what of the checkout is left out, and why
    notes: Vec<String>,
}

/// The files of the flows to replay (D:requestCliReplay `files`): flow.yaml, ui.yaml, the catalogs beside it and the
/// bindings with what they extend, as the working tree has them. Never a helper script or a data file.
fn gather(
    root: &Path,
    graphs: &[PathBuf],
    bindings: &[PathBuf],
    flows: &[String],
    gallery: bool,
) -> Result<Sent, String> {
    let mut all = Vec::new();
    for folder in graphs {
        let mut found = Vec::new();
        graph_files(&folder.to_string_lossy(), &mut found);
        all.extend(found.into_iter().map(PathBuf::from));
    }
    let mut at_flow: BTreeMap<String, PathBuf> = BTreeMap::new();
    for file in all.iter().filter(|f| f.file_name().is_some_and(|n| n == "flow.yaml")) {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let doc = read_yaml(&text).map_err(|e| format!("{}: {}", file.display(), e.first_line()))?;
        if let Some(id) = doc.get("id").and_then(Value::as_str) {
            at_flow.insert(id.to_string(), file.parent().unwrap_or(root).to_path_buf());
        }
    }
    if let Some(unknown) = flows.iter().find(|f| !at_flow.contains_key(*f)) {
        return Err(format!("there is no flow {unknown} in {}", list(graphs, root)));
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    for folder in graphs.iter().chain(bindings) {
        yaml_files(folder, &mut candidates)?;
    }
    let mut chosen: BTreeMap<PathBuf, Binding> = BTreeMap::new();
    for file in candidates {
        let Ok(text) = std::fs::read_to_string(&file) else { continue };
        let Ok(doc) = read_yaml(&text) else { continue };
        // one that names no flow, or none of these graphs, is there for others to extend
        let of = doc.get("flow").and_then(Value::as_str);
        let is_binding = doc.get("kind").and_then(Value::as_str) == Some("binding");
        let extends = doc.get("extends").is_some();
        if !is_binding || (of.is_none() && !extends) || of.is_some_and(|f| !at_flow.contains_key(f)) {
            continue;
        }
        let binding = match Binding::read(&normal(&file)) {
            Ok(b) => b,
            Err(_) if of.is_none() => continue,
            Err(e) => return Err(e.0),
        };
        if at_flow.contains_key(&binding.flow) && (flows.is_empty() || flows.contains(&binding.flow)) {
            chosen.insert(binding.file.clone(), binding);
        }
    }
    let mut notes = only_walked(&mut chosen);
    if let Some(unbound) = flows.iter().find(|f| !chosen.values().any(|b| b.flow == **f)) {
        return Err(format!("{unbound} has no binding: a replay needs one to know how to walk the app (SPEC.md §7)"));
    }
    if chosen.is_empty() {
        return Err(format!("no flow in {} has a binding: a replay needs one (SPEC.md §7)", list(graphs, root)));
    }
    if gallery {
        notes.extend(of_gallery(root, &at_flow, &mut chosen)?);
    }
    let mut paths: HashSet<PathBuf> = HashSet::new();
    for binding in chosen.values() {
        paths.extend(binding.files.iter().cloned());
        let folder = &at_flow[&binding.flow];
        paths.insert(folder.join("flow.yaml"));
        let ui = folder.join("ui.yaml");
        if ui.is_file() {
            paths.insert(ui);
        }
        if let Ok(catalogs) = std::fs::read_dir(folder.join("catalog")) {
            let json = |p: &PathBuf| p.extension().is_some_and(|e| e == "json");
            paths.extend(catalogs.flatten().map(|e| e.path()).filter(json));
        }
    }
    let mut files = BTreeMap::new();
    for path in paths {
        let name = in_checkout(root, &path)?;
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{name}: {e}"))?;
        if text.len() > MAX_FILE {
            return Err(format!("{name} is larger than a replay takes (1 MiB a file)"));
        }
        files.insert(name, text);
    }
    if files.iter().map(|(k, v)| k.len() + v.len()).sum::<usize>() > MAX_FILES {
        return Err("the graphs are larger than one replay takes (6 MiB together): name the flows to replay".into());
    }
    let mut named = BTreeMap::new();
    for binding in chosen.values() {
        let several = chosen.values().filter(|b| b.flow == binding.flow).count() > 1;
        let file = binding.file.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let own = file.trim_end_matches(".yaml").trim_end_matches(".binding").to_string();
        // a flow's id is a graph's word: only what a folder's name may hold is kept of it
        let name = if several { format!("{} ({own})", binding.flow) } else { binding.flow.clone() };
        named.insert(in_checkout(root, &binding.file)?, name);
    }
    let mut walked: BTreeMap<String, engine::Flow> = BTreeMap::new();
    for binding in chosen.values() {
        let dir = in_checkout(root, &at_flow[&binding.flow])?;
        let new = || engine::Flow { flow: binding.flow.clone(), dir, bindings: Vec::new() };
        walked.entry(binding.flow.clone()).or_insert_with(new).bindings.push(in_checkout(root, &binding.file)?);
    }
    let bindings = chosen.into_values().map(|b| Ok((in_checkout(root, &b.file)?, b))).collect::<Result<_, String>>()?;
    Ok(Sent { files, bindings, names: named, flows: walked.into_values().collect(), notes })
}

/// Leaves of the bindings those that no other one extends, as the panel does: a base is walked through what extends it,
/// and no result comes for it alone. A flow left with none is said.
fn only_walked(chosen: &mut BTreeMap<PathBuf, Binding>) -> Vec<String> {
    let extended: HashSet<PathBuf> = chosen.values().flat_map(|b| b.files.iter().skip(1).cloned()).collect();
    let before: BTreeSet<String> = chosen.values().map(|b| b.flow.clone()).collect();
    chosen.retain(|file, _| !extended.contains(file));
    let left = before.iter().filter(|f| !chosen.values().any(|b| b.flow == **f));
    left.map(|f| format!("{f} is not walked: its binding is only a base, which another flow's binding extends"))
        .collect()
}

/// Leaves of the bindings those a gallery is captured through: of each flow with a screen, the first by its path, as a
/// runner takes them. What it leaves out is said.
fn of_gallery(
    root: &Path,
    at_flow: &BTreeMap<String, PathBuf>,
    chosen: &mut BTreeMap<PathBuf, Binding>,
) -> Result<Vec<String>, String> {
    let mut by_flow: BTreeMap<String, Vec<(String, PathBuf)>> = BTreeMap::new();
    for binding in chosen.values() {
        let of = by_flow.entry(binding.flow.clone()).or_default();
        of.push((in_checkout(root, &binding.file)?, binding.file.clone()));
    }
    let mut notes = Vec::new();
    let mut kept = HashSet::new();
    for (flow, mut bindings) in by_flow {
        bindings.sort();
        if !at_flow[&flow].join("ui.yaml").is_file() {
            notes.push(format!("{flow} has no screen, and is not captured"));
            continue;
        }
        if let [(first, _), _, ..] = &bindings[..] {
            notes.push(format!("{flow} has {} bindings: it is captured through {first}", bindings.len()));
        }
        kept.extend(bindings.into_iter().next().map(|b| b.1));
    }
    chosen.retain(|file, _| kept.contains(file));
    if chosen.is_empty() {
        return Err("no flow to capture has a binding and a screen (ui.yaml): a gallery needs both".into());
    }
    Ok(notes)
}

fn list(folders: &[PathBuf], root: &Path) -> String {
    let names: Vec<String> =
        folders.iter().map(|f| f.strip_prefix(root).unwrap_or(f).to_string_lossy().into_owned()).collect();
    names.join(", ")
}

/// a file's path from the checkout's root, with `/`; the file itself must be in it, links followed
fn in_checkout(root: &Path, file: &Path) -> Result<String, String> {
    let real = file.canonicalize().map_err(|e| format!("{}: {e}", file.display()))?;
    match (real.starts_with(root), file.strip_prefix(root)) {
        (true, Ok(name)) => Ok(name.to_string_lossy().replace('\\', "/")),
        _ => Err(format!("{} is outside this checkout, and is not sent", file.display())),
    }
}

/// The addresses the engine's browser may reach: the bindings' apps, and each --allow.
fn allowed(sent: &Sent, more: &[Address]) -> Result<Allowed, String> {
    let mut addresses = more.to_vec();
    for (name, binding) in &sent.bindings {
        for (app, url) in binding.apps() {
            addresses.push(
                Address::of_url(&url)
                    .ok_or_else(|| format!("{name}: apps.{app} is {url}, which is no http or https address"))?,
            );
        }
    }
    Allowed::new(addresses).map_err(|e| e.to_string())
}

/// the run as the panel answers it (D:requestCliReplay), its ticket shown this once
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Run {
    id: String,
    /// its page in the panel
    url: String,
    /// of a run our cloud's engine walks
    tunnel: Option<Tunnel>,
    /// of a run walked here
    report: Option<Reporting>,
}

/// what a run walked here is reported with: a token of this run alone
#[derive(Deserialize)]
struct Reporting {
    token: String,
}

#[derive(Deserialize)]
struct Tunnel {
    /// our edge's address
    address: String,
    ticket: String,
}

/// What a refusal of the panel's says to the person or the CI job, and what to do.
fn refusal(answer: &Answer, in_ci: bool) -> String {
    let said = answer.text("message").or_else(|| answer.text("detail")).map(report::plain);
    let code = answer.text("error").or_else(|| answer.text("code")).unwrap_or_default();
    let ours = match code {
        "NOT_SIGNED_IN" => "nobody is signed in: run delurio login",
        "NOT_ALLOWED" => "you may not replay in this project: ask an owner or an admin of its workspace",
        "CI_TOKEN_INVALID" => {
            "delurio did not take this CI's token: the project must be connected to this repository, and the token made for delurio's audience"
        }
        "CI_TURNED_OFF" => {
            "this project's replays from CI are turned off: an owner or an admin turns them on in its settings"
        }
        "FORK_REFUSED" => "a pull request from a fork is not replayed yet",
        "GRAPHS_INVALID" => "the graphs do not load: run delurio check",
        "NOT_BOUND" => "no flow to replay has a binding",
        "LIMIT_REACHED" => "the workspace has started as many replays this hour as it may: try again later",
        "ENGINE_NOT_GIVEN" => "delurio does not give its engine to this project's workspace yet: leave out --here",
        "REPLAY_UNAVAILABLE" => "delurio cannot take a replay now: try again later",
        _ if answer.status == 401 && !in_ci => "nobody is signed in: run delurio login",
        _ if answer.status == 404 => "there is no such project, or this panel takes no replay from a command line yet",
        _ => "",
    };
    match (ours, said) {
        ("", Some(said)) => said,
        ("", None) => format!("the panel answered {}", answer.status),
        (ours, Some(said)) if matches!(code, "GRAPHS_INVALID" | "LIMIT_REACHED") => format!("{ours} ({said})"),
        (ours, _) => ours.to_string(),
    }
}

/// why a run failed, in words (D:ReplayRun.failure)
fn failure(code: &str) -> String {
    match code {
        "APP_UNREACHABLE" => "the app did not answer through the tunnel".into(),
        "SIGN_IN_FAILED" => "a binding's sign-in did not work".into(),
        "BINDING_INVALID" => "a binding does not load, or no flow could be walked".into(),
        "CLOUD_UNAVAILABLE" => "delurio's cloud could not walk it: try again".into(),
        "TOO_LARGE" => "it is larger than one replay takes: name fewer flows".into(),
        "TUNNEL_LOST" => "the tunnel stayed down for 60 seconds".into(),
        other => format!("the run failed ({})", report::plain(other)),
    }
}

/// `work` on a thread of its own: the keychain and the HTTPS client each block, and one brings a runtime of its own
async fn aside<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = oneshot::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    rx.await.ok()
}

/// Waits for Ctrl+C, or the signal a CI cancels a job with.
struct Interrupts(mpsc::Receiver<()>);

impl Interrupts {
    fn listen() -> Self {
        let (tx, rx) = mpsc::channel(1);
        #[cfg(unix)]
        {
            use tokio::signal::unix::{SignalKind, signal};
            for kind in [SignalKind::interrupt(), SignalKind::terminate(), SignalKind::hangup()] {
                if let Ok(mut came) = signal(kind) {
                    let tx = tx.clone();
                    tokio::spawn(async move {
                        while came.recv().await.is_some() {
                            let _ = tx.try_send(());
                        }
                    });
                }
            }
        }
        #[cfg(not(unix))]
        tokio::spawn(async move {
            while tokio::signal::ctrl_c().await.is_ok() {
                let _ = tx.try_send(());
            }
        });
        Self(rx)
    }
    async fn came(&mut self) {
        if self.0.recv().await.is_none() {
            std::future::pending::<()>().await;
        }
    }
}

/// everything `delurio replay` works from once its arguments and the checkout are read
struct Job<'k> {
    /// who keeps what is walked
    keeps: &'k dyn Keeps,
    asked: Asked,
    panel: Panel,
    root: PathBuf,
    commit: String,
    sent: Sent,
    allowed: Allowed,
    out: PathBuf,
    gallery: Option<GalleryJob>,
}

/// what a gallery works with on this machine
struct GalleryJob {
    asked: AskedGallery,
    baselines: Baselines,
    out: Out,
}

fn prepare<'k>(args: &[String], config: Option<&Config>, keeps: &'k dyn Keeps) -> Result<Job<'k>, String> {
    let asked = asked(args, |n| std::env::var(n).ok())?;
    let panel = Panel::of_environment()?;
    let (root, commit) = checkout(config.map_or(".", |c| &c.dir))?;
    let here = std::env::current_dir().map_err(|e| e.to_string())?;
    let folder = |f: &str| {
        let path = here.join(f);
        path.canonicalize().map_err(|e| format!("{f}: {e}"))
    };
    let graphs: Vec<String> = config.map_or_else(|| vec![config::DEFAULT_GRAPHS.to_string()], Config::graph_folders);
    let graphs = graphs.iter().map(|g| folder(g)).collect::<Result<Vec<_>, _>>()?;
    let bindings = asked.bindings.iter().map(|b| folder(b)).collect::<Result<Vec<_>, _>>()?;
    let sent = gather(&root, &graphs, &bindings, &asked.flows, asked.gallery.is_some())?;
    let allowed = allowed(&sent, &asked.allow)?;
    let gallery = match asked.gallery.clone() {
        None => None,
        Some(gallery) => Some(GalleryJob {
            asked: gallery,
            baselines: Baselines::of(&root, &sent.bindings).map_err(|e| e.0)?,
            out: match &asked.out {
                None => Out::of_checkout(&root),
                Some(o) => Out::at_folder(&here.join(o)).map_err(|e| format!("--out {o}: {e}"))?,
            },
        }),
    };
    let out = asked.out.as_ref().map_or_else(|| root.join(".delurio").join("replay"), |o| here.join(o));
    Ok(Job { keeps, asked, panel, root, commit, sent, allowed, out, gallery })
}

/// what proves who asks: the CI job's own token, or the person's
fn proof(panel: &Panel) -> Result<String, String> {
    let env = |n: &str| std::env::var(n).ok();
    match ci::detect(env) {
        Some(ci) => ci::token(ci, panel, env),
        None => access_token(panel, &Keep::of_environment()).map_err(|e| e.to_string()),
    }
}

/// asks the panel for the run (F(cli.replay) `asking`)
fn ask(panel: &Panel, body: &serde_json::Value) -> Result<Run, String> {
    let token = proof(panel)?;
    let answer = panel.post_json(&format!("{}/cli/replays", panel.origin), &token, body).map_err(|e| e.to_string())?;
    if !answer.is_ok() {
        return Err(refusal(&answer, ci::detect(|n| std::env::var(n).ok()).is_some()));
    }
    answer.read().ok_or_else(|| "the panel's answer cannot be read: this delurio may be too old".into())
}

/// our edge's address: a WebSocket over TLS, or a plain one on this machine alone
fn edge(address: &str) -> Result<Url, String> {
    let url = Url::parse(address).ok().filter(|u| u.scheme() == "wss" || (u.scheme() == "ws" && is_loopback(u)));
    url.ok_or_else(|| "the panel gave no address of delurio's edge".into())
}

/// How the run ended, from its last state and the results that came: matched only when every binding sent was replayed
/// and every step matched.
fn verdict(names: &BTreeMap<String, String>, results: &BTreeMap<String, Outcome>, failed: Option<&str>) -> End {
    if results.values().any(|o| *o == Outcome::Mismatch) {
        return End::Mismatch;
    }
    if let Some(code) = failed {
        return End::Not(failure(code));
    }
    if let Some((_, name)) = names.iter().find(|(b, _)| results.get(*b) == Some(&Outcome::CouldNotRun)) {
        return End::Not(format!("{name} could not be walked"));
    }
    match names.iter().find(|(b, _)| !results.contains_key(*b)) {
        Some((_, name)) => End::Not(format!("the run ended with no result for {name}")),
        None => End::Matched,
    }
}

/// How a gallery ended: as a replay does, but one that did not come whole could not run, whatever came of it, since its
/// baselines are only written from a whole one (F(cli.replay) `unfinished-gallery-writes-no-baseline`).
fn gallery_verdict(
    names: &BTreeMap<String, String>,
    results: &BTreeMap<String, Outcome>,
    galleries: &BTreeMap<String, Gallery>,
    failed: Option<&str>,
) -> End {
    let not = names.iter().find(|(b, _)| results.get(*b) == Some(&Outcome::CouldNotRun));
    if let Some((_, name)) = not {
        return End::Not(format!("{name} could not be captured"));
    }
    if let Some(code) = failed {
        return End::Not(failure(code));
    }
    match names.iter().find(|(b, _)| !galleries.contains_key(*b)) {
        Some((_, name)) => End::Not(format!("the run ended with no gallery of {name}")),
        None => verdict(names, results, None),
    }
}

/// Makes a whole gallery's captures the baselines, where that was asked for, and says which changed.
fn updated(job: &Job<'_>, galleries: &BTreeMap<String, Gallery>, end: End) -> End {
    let Some(g) = job.gallery.as_ref().filter(|g| g.asked.update) else { return end };
    if !matches!(end, End::Matched | End::Mismatch) {
        return end;
    }
    match g.baselines.update(&g.out, &job.sent.names, galleries) {
        Ok(changed) => {
            print(&changed.lines());
            end
        }
        Err(e) => End::Not(e.0),
    }
}

fn said(result: &FlowResult, job: &Job<'_>) {
    let name = &job.sent.names[&result.binding];
    if let Some(flow) = job.sent.flows.iter().find(|f| f.bindings.contains(&result.binding)) {
        job.keeps.walked(&flow.flow, &steps_of(result));
    }
    print(&report::lines(name, result));
    if let Some(g) = &job.gallery {
        match g.out.reports(name, &result.reports) {
            Ok(page) if result.gallery.is_some() => print(&format!("  {}\n", page.display())),
            Ok(_) => {}
            Err(e) => eprintln!("delurio replay: the reports of {name} could not be written: {e}"),
        }
        return;
    }
    if let Err(e) = report::write(&job.out, &report::folder_name(name), result) {
        eprintln!("delurio replay: the reports of {name} could not be written: {e}");
    }
}

fn print(text: &str) {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(text.as_bytes()).and_then(|()| out.flush());
}

/// how a run ended whose tunnel did before it, `was_up` when the tunnel had been open
fn closed(ended: Result<Result<(), TunnelError>, tokio::task::JoinError>, was_up: bool) -> End {
    End::Not(match ended {
        Ok(Err(TunnelError::Dial(DialError::TicketInvalid))) if was_up => "the run was given up".into(),
        Ok(Err(e)) => e.to_string(),
        _ => "the tunnel closed".into(),
    })
}

/// Follows the run through the tunnel until it ends (F(cli.replay) `connecting`, `replaying`).
async fn follow(job: &mut Job<'_>, run: &Run, interrupts: &mut Interrupts) -> End {
    let Some(given) = &run.tunnel else { return End::Not("the panel gave the run no tunnel".into()) };
    let edge = match edge(&given.address) {
        Ok(e) => e,
        Err(why) => return End::Not(why),
    };
    let (tx, mut events) = mpsc::channel(16);
    // what it ran on this machine is not said again to the engine: only the names and the results are read from here on
    let home = Home::new(job.allowed.clone(), std::mem::take(&mut job.sent.bindings), tx);
    let home = Arc::new(home.with_baselines(job.gallery.as_ref().map(|g| g.baselines.clone())));
    let stop = CancellationToken::new();
    let up = Arc::new(AtomicBool::new(false));
    let is_up = up.clone();
    let opened = move |again: bool| {
        is_up.store(true, Ordering::Relaxed);
        eprintln!("{}", if again { "the tunnel is open again" } else { "the tunnel is open" });
    };
    let mut tunnel = tokio::spawn(keep_open(home, edge, given.ticket.clone(), stop.clone(), opened));
    let give_up = tokio::time::sleep_until(Instant::now() + job.asked.queue);
    tokio::pin!(give_up);
    let (mut waiting, mut ahead, mut tunnel_over) = (true, None, false);
    let (mut results, mut galleries) = (BTreeMap::new(), BTreeMap::new());
    let end = loop {
        tokio::select! {
            // a result that came is read before an end that came with it
            biased;
            event = events.recv() => match event {
                Some(Event::Flow(result)) => {
                    waiting = false;
                    if job.sent.names.contains_key(&result.binding) {
                        said(&result, job);
                        results.insert(result.binding.clone(), result.outcome);
                        if let Some(gallery) = result.gallery {
                            galleries.insert(result.binding, gallery);
                        }
                    }
                }
                Some(Event::Picture(taken)) => {
                    waiting = false;
                    if let (Some(g), Some(name)) = (&job.gallery, job.sent.names.get(&taken.binding))
                        && let Err(e) = g.out.picture(name, &taken)
                    {
                        eprintln!("delurio replay: a picture of {name} could not be written: {e}");
                    }
                }
                Some(Event::State(RunState::Queued { ahead: n })) => {
                    if ahead.replace(n) != Some(n) {
                        eprintln!("waiting for an engine: {n} ahead");
                    }
                }
                Some(Event::State(RunState::Running)) => {
                    if std::mem::replace(&mut waiting, false) {
                        eprintln!("an engine is walking the app");
                    }
                }
                Some(Event::State(RunState::Ended { failure })) => {
                    let failure = failure.as_deref();
                    break if job.gallery.is_some() {
                        updated(job, &galleries, gallery_verdict(&job.sent.names, &results, &galleries, failure))
                    } else {
                        verdict(&job.sent.names, &results, failure)
                    };
                }
                // the events end with the tunnel, which holds their sender: how it ended says why
                None => {
                    tunnel_over = true;
                    break closed((&mut tunnel).await, up.load(Ordering::Relaxed));
                }
            },
            ended = &mut tunnel => {
                tunnel_over = true;
                break closed(ended, up.load(Ordering::Relaxed));
            }
            () = &mut give_up, if waiting => {
                break End::Not(format!("no engine took the run within {} seconds (--queue-timeout)", job.asked.queue.as_secs()));
            }
            () = interrupts.came() => break End::Interrupted,
        }
    };
    stop.cancel();
    if !tunnel_over {
        let _ = tokio::time::timeout(Duration::from_secs(10), tunnel).await;
    }
    end
}

async fn replayed(job: &mut Job<'_>) -> End {
    let mut interrupts = Interrupts::listen();
    let program = if job.asked.here {
        let (panel, project) = (job.panel.clone(), job.asked.project.clone());
        let given = std::env::var("DELURIO_ENGINE").ok();
        let fetched = aside(move || engine::program(&panel, &project, given, || proof(&panel))).await;
        match fetched {
            Some(Ok(program)) => Some(program),
            Some(Err(why)) => return End::Not(format!("{why}; without --here delurio's cloud walks it")),
            None => return End::Not("the engine could not be fetched".into()),
        }
    } else {
        None
    };
    let reaches = if program.is_some() {
        "delurio's engine, on this machine, may reach only"
    } else {
        "delurio's engine may reach, through this machine, only"
    };
    print(&format!("{reaches}:\n{}\n", {
        let lines: Vec<String> = job.allowed.list().iter().map(|a| format!("  {a}")).collect();
        lines.join("\n")
    }));
    for note in &job.sent.notes {
        print(&format!("{}\n", report::plain(note)));
    }
    if let Some(g) = &job.gallery {
        for name in job.sent.names.values() {
            if let Err(e) = g.out.clear(name) {
                return End::Not(e.0);
            }
        }
    }
    let mut app: Option<Group> = None;
    if let Some(line) = job.asked.start.clone() {
        let ready: Vec<Url> = if job.asked.ready.is_empty() {
            let apps = job.sent.bindings.values().flat_map(Binding::apps).filter_map(|(_, u)| ready_address(&u));
            apps.collect::<BTreeSet<_>>().into_iter().collect()
        } else {
            job.asked.ready.clone()
        };
        // dropped at an interrupt, and what it started with it
        tokio::select! {
            up = start(&line, &ready, READY_WITHIN) => match up {
                Ok(group) => app = Some(group),
                Err(why) => return End::Not(why),
            },
            () = interrupts.came() => return End::Interrupted,
        }
    }
    let mut body = serde_json::json!({
        "project": job.asked.project,
        "commit": job.commit,
        "files": job.sent.files,
        "pictures": job.asked.pictures,
    });
    // said only for a gallery: a panel from before them knows none of the three
    if let Some(g) = &job.gallery {
        body["kind"] = "gallery".into();
        body["update"] = g.asked.update.into();
        body["a11y"] = g.asked.a11y.clone().into();
    }
    if program.is_some() {
        // where the app is stays on this machine: the panel is told of no address
        body["where"] = "here".into();
    } else {
        body["allow"] = job.allowed.list().into();
    }
    let panel = job.panel.clone();
    // not cut by an interrupt: a refresh token spent and its next one not kept would sign the person out
    let end = match aside(move || ask(&panel, &body)).await {
        Some(Ok(run)) => {
            job.keeps.begins(&job.root, &job.sent.flows.iter().map(|f| f.flow.as_str()).collect::<Vec<_>>());
            let end = match &program {
                Some(program) => here::walk(job, program, &run, &mut interrupts).await,
                None => follow(job, &run, &mut interrupts).await,
            };
            job.keeps.ends();
            print(&format!("{}\n", report::plain(&run.url)));
            end
        }
        Some(Err(why)) => End::Not(why),
        None => End::Not("the panel could not be asked".into()),
    };
    if let Some(mut app) = app {
        app.end().await;
    }
    end
}

/// `delurio replay`: the exit code. `config` is the project's file, when it has one, and `keeps` is told what is walked.
pub fn replay_main(args: &[String], config: Option<&Config>, keeps: &dyn Keeps) -> i32 {
    let mut gallery = None;
    let end = match prepare(args, config, keeps) {
        Err(why) => End::Not(why),
        Ok(mut job) => match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
            Err(e) => End::Not(e.to_string()),
            Ok(runtime) => {
                gallery = job.asked.gallery.clone();
                let end = runtime.block_on(replayed(&mut job));
                runtime.shutdown_background();
                end
            }
        },
    };
    match &end {
        End::Not(why) => eprintln!("delurio replay: {why}"),
        End::Interrupted => eprintln!("delurio replay: it was stopped"),
        End::Matched => print(match &gallery {
            None => "every step matched\n",
            Some(g) if g.update => "every state is captured\n",
            Some(_) => "every state is captured, and every capture is its baseline's\n",
        }),
        End::Mismatch => print(match &gallery {
            None => "the app does not match the graphs\n",
            Some(_) => "the gallery is not as it should be\n",
        }),
    }
    end.code()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn the_arguments_are_read_and_an_unknown_one_refused() {
        let a = asked(
            &words("shop.pay --project p1 --allow localhost:80 --ready localhost:80 --no-pictures --queue-timeout 5"),
            |_| None,
        )
        .unwrap();
        assert_eq!(
            (a.flows, a.project.as_str(), a.allow.len(), a.pictures, a.queue.as_secs()),
            (vec!["shop.pay".to_string()], "p1", 1, false, 5)
        );
        assert_eq!(asked(&[], |n| (n == "DELURIO_PROJECT").then(|| "p2".into())).unwrap().project, "p2");
        for (line, here, pictures) in [
            ("--project p", false, true),
            ("--project p --here", true, false),
            ("--project p --here --pictures", true, true),
            ("--project p --no-pictures --here", true, false),
        ] {
            let a = asked(&words(line), |_| None).unwrap();
            assert_eq!((a.here, a.pictures), (here, pictures), "{line}");
        }
        for bad in [
            "",
            "--project",
            "--project p --alow a:1",
            "--project p --allow http://a",
            "--project p --queue-timeout 0",
            "--project p --here --gallery",
        ] {
            assert!(asked(&words(bad), |_| None).is_err(), "{bad}");
        }
    }

    fn checkout_of(more: &[(&str, &str)]) -> Folder {
        let f = Folder::with(&[
            ("graphs/pay/flow.yaml", "kind: flow\nid: shop.pay\n"),
            ("graphs/pay/ui.yaml", "kind: ui\n"),
            ("graphs/pay/catalog/en.json", "{}"),
            ("graphs/pay/needs.yaml", "kind: needs\n"),
            ("graphs/pay/seed.json", "{\"secret\": 1}"),
            ("graphs/pay/binding.yaml", "kind: binding\nflow: shop.pay\napps: { web: http://localhost:5173 }\n"),
            ("graphs/read/flow.yaml", "kind: flow\nid: shop.read\n"),
            ("test/dev/base.binding.yaml", "kind: binding\nflow: none\napps: { api: http://localhost:81 }\n"),
            (
                "test/dev/read.binding.yaml",
                "kind: binding\nflow: shop.read\nextends: base.binding.yaml\ndata: { s: { dotenv: .env } }\n",
            ),
            ("test/dev/.env", "A=b"),
            ("test/dev/seed.sh", "echo"),
        ]);
        for (name, text) in more {
            f.write(name, text);
        }
        f
    }
    fn gathered(f: &Folder, bindings: &[&str], flows: &[&str]) -> Result<Sent, String> {
        let bindings: Vec<PathBuf> = bindings.iter().map(|b| f.path(b)).collect();
        gather(
            &f.path(""),
            &[f.path("graphs")],
            &bindings,
            &flows.iter().map(ToString::to_string).collect::<Vec<_>>(),
            false,
        )
    }

    #[test]
    fn only_graphs_and_bindings_are_sent() {
        let f = checkout_of(&[]);
        let sent = gathered(&f, &["test/dev"], &[]).unwrap();
        let names: Vec<&str> = sent.files.keys().map(String::as_str).collect();
        assert_eq!(
            names,
            [
                "graphs/pay/binding.yaml",
                "graphs/pay/catalog/en.json",
                "graphs/pay/flow.yaml",
                "graphs/pay/ui.yaml",
                "graphs/read/flow.yaml",
                "test/dev/base.binding.yaml",
                "test/dev/read.binding.yaml",
            ]
        );
        assert_eq!(sent.names["test/dev/read.binding.yaml"], "shop.read");
        assert_eq!(allowed(&sent, &[]).unwrap().list(), ["localhost:81", "localhost:5173"]);
        assert_eq!(gathered(&f, &[], &[]).unwrap().names.len(), 1);
    }

    #[test]
    fn a_binding_that_another_extends_is_sent_and_not_waited_for() {
        let f = checkout_of(&[
            ("graphs/pay/binding.slow.yaml", "kind: binding\nflow: shop.pay\nextends: binding.yaml\n"),
            ("graphs/read/binding.yaml", "kind: binding\nflow: shop.read\napps: { web: http://localhost:5173 }\n"),
        ]);
        let sent = gathered(&f, &[], &["shop.pay"]).unwrap();
        assert!(sent.files.contains_key("graphs/pay/binding.yaml"));
        assert_eq!(sent.names, BTreeMap::from([("graphs/pay/binding.slow.yaml".into(), "shop.pay".into())]));
        assert_eq!(sent.flows[0].bindings, ["graphs/pay/binding.slow.yaml"]);
        assert_eq!(sent.notes, [""; 0]);
        // a base of another flow's binding: its own flow is not walked, which is said, or refused where it was named
        f.write("graphs/pay/binding.slow.yaml", "kind: binding\nflow: shop.pay\nextends: ../read/binding.yaml\n");
        let sent = gathered(&f, &[], &[]).unwrap();
        assert_eq!(sent.flows.iter().map(|f| f.flow.as_str()).collect::<Vec<_>>(), ["shop.pay"]);
        assert!(sent.notes[0].starts_with("shop.read is not walked"), "{:?}", sent.notes);
        assert!(gathered(&f, &[], &["shop.pay", "shop.read"]).unwrap_err().contains("shop.read has no binding"));
        assert!(gathered(&f, &[], &["shop.read"]).is_ok());
    }

    struct KeepsNothing;
    impl Keeps for KeepsNothing {
        fn begins(&self, _: &Path, _: &[&str]) {}
        fn walked(&self, _: &str, _: &[crate::kept::Step]) {}
        fn ends(&self) {}
    }

    #[tokio::test]
    async fn a_tunnel_that_never_opened_says_why() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("ws://{}/", listener.local_addr().unwrap());
        // an answer of the edge's that is not dialled again: a 502 ends the same way, after 15 seconds of it
        tokio::spawn(async move {
            let (mut c, _) = listener.accept().await.unwrap();
            let _ = c.read(&mut [0; 2048]).await;
            c.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n").await.unwrap();
        });
        let f = checkout_of(&[]);
        let sent = gathered(&f, &[], &[]).unwrap();
        let mut job = Job {
            keeps: &KeepsNothing,
            asked: asked(&words("--project p"), |_| None).unwrap(),
            panel: Panel::at("http://127.0.0.1:1").unwrap(),
            root: f.path(""),
            commit: String::new(),
            allowed: allowed(&sent, &[]).unwrap(),
            sent,
            out: f.path("out"),
            gallery: None,
        };
        let tunnel = Some(Tunnel { address, ticket: "t1".into() });
        let run = Run { id: "r".into(), url: String::new(), tunnel, report: None };
        let (_tx, rx) = mpsc::channel(1);
        let end = follow(&mut job, &run, &mut Interrupts(rx)).await;
        assert_eq!(end, End::Not("delurio's edge answered 403".into()));
    }

    #[test]
    fn a_refusal_at_the_limit_names_the_hour_alone() {
        let answer = Answer { status: 429, body: serde_json::json!({ "error": "LIMIT_REACHED" }) };
        let said = refusal(&answer, false);
        assert!(said.contains("this hour") && !said.contains("at work"), "{said}");
    }

    #[test]
    fn a_flow_that_cannot_be_replayed_is_said() {
        let f = checkout_of(&[]);
        assert!(gathered(&f, &[], &["shop.read"]).unwrap_err().contains("shop.read has no binding"));
        assert!(gathered(&f, &[], &["shop.gone"]).unwrap_err().contains("no flow shop.gone"));
        let bad = checkout_of(&[(
            "graphs/pay/binding.yaml",
            "kind: binding\nflow: shop.pay\napps: { web: 'http://169.254.169.254' }\n",
        )]);
        assert!(allowed(&gathered(&bad, &[], &[]).unwrap(), &[]).unwrap_err().contains("metadata"));
    }

    #[test]
    fn a_binding_outside_the_checkout_is_not_sent() {
        let other = Folder::with(&[("base.yaml", "kind: binding\napps: { web: http://localhost:1 }\nflow: x\n")]);
        let extends = format!("kind: binding\nflow: shop.pay\nextends: {}\n", other.path("base.yaml").display());
        let f = checkout_of(&[("graphs/pay/binding.yaml", &extends)]);
        assert!(gathered(&f, &[], &[]).unwrap_err().contains("outside this checkout"));
    }

    #[test]
    fn it_matched_only_when_every_binding_did() {
        let names = BTreeMap::from([("a".to_string(), "A".to_string()), ("b".to_string(), "B".to_string())]);
        let of = |list: &[(&str, Outcome)]| list.iter().map(|(k, o)| (k.to_string(), *o)).collect::<BTreeMap<_, _>>();
        let (yes, no, not) = (Outcome::Matched, Outcome::Mismatch, Outcome::CouldNotRun);
        assert_eq!(verdict(&names, &of(&[("a", yes), ("b", yes)]), None), End::Matched);
        assert_eq!(verdict(&names, &of(&[("a", yes), ("b", no)]), Some("APP_UNREACHABLE")), End::Mismatch);
        for (results, failed) in [
            (of(&[("a", yes)]), None),
            (of(&[]), None),
            (of(&[("a", yes), ("b", not)]), None),
            (of(&[("a", yes), ("b", yes)]), Some("TUNNEL_LOST")),
        ] {
            assert_eq!(verdict(&names, &results, failed).code(), 2);
        }
    }

    #[test]
    fn the_edge_is_met_over_tls_alone() {
        assert!(edge("wss://tunnel.delur.io").is_ok());
        assert!(edge("ws://127.0.0.1:9").is_ok());
        for bad in ["ws://tunnel.delur.io", "https://tunnel.delur.io", "tunnel.delur.io"] {
            assert!(edge(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_report_s_folder_stays_in_its_place() {
        assert_eq!(report::folder_name("shop.pay (pay.slow)"), "shop.pay__pay.slow");
        assert_eq!(report::folder_name("../../etc"), "etc");
        assert_eq!(report::folder_name(".."), "flow");
    }

    #[test]
    fn a_gallery_s_flags_need_the_gallery() {
        let of = |line: &str| asked(&words(line), |_| None);
        assert_eq!(of("--project p").unwrap().gallery, None);
        let g = |update, a11y: &str| Some(AskedGallery { update, a11y: a11y.into() });
        assert_eq!(of("--project p --gallery").unwrap().gallery, g(false, "report"));
        assert_eq!(of("--project p --update-baselines --a11y fail --gallery").unwrap().gallery, g(true, "fail"));
        for bad in ["--update-baselines", "--a11y off", "--gallery --a11y", "--gallery --a11y loud"] {
            assert!(of(&format!("--project p {bad}")).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_gallery_takes_the_flows_with_a_screen_through_one_binding() {
        let f = checkout_of(&[
            ("graphs/pay/binding.slow.yaml", "kind: binding\nflow: shop.pay\napps: { web: http://localhost:5174 }\n"),
            ("graphs/pay/base.binding.yaml", "kind: binding\nflow: shop.pay\n"),
            ("graphs/pay/z.binding.yaml", "kind: binding\nflow: shop.pay\nextends: base.binding.yaml\n"),
        ]);
        let of = |flows: &[&str]| {
            let flows: Vec<String> = flows.iter().map(ToString::to_string).collect();
            gather(&f.path(""), &[f.path("graphs")], &[f.path("test/dev")], &flows, true)
        };
        let sent = of(&[]).unwrap();
        assert_eq!(sent.bindings.keys().collect::<Vec<_>>(), ["graphs/pay/binding.slow.yaml"]);
        assert_eq!(sent.names["graphs/pay/binding.slow.yaml"], "shop.pay");
        assert!(!sent.files.contains_key("graphs/pay/binding.yaml"));
        assert_eq!(
            sent.notes,
            [
                "shop.pay has 3 bindings: it is captured through graphs/pay/binding.slow.yaml",
                "shop.read has no screen, and is not captured"
            ]
        );
        assert!(of(&["shop.read"]).unwrap_err().contains("a screen"));
    }

    #[test]
    fn a_gallery_that_did_not_come_whole_could_not_run() {
        let names = BTreeMap::from([("a".to_string(), "A".to_string()), ("b".to_string(), "B".to_string())]);
        let one: Gallery = serde_json::from_value(serde_json::json!({
            "matrix": { "themes": [{ "name": "light" }], "widths": [1] }, "states": []
        }))
        .unwrap();
        let of = |a: Outcome, b: Outcome, came: &[&str], failed: Option<&str>| {
            let results = BTreeMap::from([("a".to_string(), a), ("b".to_string(), b)]);
            let galleries = came.iter().map(|n| (n.to_string(), one.clone())).collect();
            gallery_verdict(&names, &results, &galleries, failed)
        };
        let (yes, no, not) = (Outcome::Matched, Outcome::Mismatch, Outcome::CouldNotRun);
        assert_eq!(of(yes, yes, &["a", "b"], None), End::Matched);
        assert_eq!(of(yes, no, &["a", "b"], None), End::Mismatch);
        assert_eq!(of(no, yes, &["a", "b"], Some("TUNNEL_LOST")).code(), 2);
        assert_eq!(of(no, yes, &["a"], None), End::Not("the run ended with no gallery of B".into()));
        assert_eq!(of(no, not, &["a"], Some("BINDING_INVALID")), End::Not("B could not be captured".into()));
    }
}
