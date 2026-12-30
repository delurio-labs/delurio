//! `delurio replay --here` as a CI job runs it: the built binary, a checkout, a panel that answers as delurio's does, and
//! an engine's program that says what it is told to.
#![cfg(unix)]

use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

/// a request the panel had: `PUT /cli/…`, its bearer and its body
type Asked = Arc<Mutex<Vec<(String, String, Value)>>>;

/// A panel on this machine. It gives every run the id r1, and takes what is sent of it.
fn panel(refuses: Option<(u16, &'static str)>) -> (String, Asked) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let asked = Asked::default();
    let (kept, at) = (asked.clone(), origin.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let (mut head, mut byte) = (Vec::new(), [0]);
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                head.push(byte[0]);
            }
            let head = String::from_utf8(head).unwrap();
            let header = |name: &str| {
                let of =
                    |l: &str| l.split_once(": ").filter(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.into());
                head.lines().find_map(of).unwrap_or_else(String::new)
            };
            let mut body = vec![0; header("content-length").parse().unwrap_or(0)];
            stream.read_exact(&mut body).unwrap();
            let line = head.lines().next().unwrap_or_default().replace(" HTTP/1.1", "");
            let (status, answer) = match (line.as_str(), refuses) {
                ("POST /cli/replays", Some((status, code))) => (status, json!({ "error": code })),
                ("POST /cli/replays", None) => {
                    (201, json!({ "id": "r1", "url": format!("{at}/runs/r1"), "report": { "token": "of-r1" } }))
                }
                _ => (200, json!({})),
            };
            kept.lock().unwrap().push((
                line,
                header("authorization"),
                serde_json::from_slice(&body).unwrap_or_default(),
            ));
            let answer = answer.to_string();
            let length = answer.len();
            let _ =
                write!(stream, "HTTP/1.1 {status} X\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{answer}");
        }
    });
    (origin, asked)
}

/// a checkout of one flow and its binding, and beside it an engine that keeps its work and then runs `says`
fn checkout(name: &str, says: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("replay-here").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    let write = |name: &str, text: &str| {
        let at = dir.join(name);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    };
    write("app/graphs/pay/flow.yaml", "kind: flow\nid: shop.pay\n");
    write("app/graphs/pay/binding.yaml", "kind: binding\nflow: shop.pay\napps: { web: http://localhost:5173 }\n");
    write("engine", &format!("#!/bin/sh\n[ \"$1\" = here ] || exit 9\ncat > \"$0.work\"\necho walking >&2\n{says}\n"));
    std::fs::set_permissions(dir.join("engine"), std::fs::Permissions::from_mode(0o755)).unwrap();
    let app = dir.join("app");
    for args in [vec!["init", "-q"], vec!["add", "."], vec!["commit", "-q", "-m", "x"]] {
        let mut git = Command::new("git");
        git.args(["-c", "user.name=a", "-c", "user.email=a@b.test"]).args(args).current_dir(&app);
        assert!(git.status().unwrap().success());
    }
    dir
}

fn replay(dir: &Path, origin: &str, more: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_delurio"));
    command.args(["replay", "--project", "p1", "--here"]).args(more).current_dir(dir.join("app")).env_clear();
    command.env("PATH", std::env::var_os("PATH").unwrap()).env("HOME", dir);
    command.env("DELURIO_PANEL", origin).env("DELURIO_ENGINE", dir.join("engine"));
    // a CI job that was handed its token
    command.env("GITLAB_CI", "true").env("DELURIO_ID_TOKEN", "of-the-job");
    command
}

fn text(output: &Output) -> (String, String) {
    (String::from_utf8_lossy(&output.stdout).into(), String::from_utf8_lossy(&output.stderr).into())
}

/// the engine's words for one flow walked: `outcome`, and what the panel is told of it
fn walked(outcome: &str) -> String {
    let result = json!({ "result": {
        "binding": "graphs/pay/binding.yaml", "outcome": outcome, "walks": 1, "steps": 2,
        "problems": if outcome == "matched" { json!([]) } else {
            json!([{ "walk": "Pay", "step": "Press pay", "expected": "the receipt", "showed": "http://localhost:5173/error" }])
        },
        "notWalked": [], "reports": { "replay.md": "# replay\n" }, "pictures": [],
    } });
    let report = json!({ "report": {
        "flow": "shop.pay", "entries": [{ "flow": "shop.pay", "walks": [{ "id": "main" }] }],
        "pictures": [{ "state": "paying", "type": "image/png", "sha256": "ab", "data": "AA==" }],
    } });
    format!("cat <<'LINES'\n{result}\n{report}\n{}\nLINES", json!({ "end": {} }))
}

