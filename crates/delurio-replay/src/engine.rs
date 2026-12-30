//! delurio's engine on this machine (F(cli.replay) `walkingHere`, `hasEngine`): its program, which this release names,
//! fetched once from the panel into the user's cache, and run only when its signature is delurio's.
//!
//! The program is closed, and so not a part of this command line. It is told what to walk on its standard input and says
//! what it found on its standard output, a JSON line each ([`Said`]); its own words go to the error output.

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use delurio_core::release::cache_root;
use serde::{Deserialize, Serialize};
use tokio::process::Command;

use crate::command::Group;
use crate::gallery::sha256;
use crate::home::{FlowResult, Picture};
use crate::panel::{Answer, Panel};
use crate::report::plain;

/// the engine this release walks with
pub const VERSION: &str = "0.1.1";
/// what delurio signs its programs with: an Ed25519 public key
const KEY: [u8; 32] = [
    0x58, 0x23, 0xc7, 0x21, 0x7d, 0xf3, 0xc9, 0xfb, 0x57, 0x21, 0xee, 0xf8, 0x3c, 0xbc, 0xc1, 0x36, 0xc5, 0xab, 0x8c,
    0x5f, 0x8b, 0xde, 0x14, 0x19, 0x54, 0x79, 0x4a, 0x0d, 0xdd, 0xc9, 0x87, 0x17,
];
/// names a program that is on this machine already: it is run as it is
const GIVEN: &str = "DELURIO_ENGINE";
/// the most a program weighs
const MAX_PROGRAM: u64 = 512 * 1024 * 1024;

/// This machine as the engine's programs name it, or None where there is none for it.
fn target() -> Option<&'static str> {
    cfg!(all(target_os = "linux", target_arch = "x86_64")).then_some("x86_64-linux")
}

/// What the panel says of a program (`GET /cli/engine`).
#[derive(Debug, Deserialize)]
struct Program {
    sha256: String,
    /// over the program's bytes, base64
    signature: String,
}

/// Whether `bytes` are signed with `key`.
fn is_signed(key: &[u8], bytes: &[u8], signature: &str) -> bool {
    let Ok(signature) = BASE64.decode(signature.trim()) else { return false };
    UnparsedPublicKey::new(&ED25519, key).verify(bytes, &signature).is_ok()
}

/// where a version's program is kept, its signature beside it
fn kept_at(cache: &Path, target: &str) -> PathBuf {
    cache.join("engine").join(VERSION).join(target).join("delurio-engine")
}

/// The program kept, when it still is what delurio signed: the cache is only a folder.
fn kept(at: &Path, key: &[u8]) -> bool {
    let signature = std::fs::read_to_string(at.with_extension("sig"));
    let bytes = std::fs::read(at);
    matches!((signature, bytes), (Ok(s), Ok(b)) if is_signed(key, &b, &s))
}

/// Writes a program where it is kept: whole or not at all, whoever else fetches it at the same time.
fn keep(at: &Path, bytes: &[u8], signature: &str) -> std::io::Result<()> {
    let folder = at.parent().unwrap_or(at);
    std::fs::create_dir_all(folder)?;
    let mut id = [0; 8];
    getrandom::fill(&mut id).map_err(std::io::Error::other)?;
    let new = folder.join(format!(".new-{:x}", u64::from_ne_bytes(id)));
    let written = (|| {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o755);
        let mut file = options.open(&new)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        std::fs::write(at.with_extension("sig"), signature)?;
        std::fs::rename(&new, at)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    written
}

fn refusal(answer: &Answer) -> String {
    match answer.text("error").or_else(|| answer.text("code")).unwrap_or_default() {
        "ENGINE_NOT_GIVEN" => "delurio does not give its engine to this project's workspace yet".into(),
        "ENGINE_NONE" => format!("delurio has no engine {VERSION} for this machine"),
        "NOT_ALLOWED" => "you may not replay in this project: ask an owner or an admin of its workspace".into(),
        "" => format!("the panel answered {}", answer.status),
        code => format!("the panel answered {} ({})", answer.status, plain(code)),
    }
}

/// The engine's program on this machine: the one [`GIVEN`] names, the one kept, or the panel's, fetched now with
/// `token` and kept once its signature holds.
///
/// # Errors
/// When there is none for this machine, it cannot be fetched, or its signature does not hold.
pub fn program(
    panel: &Panel,
    project: &str,
    given: Option<String>,
    token: impl FnOnce() -> Result<String, String>,
) -> Result<PathBuf, String> {
    if let Some(given) = given.filter(|g| !g.is_empty()) {
        let path = PathBuf::from(&given);
        return if path.is_file() { Ok(path) } else { Err(format!("{GIVEN} names {given}, which is no file")) };
    }
    let target = target().ok_or("there is no engine for this machine yet: it runs on Linux, x86-64")?;
    let cache = cache_root().ok_or("there is no folder to keep the engine in: set DELURIO_CACHE")?;
    let at = kept_at(Path::new(&cache), target);
    if !kept(&at, &KEY) {
        fetch(panel, project, target, &at, &KEY, &token()?)?;
    }
    Ok(at)
}

/// Fetches this release's program and keeps it at `at`, once it came whole and `key`'s signature of it holds.
fn fetch(panel: &Panel, project: &str, target: &str, at: &Path, key: &[u8], token: &str) -> Result<(), String> {
    let query = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([("project", project), ("version", VERSION), ("target", target)])
        .finish();
    let answer = panel.get(&format!("{}/cli/engine?{query}", panel.origin), Some(token)).map_err(|e| e.to_string())?;
    if !answer.is_ok() {
        return Err(refusal(&answer));
    }
    let said: Program = answer.read().ok_or("the panel's answer about the engine cannot be read")?;
    eprintln!("fetching delurio's engine {VERSION}");
    let bytes = panel
        .download(&format!("{}/cli/engine/program?{query}", panel.origin), token, MAX_PROGRAM)
        .map_err(|e| format!("the engine could not be fetched: {e}"))?;
    if sha256(&bytes) != said.sha256 {
        return Err("the engine did not come whole: run the replay again".into());
    }
    if !is_signed(key, &bytes, &said.signature) {
        return Err("the engine that came is not signed by delurio, and is not run".into());
    }
    keep(at, &bytes, &said.signature).map_err(|e| format!("the engine could not be kept at {}: {e}", at.display()))
}

/// A flow to walk, its paths from the checkout's root.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Flow {
    /// its id
    pub flow: String,
    /// its folder
    pub dir: String,
    /// the bindings it is replayed by
    pub bindings: Vec<String>,
}

