//! `delurio cite` (SPEC.md §16) on the built binary: what it prints of the notes example in a git repository, its JSON,
//! its exit codes, and the readings it keeps for a session in the person's state folder.
#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

const BIN: &str = env!("CARGO_BIN_EXE_delurio");

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

struct Repo {
    dir: PathBuf,
}

impl Repo {
    /// the notes example committed in a repository of its own
    fn new(name: &str) -> Repo {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("cite-command").join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("repo")).unwrap();
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/notes");
        let copied = Command::new("cp").arg("-r").arg(example).arg(dir.join("repo/graphs")).status().unwrap();
        assert!(copied.success());
        let repo = Repo { dir };
        repo.git(&["init", "--quiet"]);
        repo.commit();
        repo
    }

    fn git(&self, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
            .args(["-c", "core.hooksPath=/dev/null"])
            .args(args)
            .current_dir(self.dir.join("repo"))
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", text(&out.stderr));
        text(&out.stdout).trim().to_string()
    }

    fn commit(&self) {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--message", "x"]);
    }

    fn cite(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        let mut command = Command::new(BIN);
        command.arg("cite").args(args).current_dir(self.dir.join("repo"));
        for name in ["DELURIO_SESSION", "CLAUDE_CODE_SESSION_ID", "CODEX_THREAD_ID"] {
            command.env_remove(name);
        }
        command.env("XDG_STATE_HOME", self.dir.join("state")).envs(env.iter().copied()).output().unwrap()
    }

    fn readings(&self) -> Vec<Value> {
        let file = self.dir.join("state/delurio/readings.jsonl");
        let lines = std::fs::read_to_string(file).unwrap_or_default();
        lines.lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }
}

const REFUSAL: &str = "D:archiveNote.NOT_FOUND";