#[test]
fn a_replay_walked_here_is_said_here_and_reported_to_the_panel() {
    let (origin, asked) = panel(None);
    let dir = checkout("matched", &walked("matched"));
    let output = replay(&dir, &origin, &[]).output().unwrap();
    let (out, err) = text(&output);
    assert_eq!(output.status.code(), Some(0), "{out}\n{err}");
    assert!(out.contains("localhost:5173") && out.contains("shop.pay") && out.contains("/runs/r1"), "{out}");
    assert!(out.ends_with("every step matched\n") && err.contains("walking"), "{out}\n{err}");
    assert!(dir.join("app/.delurio/replay/shop.pay/replay.md").is_file());

    // the engine is told what to walk, and where it may go
    let work: Value = serde_json::from_slice(&std::fs::read(dir.join("engine.work")).unwrap()).unwrap();
    assert_eq!(work["root"], json!(dir.join("app").canonicalize().unwrap()));
    assert_eq!(work["allow"], json!(["localhost:5173"]));
    assert_eq!(work["pictures"], json!(false));
    let flow = json!({ "flow": "shop.pay", "dir": "graphs/pay", "bindings": ["graphs/pay/binding.yaml"] });
    assert_eq!(work["flows"], json!([flow]));
    assert!(!PathBuf::from(work["out"].as_str().unwrap()).exists(), "the engine's folder is left behind");

    // the run is asked for with the job's token, and reported with the run's own
    let asked = asked.lock().unwrap();
    let lines: Vec<_> = asked.iter().map(|(line, bearer, _)| (line.as_str(), bearer.as_str())).collect();
    assert_eq!(
        lines,
        [
            ("POST /cli/replays", "Bearer of-the-job"),
            ("PUT /cli/replays/r1/flows/shop.pay/pictures/ab", "Bearer of-r1"),
            ("PUT /cli/replays/r1/flows/shop.pay", "Bearer of-r1"),
            ("POST /cli/replays/r1/finish", "Bearer of-r1"),
        ]
    );
    assert_eq!((&asked[0].2["where"], &asked[0].2["pictures"]), (&json!("here"), &json!(false)));
    assert_eq!(asked[0].2.get("allow"), None, "the panel is told where the app is");
    assert_eq!(asked[2].2, json!({ "entries": [{ "flow": "shop.pay", "walks": [{ "id": "main" }] }] }));
    assert_eq!(asked[3].2, json!({}));
}

#[test]
fn a_step_that_does_not_match_ends_with_1() {
    let (origin, _) = panel(None);
    let output = replay(&checkout("mismatch", &walked("mismatch")), &origin, &[]).output().unwrap();
    let (out, err) = text(&output);
    assert_eq!(output.status.code(), Some(1), "{out}\n{err}");
    assert!(out.contains("the receipt") && out.contains("http://localhost:5173/error"), "{out}");
}

#[test]
fn what_could_not_be_walked_ends_with_2_and_is_said() {
    let end = |failure: &str| format!("echo '{}'", json!({ "end": { "failure": failure } }));
    for (name, says, why, reported) in [
        ("a binding that does not hold", end("BINDING_INVALID"), "binding", Some("BINDING_INVALID")),
        ("an engine that ends early", "exit 2".to_string(), "ended before it was done", None),
        ("an engine of another version", "echo '{\"new\":1}'".to_string(), "does not read", None),
    ] {
        let (origin, asked) = panel(None);
        let output = replay(&checkout(&name.replace(' ', "-"), &says), &origin, &[]).output().unwrap();
        let (_, err) = text(&output);
        assert_eq!(output.status.code(), Some(2), "{name}: {err}");
        assert!(err.contains(why), "{name}: {err}");
        let asked = asked.lock().unwrap();
        let finished = asked.iter().find(|(line, _, _)| line.ends_with("/finish"));
        assert_eq!(finished.map(|(_, _, body)| body["failure"].as_str().unwrap()), reported, "{name}");
    }
}