/// What the program is told to do.
#[derive(Debug, Serialize)]
pub struct Work {
    /// the checkout
    pub root: PathBuf,
    /// a folder of its own, for what it writes on the way
    pub out: PathBuf,
    /// the browser, when it is not to be looked for
    pub chrome: Option<String>,
    /// how many walks at once, at most
    pub parallel: usize,
    /// the addresses the walks may reach
    pub allow: Vec<String>,
    /// whether the panel is given pictures of the steps that did not pass
    pub pictures: bool,
    /// the flows
    pub flows: Vec<Flow>,
}

/// One flow as the panel keeps it (D:reportReplayFlow), passed on as it came.
#[derive(Debug, Clone, Deserialize)]
pub struct Report {
    /// its flow
    pub flow: String,
    /// its replays, one a binding
    pub entries: serde_json::Value,
    /// the pictures its steps name
    #[serde(default)]
    pub pictures: Vec<Picture>,
}

/// How the program ended its work.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Ended {
    /// why nothing could be walked, when nothing could (D:ReplayRun.failure)
    #[serde(default)]
    pub failure: Option<String>,
}

/// A line of the program's.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Said {
    /// a binding's result, for this machine
    Result(Box<FlowResult>),
    /// a flow's result, for the panel
    Report(Box<Report>),
    /// its last line
    End(Ended),
}

/// Starts the program and hands it its work.
///
/// # Errors
/// When it cannot be started.
pub fn start(program: &Path, work: &Work) -> Result<(Group, tokio::process::ChildStdout), String> {
    let of = |e: std::io::Error| format!("the engine could not be started: {e}");
    let told = serde_json::to_vec(work).map_err(|e| e.to_string())?;
    // from a file with no name, and not through a pipe: it is read whenever the program comes to it
    let mut input = tempfile(&work.out).map_err(of)?;
    input.write_all(&told).map_err(of)?;
    std::io::Seek::rewind(&mut input).map_err(of)?;
    let mut command = Command::new(program);
    command.arg("here").current_dir(&work.root).stdin(input).stdout(Stdio::piped()).stderr(Stdio::inherit());
    let mut group = Group::start(command).map_err(of)?;
    let out = group.output().ok_or("the engine's output cannot be read")?;
    Ok((group, out))
}

/// a file in `folder` that is gone from it once it is open
fn tempfile(folder: &Path) -> std::io::Result<std::fs::File> {
    let at = folder.join("work.json");
    let file = std::fs::OpenOptions::new().read(true).write(true).create_new(true).open(&at)?;
    // Windows keeps an open file: the folder goes with the replay
    let _ = std::fs::remove_file(&at);
    Ok(file)
}