#[test]
fn a_clause_is_given_as_the_graph_has_it() {
    let repo = Repo::new("text");
    let head = repo.git(&["rev-parse", "HEAD"]);
    let out =
        repo.cite(&["F(archiveNote) archiving/FAIL.gone", "--graphs", "graphs", "--session", "3d718ec2-aaaa"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let said = text(&out.stdout);
    let lines: Vec<&str> = said.lines().collect();
    assert_eq!(lines[0], "F(archiveNote) archiving/FAIL.gone: an event of example.archiveNote");
    assert_eq!(lines[1], "graphs/archive/flow.yaml:23");
    assert!(lines[2].starts_with("text sha256:") && lines[2].ends_with(&format!(", as committed in {}", &head[..8])));
    assert_eq!(lines[3], "steps: archiving");
    assert_eq!(
        lines[4..],
        [
            "",
            "  FAIL.gone: { target: not_found, say: \"the note does not exist, or is not the user's\" }",
            "",
            "reading kept for session 3d718ec2"
        ]
    );
    // another part of the file changes: this clause is still the commit's
    let file = repo.dir.join("repo/graphs/archive/flow.yaml");
    let flow = std::fs::read_to_string(&file).unwrap();
    std::fs::write(&file, flow.replace("title: Archived,", "title: Put away,")).unwrap();
    let of = |citation: &str| text(&repo.cite(&[citation, "--graphs", "graphs"], &[]).stdout);
    assert!(of("F(archiveNote) archiving").contains(", as committed in "));
    assert!(of("F(archiveNote) archived").contains(", not committed\n"));
}

#[test]
fn json_gives_each_citation_in_order() {
    let repo = Repo::new("json");
    let out = repo.cite(&["--json", REFUSAL, "D:archiveNot", "F(archiveNote)", "--graphs", "graphs"], &[]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("D:archiveNot names nothing in example.notes; did you mean D:archiveNote"));
    let doc: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(doc["schema"], "delurio-cite/0");
    let [clause, wrong, flow] = doc["clauses"].as_array().unwrap().as_slice() else { panic!("three: {doc}") };
    assert_eq!((&clause["graph"], &clause["kind"]), (&"example.notes".into(), &"refusal".into()));
    assert_eq!(clause["steps"], serde_json::json!([{ "flow": "example.archiveNote", "state": "archiving" }]));
    assert_eq!(clause["places"][0]["text"], "      NOT_FOUND: { status: 404 }");
    assert_eq!(clause["read"]["kept"], false);
    assert_eq!(clause["commit"], repo.git(&["rev-parse", "HEAD"]));
    assert_eq!(wrong["nearest"][0], "D:archiveNote");
    assert_eq!(flow["parts"]["step"], serde_json::json!(["archiving", "archived", "not_found"]));
    assert!(flow.get("digest").is_none() && flow["places"][0].get("text").is_none());
}

#[test]
fn a_reading_is_kept_for_a_session_and_for_nobody_else() {
    let repo = Repo::new("readings");
    let cite = |env: &[(&str, &str)], args: &[&str]| {
        let out = repo.cite(&[&[REFUSAL, "--graphs", "graphs"][..], args].concat(), env);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        text(&out.stdout)
    };
    // a person's terminal: nothing kept, and nothing said to be missing
    assert!(!cite(&[], &[]).contains("reading"));
    assert_eq!(repo.readings().len(), 0);
    // the flag, delurio's own variable, then an agent program's
    let all = [("DELURIO_SESSION", "own"), ("CLAUDE_CODE_SESSION_ID", "claude")];
    cite(&all, &["--session", "flag"]);
    cite(&all, &[]);
    cite(&all[1..], &[]);
    cite(&[("CODEX_THREAD_ID", "codex")], &[]);
    let sessions: Vec<String> = repo.readings().iter().map(|r| r["session"].as_str().unwrap().to_string()).collect();
    assert_eq!(sessions, ["flag", "own", "claude", "codex"]);
    let mut keys: Vec<String> = repo.readings()[0].as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert_eq!(keys, ["at", "digest", "graph", "kind", "ms", "name", "session"]);
    // a whole flow is an index, and no reading
    repo.cite(&["F(archiveNote)", "--graphs", "graphs", "--session", "s"], &[]);
    assert_eq!(repo.readings().len(), 4);
}

#[test]
fn a_record_that_cannot_be_written_stops_nothing() {
    let repo = Repo::new("unwritable");
    std::fs::write(repo.dir.join("state"), "a file where the folder would be").unwrap();
    let out = repo.cite(&[REFUSAL, "--graphs", "graphs", "--session", "s"], &[]);
    assert_eq!(out.status.code(), Some(0));
    let said = text(&out.stdout);
    assert!(said.contains("NOT_FOUND: { status: 404 }"), "{said}");
    assert!(said.lines().last().unwrap().starts_with("reading not kept: "), "{said}");
}

#[test]
fn what_cannot_run_exits_1_and_what_names_nothing_2() {
    let repo = Repo::new("exits");
    let exit = |args: &[&str]| repo.cite(args, &[]).status.code();
    assert_eq!(exit(&["--graphs", "graphs"]), Some(1));
    assert_eq!(exit(&[REFUSAL]), Some(1));
    assert_eq!(exit(&[REFUSAL, "--graphs", "nowhere"]), Some(1));
    assert_eq!(exit(&[REFUSAL, "--graphs", "graphs/app"]), Some(1));
    assert_eq!(exit(&[REFUSAL, "--graphs", "graphs", "--jsn"]), Some(1));
    assert_eq!(exit(&[REFUSAL, "--graphs"]), Some(1));
    assert_eq!(exit(&["D:933", "--graphs", "graphs"]), Some(2));
    assert_eq!(exit(&["archiveNote", "--graphs", "graphs"]), Some(2));
    assert_eq!(exit(&["F(archiveNote) FAIL.*", "--graphs", "graphs"]), Some(2));
    // a graph that does not load: only a citation that needs it cannot run
    std::fs::write(repo.dir.join("repo/graphs/archive/flow.yaml"), "id: example.archiveNote\ntitle: x\n").unwrap();
    assert_eq!(exit(&["F(archiveNote) archiving", "--graphs", "graphs"]), Some(1));
    assert_eq!(exit(&["D:Note", "--graphs", "graphs"]), Some(0));
    // the folder the project's file names
    std::fs::write(repo.dir.join("repo/delurio.yaml"), format!("delurio: {}\n", env!("CARGO_PKG_VERSION"))).unwrap();
    assert_eq!(exit(&["D:Note"]), Some(0));
}