#[test]
fn a_workspace_with_no_engine_is_told_so_and_nothing_is_walked() {
    let (origin, _) = panel(Some((403, "ENGINE_NOT_GIVEN")));
    let dir = checkout("not-given", &walked("matched"));
    let output = replay(&dir, &origin, &[]).output().unwrap();
    let (_, err) = text(&output);
    assert_eq!(output.status.code(), Some(2), "{err}");
    assert!(err.contains("leave out --here"), "{err}");
    assert!(!dir.join("engine.work").exists());
}

#[test]
fn an_interrupted_replay_ends_its_engine_and_its_run() {
    let (origin, asked) = panel(None);
    let dir = checkout("interrupted", "sleep 300 & echo $! > \"$0.child\"\nwait");
    let mut child = replay(&dir, &origin, &[]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
    let until = Instant::now() + Duration::from_secs(30);
    let started = dir.join("engine.child");
    while std::fs::read_to_string(&started).unwrap_or_default().trim().is_empty() {
        assert!(Instant::now() < until, "the engine did not start");
        std::thread::sleep(Duration::from_millis(20));
    }
    let id = child.id().to_string();
    assert!(Command::new("kill").args(["-TERM", &id]).status().unwrap().success());
    assert_eq!(child.wait().unwrap().code(), Some(130));
    let engines = std::fs::read_to_string(started).unwrap();
    let alive = Command::new("kill").args(["-0", engines.trim()]).stderr(Stdio::null()).status().unwrap();
    assert!(!alive.success(), "what the engine started is still there");
    let asked = asked.lock().unwrap();
    let (line, _, body) = asked.last().unwrap();
    assert_eq!((line.as_str(), &body["failure"]), ("POST /cli/replays/r1/finish", &json!("APP_UNREACHABLE")));
}

#[test]
fn a_replay_that_an_agent_runs_is_its_act() {
    let (origin, _) = panel(None);
    let step = |state: &str, status: &str| json!({ "state": state, "status": status });
    let report = json!({ "walks": [{ "steps": [step("cart", "pass"), step("paying", "mismatch"), step("done", "not reached")] }] });
    let result = json!({ "result": {
        "binding": "graphs/pay/binding.yaml", "outcome": "mismatch", "walks": 1, "steps": 2, "problems": [],
        "reports": { "replay.json": report.to_string() }, "pictures": [],
    } });
    let dir = checkout("act", &format!("cat <<'LINES'\n{result}\n{}\nLINES", json!({ "end": {} })));
    let flow = "schema: delurio-graph/0\nkind: flow\nid: shop.pay\ntitle: Pay\ninitial: cart\nstates:\n  \
                cart: { title: Cart, on: { PAY: paying } }\n  paying: { title: Paying, on: { OK: done } }\n  \
                done: { type: final, title: Paid }\n";
    std::fs::write(dir.join("app/graphs/pay/flow.yaml"), flow).unwrap();
    let acts = || {
        let mut command = Command::new(env!("CARGO_BIN_EXE_delurio"));
        command.args(["acts", "--json"]).current_dir(dir.join("app")).env_clear().env("HOME", &dir);
        let out = command.env("PATH", std::env::var_os("PATH").unwrap()).output().unwrap();
        serde_json::from_slice::<Value>(&out.stdout).unwrap()["acts"].as_array().unwrap().clone()
    };
    // a person's, or a CI's, is no agent's
    assert_eq!(replay(&dir, &origin, &[]).output().unwrap().status.code(), Some(1));
    assert_eq!(acts(), Vec::<Value>::new());

    let mut command = replay(&dir, &origin, &[]);
    let output = command.env("DELURIO_SESSION", "s1").env("DELURIO_AGENT", "Robot").output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{}", text(&output).1);
    let acts = acts();
    let act = &acts[0];
    assert_eq!((acts.len(), &act["kind"], &act["status"]), (1, &json!("tests"), &json!("ended")));
    let touch = |step: &str| json!({ "flow": "shop.pay", "step": step, "how": "scenario" });
    assert_eq!(act["touches"], json!([touch("cart"), touch("paying")]));
    let found: Vec<(&Value, &Value, &Value)> = act["evidence"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (&e["clause"]["name"], &e["result"], &e["judgedBy"]))
        .collect();
    let (replay, agrees, differs) = (json!("replay"), json!("agrees"), json!("differs"));
    assert_eq!(found, [(&json!("cart"), &agrees, &replay), (&json!("paying"), &differs, &replay)]);
}