/// The most of one body read, for [`Panel::download`].
pub(crate) fn read_whole(from: impl std::io::Read, most: u64) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    from.take(most + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > most {
        return Err(std::io::Error::other("it is larger than an engine is"));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _};

    use super::*;
    use crate::testing::Folder;

    fn pair() -> Ed25519KeyPair {
        Ed25519KeyPair::generate().unwrap()
    }

    #[test]
    fn delurios_key_is_in_this_release() {
        assert_ne!(KEY, [0; 32], "the engine's public key is not set: no program would be run");
    }

    #[test]
    fn a_program_is_run_only_with_delurios_signature() {
        let (ours, other) = (pair(), pair());
        let signed = |by: &Ed25519KeyPair, bytes: &[u8]| BASE64.encode(by.sign(bytes));
        let key = ours.public_key().as_ref();
        assert!(is_signed(key, b"the engine", &signed(&ours, b"the engine")));
        assert!(!is_signed(key, b"another", &signed(&ours, b"the engine")));
        assert!(!is_signed(key, b"the engine", &signed(&other, b"the engine")));
        assert!(!is_signed(key, b"the engine", "") && !is_signed(key, b"the engine", "no base64!"));
    }

    #[test]
    fn a_program_kept_and_changed_since_is_fetched_again() {
        let (f, ours) = (Folder::with(&[]), pair());
        let key = ours.public_key().as_ref();
        let at = kept_at(&f.path(""), "x86_64-linux");
        assert!(!kept(&at, key));
        keep(&at, b"the engine", &BASE64.encode(ours.sign(b"the engine"))).unwrap();
        assert!(kept(&at, key));
        assert_eq!(std::fs::read_dir(at.parent().unwrap()).unwrap().count(), 2);
        std::fs::write(&at, b"the engine, changed").unwrap();
        assert!(!kept(&at, key));
        // and is written over
        keep(&at, b"the engine", &BASE64.encode(ours.sign(b"the engine"))).unwrap();
        assert!(kept(&at, key));
    }

    /// a panel that says `said` of its one program and gives `bytes` for it, to the bearer `t` alone
    fn giving(said: serde_json::Value, bytes: &'static [u8]) -> Panel {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let panel = Panel::at(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let (mut head, mut byte) = (Vec::new(), [0]);
                while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                    head.push(byte[0]);
                }
                let head = String::from_utf8(head).unwrap().to_lowercase();
                let asked = format!("?project=p&version={VERSION}&target=x86_64-linux http/1.1");
                let (status, body) = match head.lines().next().unwrap() {
                    _ if !head.contains("authorization: bearer t\r\n") => (401, b"{}".to_vec()),
                    line if line == format!("get /cli/engine{asked}") => (200, said.to_string().into_bytes()),
                    line if line == format!("get /cli/engine/program{asked}") => (200, bytes.to_vec()),
                    line => panic!("{line}"),
                };
                write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len())
                    .unwrap();
                stream.write_all(&body).unwrap();
            }
        });
        panel
    }

    #[test]
    fn a_program_is_kept_once_it_came_whole_and_signed() {
        let (f, ours, other) = (Folder::with(&[]), pair(), pair());
        let key = ours.public_key().as_ref();
        let at = kept_at(&f.path(""), "x86_64-linux");
        let said = |by: &Ed25519KeyPair, of: &[u8]| serde_json::json!({ "sha256": sha256(of), "size": of.len(), "signature": BASE64.encode(by.sign(of)) });
        let fetched = |panel: &Panel, token: &str| fetch(panel, "p", "x86_64-linux", &at, key, token);
        for (name, panel, token, why) in [
            ("another key's", giving(said(&other, b"the engine"), b"the engine"), "t", "not signed by delurio"),
            ("a part of it", giving(said(&ours, b"the engine"), b"the eng"), "t", "did not come whole"),
            ("another token", giving(said(&ours, b"the engine"), b"the engine"), "u", "401"),
        ] {
            let said = fetched(&panel, token).unwrap_err();
            assert!(said.contains(why), "{name}: {said}");
            assert!(!at.exists(), "{name} was kept");
        }
        fetched(&giving(said(&ours, b"the engine"), b"the engine"), "t").unwrap();
        assert!(kept(&at, key));
        #[cfg(unix)]
        assert_eq!(std::os::unix::fs::PermissionsExt::mode(&at.metadata().unwrap().permissions()) & 0o777, 0o755);
    }

    #[test]
    fn a_program_named_by_the_environment_is_run_as_it_is() {
        let f = Folder::with(&[("engine", "#!/bin/sh\n")]);
        let panel = Panel::at("http://127.0.0.1:1").unwrap();
        let no_token = || -> Result<String, String> { panic!("no token is asked for") };
        let given = f.path("engine").to_string_lossy().into_owned();
        assert_eq!(program(&panel, "p", Some(given), no_token), Ok(f.path("engine")));
        assert!(program(&panel, "p", Some("/nowhere/engine".into()), no_token).unwrap_err().contains("no file"));
    }

    #[test]
    fn a_line_of_the_program_is_read() {
        let of = |line: &str| serde_json::from_str::<Said>(line).unwrap();
        let line = r#"{"result":{"binding":"b","outcome":"matched","walks":2,"steps":5,"notWalked":[]}}"#;
        assert!(matches!(of(line), Said::Result(r) if r.binding == "b" && r.walks == 2));
        let line = r#"{"report":{"flow":"a","entries":[{"flow":"a","walks":[]}],"pictures":[{"state":"s","type":"image/png","sha256":"00","data":""}]}}"#;
        assert!(matches!(of(line), Said::Report(r) if r.flow == "a" && r.pictures.len() == 1));
        assert!(matches!(of(r#"{"end":{}}"#), Said::End(e) if e.failure.is_none()));
        assert!(matches!(of(r#"{"end":{"failure":"BINDING_INVALID"}}"#), Said::End(e) if e.failure.is_some()));
    }
}
