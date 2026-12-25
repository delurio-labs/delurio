//! `delurio claims --base` (SPEC.md §15) on a repository of its own, through this crate's binary: a pending entry added,
//! code changed without its graph, a description that says why the graph stays, and what it cannot say.

use std::path::{Path, PathBuf};
use std::process::Command;

const CLAIMS: &str = "schema: delurio-graph/0\nkind: claims\nid: shop\nsources:\n  api: { openapi: api.yaml }\nclaims:\n  api:\n    GET /health: { system: the health check }\n";
const FLOW: &str = "schema: delurio-graph/0\nkind: flow\nid: shop.pay\ninitial: open\nstates:\n  open: { source: \"src/pay.ts:2\", on: { PAY: paid } }\n  paid: { type: final }\n";

fn git(repo: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.test", "-c", "commit.gpgsign=false"])
        .args(["-c", "core.hooksPath=", "-c", "init.defaultBranch=main"])
        .args(args)
        .current_dir(repo)
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn write(repo: &Path, file: &str, text: &str) {
    let path = repo.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// a repository with one commit, on `main`, and a branch checked out after it
fn repo(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("claims").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "--quiet"]);
    write(&dir, "graphs/claims.yaml", CLAIMS);
    write(&dir, "graphs/pay/flow.yaml", FLOW);
    write(&dir, "src/pay.ts", "// pay\npay()\n\n\n\nlog()\n");
    git(&dir, &["add", "."]);
    git(&dir, &["commit", "--quiet", "-m", "first"]);
    git(&dir, &["checkout", "--quiet", "-b", "change"]);
    dir
}

/// the exit code, what it finds and what it says
fn claims(repo: &Path, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_delurio")).arg("claims").args(args).current_dir(repo).output().unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).replace("\r\n", "\n");
    (out.status.code().unwrap(), text(&out.stdout), text(&out.stderr))
}

#[test]
fn a_pending_entry_the_change_adds() {
    let dir = repo("pending");
    assert_eq!(claims(&dir, &["--base", "main"]).0, 0);
    write(
        &dir,
        "graphs/claims.yaml",
        &format!("{CLAIMS}    GET /x: {{ pending: {{ issue: 3, until: 2027-01-31 }} }}\n"),
    );
    // in the working tree, and once it is a commit
    let (code, out, err) = claims(&dir, &["--base", "main"]);
    assert_eq!(code, 2, "{err}");
    assert!(out.starts_with("graphs/claims.yaml:9:15: error: GET /x of api is pending"), "{out}");
    assert!(out.trim_end().ends_with("[claim-pending-added]"), "{out}");
    git(&dir, &["commit", "--quiet", "-am", "pending"]);
    assert_eq!(claims(&dir, &["--base", "main", "--head", "change"]).0, 2);
    // the other way round it is one taken out
    git(&dir, &["checkout", "--quiet", "-b", "fixed"]);
    write(&dir, "graphs/claims.yaml", CLAIMS);
    assert_eq!(claims(&dir, &["--base", "change"]).0, 0);
}

#[test]
fn code_changed_without_its_graph() {
    let dir = repo("untouched");
    write(&dir, "src/pay.ts", "// pay\npay()\n\n\n\nlog('x')\n");
    assert_eq!(claims(&dir, &["--base", "main"]).0, 0, "a line no anchor names");
    write(&dir, "src/pay.ts", "// pay\npayTwice()\n\n\n\nlog()\n");
    let (code, out, _) = claims(&dir, &["graphs", "--base", "main"]);
    assert_eq!(code, 2);
    assert!(out.starts_with("graphs/pay/flow.yaml:6:11: error: the code of the flow shop.pay changed"), "{out}");
    assert!(
        out.contains(
            "graphs/pay/flow.yaml:6:11: note: line 2 of src/pay.ts changed: the anchor of states.open in flow.yaml\n"
        ),
        "{out}"
    );

    // the description says why the graph stays: as text, and as the event GitHub gives a workflow
    let description = dir.join("../untouched-description");
    let said = |text: &str| {
        std::fs::write(&description, text).unwrap();
        claims(&dir, &["--base", "main", "--description", description.to_str().unwrap()])
    };
    let (code, out, err) = said("Fixes #3\n\nGraph: unchanged — the call only has another name\n");
    assert_eq!((code, out.as_str()), (0, ""), "{err}");
    assert!(err.contains("the code of 1 graph changed and the graphs stay: the call only has another name"), "{err}");
    assert_eq!(said(r#"{ "pull_request": { "body": "Graph: unchanged — the call only has another name" } }"#).0, 0);
    let (code, _, err) = said("Graph: unchanged — rename\n");
    assert_eq!(code, 2);
    assert!(err.contains("gives no reason of 10 characters or more"), "{err}");

    // the graph brought up to date
    write(&dir, "graphs/pay/flow.yaml", &FLOW.replace("id: shop.pay", "id: shop.pay\ntitle: Pay"));
    assert_eq!(claims(&dir, &["--base", "main"]).0, 0);
}

#[test]
fn what_it_cannot_say_is_no_pass() {
    let dir = repo("cannot");
    for (args, why) in [
        (&["graphs"][..], "claims needs --base"),
        (&["--base", "nowhere"], "nowhere is not a commit"),
        (&["--base", "main", "--app"], "--app needs a value"),
        (&["--base", "main", "--graph", "x"], "claims has no option --graph"),
        (&["specs", "--base", "main"], "specs has no files in the working tree"),
        (&["--base", "main", "--description", "yok.md"], "cannot read yok.md"),
    ] {
        let (code, out, err) = claims(&dir, args);
        assert_eq!((code, out.as_str()), (1, ""), "{args:?}: {err}");
        assert!(err.contains(why), "{args:?}: {err}");
    }
    write(&dir, "graphs/pay/flow.yaml", "id: [\n");
    let (code, _, err) = claims(&dir, &["--base", "main"]);
    assert_eq!(code, 1);
    assert!(err.contains("graphs/pay/flow.yaml does not load"), "{err}");
}
