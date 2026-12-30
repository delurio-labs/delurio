//! `delurio act hook` on the built binary, given the events of Claude Code and of Codex as they send them
//! (F(act.record)): what is kept, what is asked of the agent, and that nothing it meets stops an agent.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};

const BIN: &str = env!("CARGO_BIN_EXE_delurio");

const FLOW: &str = "\
schema: delurio-graph/0
kind: flow
id: shop.pay
title: Pay
context:
  paid: { values: [true, false], initial: false }
guards:
  mayPay: \"not paid\"
initial: cart
states:
  cart:
    title: The cart
    on:
      PAY: { guard: mayPay, target: done }
  done: { type: final, title: Paid }
";

const CODE: &str = "\
// Pays, for one who may (F(shop.pay) `mayPay`).
export function pay() {
  return 1;
}

export function other() {
  return 1;
}
";

struct Shop {
    dir: PathBuf,
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

/// what the agent is told, nothing where the hook says nothing
fn asked(out: &Output) -> String {
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    if out.stdout.is_empty() {
        return String::new();
    }
    let said: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(said["hookSpecificOutput"]["hookEventName"], "PostToolUse");
    said["hookSpecificOutput"]["additionalContext"].as_str().unwrap().to_string()
}

impl Shop {
    fn new(name: &str) -> Shop {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("acts-hook").join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("repo")).unwrap();
        // git and the hook spell a folder without links
        let shop = Shop { dir: dir.canonicalize().map(|d| if cfg!(windows) { dir.clone() } else { d }).unwrap() };
        shop.write("graphs/pay/flow.yaml", FLOW);
        shop.write("src/pay.ts", CODE);
        shop.write(".gitignore", "dist/\n");
        for args in [&["init", "--quiet"][..], &["config", "core.autocrlf", "false"], &["add", "--all"]] {
            shop.git(args);
        }
        shop.git(&["commit", "--quiet", "--message", "x"]);
        shop
    }

    fn at(&self, path: &str) -> String {
        self.dir.join("repo").join(path).to_string_lossy().into_owned()
    }

    fn write(&self, path: &str, text: &str) {
        let at = self.at(path);
        std::fs::create_dir_all(Path::new(&at).parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }

    fn git(&self, args: &[&str]) {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
            .args(["-c", "core.hooksPath=/dev/null"])
            .args(args)
            .current_dir(self.dir.join("repo"))
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", text(&out.stderr));
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(BIN);
        command.args(args).current_dir(self.dir.join("repo"));
        let state = self.dir.join("state");
        command.env("XDG_STATE_HOME", &state).env("LOCALAPPDATA", &state).env("HOME", &state).env("TZ", "UTC");
        for name in ["SESSION", "AGENT", "FOR", "JOB", "PARENT_SESSION"] {
            command.env_remove(format!("DELURIO_{name}"));
        }
        command.env_remove("CLAUDE_CODE_SESSION_ID").env_remove("CODEX_THREAD_ID");
        command
    }

    fn heard(&self, command: &mut Command, event: &str) -> Output {
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
        // one that ends before it has read all is its own choice
        let _ = child.stdin.take().unwrap().write_all(event.as_bytes());
        child.wait_with_output().unwrap()
    }

    fn event(&self, session: &str, tool: &str, input: Value, answer: Value) -> Value {
        json!({
            "session_id": session, "cwd": self.at(""), "hook_event_name": "PostToolUse", "tool_use_id": "t",
            "tool_name": tool, "tool_input": input, "tool_response": answer,
        })
    }

    fn hook(&self, event: &Value) -> Output {
        self.heard(&mut self.command(&["act", "hook"]), &event.to_string())
    }

    /// an edit of one line, as Claude Code makes and tells it
    fn edits(&self, session: &str, path: &str, line: usize, to: &str) -> Output {
        let now = std::fs::read_to_string(self.at(path)).unwrap();
        let mut lines: Vec<&str> = now.lines().collect();
        let from = std::mem::replace(&mut lines[line - 1], to);
        self.write(path, &(lines.join("\n") + "\n"));
        let hunk = json!({
            "oldStart": line, "oldLines": 1, "newStart": line, "newLines": 1,
            "lines": [format!("-{from}"), format!("+{to}")],
        });
        let answer = json!({ "filePath": self.at(path), "structuredPatch": [hunk], "originalFile": now });
        self.hook(&self.event(session, "Edit", json!({ "file_path": self.at(path) }), answer))
    }

    fn shell(&self, session: &str, command: &str, answer: Value) -> Output {
        self.hook(&self.event(session, "Bash", json!({ "command": command }), answer))
    }

    fn acts(&self) -> Vec<Value> {
        let out = self.command(&["acts", "--json"]).output().unwrap();
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        let read: Value = serde_json::from_slice(&out.stdout).unwrap();
        read["acts"].as_array().unwrap().clone()
    }

    fn state(&self) -> PathBuf {
        let of_mac = if cfg!(target_os = "macos") { "Library/Application Support" } else { "" };
        self.dir.join("state").join(of_mac).join("delurio")
    }

    /// the clauses kept as read, by name
    fn readings(&self) -> Vec<String> {
        let kept = std::fs::read_to_string(self.state().join("readings.jsonl")).unwrap_or_default();
        let of = |line: &str| {
            let line: Value = serde_json::from_str(line).unwrap();
            assert_eq!(line["how"], "fileRead");
            line["name"].as_str().unwrap().to_string()
        };
        kept.lines().map(of).collect()
    }
}

#[test]
fn an_edit_that_cites_a_graph_is_kept_and_nothing_is_asked() {
    let shop = Shop::new("cited");
    assert_eq!(asked(&shop.edits("s1", "src/pay.ts", 3, "  return 2;")), "");
    let acts = shop.acts();
    let act = &acts[0];
    assert_eq!((acts.len(), &act["agent"], &act["session"]), (1, &json!("Claude Code"), &json!("s1")));
    assert_eq!(act["places"], json!([{ "path": "src/pay.ts", "fromLine": 3, "toLine": 3, "name": "pay" }]));
    assert_eq!(act["touches"], json!([{ "flow": "shop.pay", "step": "cart", "how": "citation" }]));
    assert_eq!(act["evidence"][0]["givenBy"], "citation");
}

#[test]
fn each_act_is_its_own_edit_and_not_what_was_there_before() {
    let shop = Shop::new("own");
    shop.edits("s1", "src/pay.ts", 3, "  return 2;");
    shop.edits("s2", "src/pay.ts", 7, "  return 3;");
    let acts = shop.acts();
    assert_eq!(acts[0]["places"], json!([{ "path": "src/pay.ts", "fromLine": 7, "toLine": 7, "name": "other" }]));
    assert_eq!((&acts[0]["session"], &acts[0]["evidence"]), (&json!("s2"), &json!([])));
    // a step of a graph that this edit took away is told from the graph as it was
    let graph = asked(&shop.edits("s1", "graphs/pay/flow.yaml", 12, "    title: Your cart"));
    assert!(graph.contains("--word"), "{graph}");
    assert_eq!(shop.acts()[0]["touches"], json!([{ "flow": "shop.pay", "step": "cart", "how": "editedLines" }]));
}

#[test]
fn an_act_that_lacks_evidence_is_asked_for_it_once_and_briefly_after() {
    let shop = Shop::new("asks");
    let first = asked(&shop.edits("s1", "src/pay.ts", 7, "  return 2;"));
    let id = shop.acts()[0]["id"].as_str().unwrap().to_string();
    assert!(first.contains(&format!("delurio act evidence {id} \"F(<flow>) <name>\"")), "{first}");
    let second = asked(&shop.edits("s1", "src/pay.ts", 7, "  return 3;"));
    assert!(second.ends_with("has no evidence and no known step") && !second.contains(&id), "{second}");
    // another session was told nothing yet; and the command is said as it is run there
    shop.write("src/pay.ts", CODE);
    let mut command = shop.command(&["act", "hook", "--command", "npx delurio"]);
    let event = shop.event("s2", "Write", json!({ "file_path": shop.at("src/pay.ts") }), json!({ "type": "x" }));
    let other = asked(&shop.heard(&mut command, &event.to_string()));
    assert!(other.contains("npx delurio act evidence a"), "{other}");
    // that the file changed and not where: its graphs at most, and never a step
    assert!(shop.acts()[0]["touches"].as_array().unwrap().iter().all(|t| t["step"].is_null()));
    // what it is asked for it can give, from wherever it stands
    let give = ["act", "evidence", &id, "F(shop.pay) mayPay"];
    let given = shop.command(&give).env("DELURIO_SESSION", "s1").current_dir(std::env::temp_dir()).output().unwrap();
    assert_eq!(given.status.code(), Some(0), "{}", text(&given.stderr));
}

#[test]
fn a_shell_command_s_changes_are_kept_where_the_program_found_them() {
    let shop = Shop::new("shell");
    shop.write("src/pay.ts", &CODE.replacen("return 1", "return 2", 1));
    shop.write("src/new.ts", "// F(shop.pay) `cart`\nexport const x = 1;\n");
    shop.write("dist/out.js", "1\n");
    let hunk = json!({ "newStart": 3, "lines": ["-  return 1;", "+  return 2;", " }"] });
    let diff = json!({
        "files": [{ "filePath": shop.at("src/pay.ts"), "hunks": [hunk] }],
        "changedFiles": [shop.at("src/pay.ts"), shop.at("dist/out.js")], "createdFiles": [shop.at("src/new.ts")],
    });
    let answer = json!({ "stdout": "", "bashEditDiff": diff });
    assert_eq!(asked(&shop.shell("s1", "git pull", answer.clone())), "");
    assert_eq!(shop.acts(), Vec::<Value>::new());
    shop.shell("s1", "sed -i s/1/2/ src/pay.ts", answer);
    let places = &shop.acts()[0]["places"];
    let paths: Vec<&str> = places.as_array().unwrap().iter().map(|p| p["path"].as_str().unwrap()).collect();
    assert_eq!(paths, ["src/pay.ts", "src/new.ts"]);
}

#[test]
fn a_clause_shown_whole_is_kept_as_read_and_only_then() {
    let shop = Shop::new("read");
    let part = |from: usize, to: usize| FLOW.lines().skip(from - 1).take(to - from + 1).collect::<Vec<_>>().join("\n");
    // half of a step is not the step
    shop.shell("s1", "sed -n 11,12p graphs/pay/flow.yaml", json!({ "stdout": part(11, 12) }));
    // what was printed of a file no command names is not looked for
    shop.shell("s1", "cat notes", json!({ "stdout": FLOW }));
    assert_eq!(shop.readings(), Vec::<String>::new());
    let numbered: Vec<String> = part(8, 14).lines().enumerate().map(|(i, l)| format!("{}:{l}", i + 8)).collect();
    shop.shell("s1", "cd graphs && grep -n '' pay/*.yaml", json!({ "stdout": numbered.join("\n") }));
    assert_eq!(shop.readings(), ["cart", "mayPay"]);
    let file = json!({ "filePath": shop.at("graphs/pay/flow.yaml"), "content": FLOW, "startLine": 1 });
    shop.hook(&shop.event("s1", "Read", json!({}), json!({ "type": "text", "file": file })));
    // once a session is enough
    assert_eq!(shop.readings(), ["cart", "mayPay", "done", "paid"]);
    // and it was read before the change
    shop.edits("s1", "src/pay.ts", 3, "  return 2;");
    let answers = shop.acts()[0]["evidence"][0]["answers"].clone();
    assert_eq!((&answers["readBefore"], &answers["readHow"]), (&json!("yes"), &json!("fileRead")));
    // no command and no text is in the record
    for file in ["acts.jsonl", "readings.jsonl"] {
        let kept = std::fs::read_to_string(shop.state().join(file)).unwrap();
        assert!(!kept.contains("grep") && !kept.contains("The cart") && !kept.contains("return 2"), "{kept}");
    }
}

#[test]
fn a_patch_of_codex_is_kept_as_codex_s() {
    let shop = Shop::new("codex");
    shop.write("src/pay.ts", &CODE.replacen("return 1", "return 2", 1));
    let patch = "*** Begin Patch\n*** Update File: src/pay.ts\n@@ export function pay() {\n-  return 1;\n+  return 2;\n }\n*** End Patch";
    let mut event = shop.event("c1", "apply_patch", json!({ "command": patch }), json!("Done!"));
    event["turn_id"] = json!("t1");
    assert_eq!(asked(&shop.hook(&event)), "");
    let act = &shop.acts()[0];
    assert_eq!((&act["agent"], &act["places"][0]["name"]), (&json!("Codex"), &json!("pay")));
    assert_eq!(act["touches"][0]["step"], "cart");
}

#[test]
fn a_session_that_is_over_has_no_act_at_work() {
    let shop = Shop::new("over");
    for session in ["s1", "s1", "s2"] {
        shop.edits(session, "src/pay.ts", 3, &format!("  return {session}{};", shop.acts().len()));
    }
    let over = json!({ "session_id": "s1", "cwd": shop.at(""), "hook_event_name": "SessionEnd", "reason": "other" });
    let out = shop.hook(&over);
    assert_eq!((out.status.code(), out.stdout.len()), (Some(0), 0));
    let of = |act: &Value| (act["session"].as_str().unwrap().to_string(), act["status"].as_str().unwrap().to_string());
    let status: Vec<(String, String)> = shop.acts().iter().map(of).collect();
    let is = |s: &str, w: &str| (s.to_string(), w.to_string());
    assert_eq!(status, [is("s2", "working"), is("s1", "ended"), is("s1", "ended")]);
}

#[test]
fn what_one_command_shows_and_changes_was_not_read_before() {
    let shop = Shop::new("at-once");
    shop.write("src/pay.ts", &CODE.replacen("return 1", "return 2", 1));
    let hunk = json!({ "newStart": 3, "lines": ["-  return 1;", "+  return 2;"] });
    let diff = json!({ "files": [{ "filePath": shop.at("src/pay.ts"), "hunks": [hunk] }] });
    let command = "cat graphs/pay/flow.yaml; sed -i s/1/2/ src/pay.ts";
    shop.shell("s1", command, json!({ "stdout": FLOW, "bashEditDiff": diff }));
    assert!(shop.readings().contains(&"mayPay".to_string()));
    assert_eq!(shop.acts()[0]["evidence"][0]["answers"]["readBefore"], "unknown");
}

#[test]
fn a_text_that_two_graphs_have_was_read_where_it_was_shown_twice() {
    let shop = Shop::new("twice");
    shop.write("graphs/refund/flow.yaml", &FLOW.replace("shop.pay", "shop.refund"));
    let both = "cat graphs/pay/flow.yaml graphs/refund/flow.yaml";
    shop.shell("s1", &format!("{both} | head -17"), json!({ "stdout": FLOW }));
    assert_eq!(shop.readings(), Vec::<String>::new());
    let shown = FLOW.to_string() + &FLOW.replace("shop.pay", "shop.refund");
    shop.shell("s1", both, json!({ "stdout": shown }));
    assert_eq!(shop.readings().len(), 8);
}

#[test]
fn how_evidence_is_given_is_said_at_the_first_act_that_lacks_it() {
    let shop = Shop::new("first-lack");
    assert_eq!(asked(&shop.edits("s1", "src/pay.ts", 3, "  return 2;")), "");
    let first = asked(&shop.edits("s1", "src/pay.ts", 7, "  return 3;"));
    assert!(first.contains("act evidence"), "{first}");
}

#[test]
fn a_file_that_is_gone_leads_to_no_step() {
    let shop = Shop::new("gone");
    // its citation was taken out before, by whoever
    std::fs::remove_file(shop.at("src/pay.ts")).unwrap();
    let diff = json!({ "deletedFiles": [shop.at("src/pay.ts")] });
    shop.shell("s1", "rm src/pay.ts", json!({ "stdout": "", "bashEditDiff": diff }));
    let act = &shop.acts()[0];
    assert_eq!((&act["places"][0]["path"], &act["evidence"]), (&json!("src/pay.ts"), &json!([])));
    assert!(act["touches"].as_array().unwrap().iter().all(|t| t["step"].is_null()), "{act}");
}

#[test]
fn a_patch_that_was_not_put_on_is_no_act() {
    let shop = Shop::new("refused");
    let patch = "*** Begin Patch\n*** Update File: src/pay.ts\n@@\n-  return 1;\n+  return 9;\n*** Update File: src/none.ts\n@@\n+x\n*** Delete File: graphs/pay/flow.yaml\n*** End Patch";
    let mut event = shop.event("c1", "apply_patch", json!({ "command": patch }), json!("Failed to find lines"));
    event["turn_id"] = json!("t1");
    assert_eq!(asked(&shop.hook(&event)), "");
    assert_eq!(shop.acts(), Vec::<Value>::new());
}

#[cfg(unix)]
#[test]
fn a_link_leads_to_the_same_files() {
    let shop = Shop::new("links");
    let link = shop.dir.join("link");
    std::os::unix::fs::symlink(shop.dir.join("repo"), &link).unwrap();
    let mut event = shop.event("s1", "Bash", json!({ "command": "cat graphs/pay/*.yaml" }), json!({ "stdout": FLOW }));
    event["cwd"] = json!(link);
    shop.hook(&event);
    assert_eq!(shop.readings().len(), 4);
    // one of a folder that is a link within the worktree, beside one that git ignores
    std::os::unix::fs::symlink(shop.at("src"), shop.at("lnk")).unwrap();
    shop.write("dist/o.js", "1\n");
    shop.write("src/x.ts", "1\n");
    let diff = json!({ "createdFiles": [shop.at("dist/o.js"), shop.at("lnk/x.ts")] });
    shop.shell("s1", "make", json!({ "stdout": "", "bashEditDiff": diff }));
    assert_eq!(shop.acts()[0]["places"], json!([{ "path": "src/x.ts", "fromLine": 1, "toLine": 1 }]));
}

#[test]
fn no_word_and_no_file_holds_the_agent_up() {
    let shop = Shop::new("long");
    let started = std::time::Instant::now();
    shop.write("docker-compose.production.yaml", "a: 1\n");
    let stars: String = (0..3000).map(|i| format!("* **word{i}** card ************42\n")).collect();
    shop.shell("s1", &format!("cat <<E > a.md\n{stars}E"), json!({ "stdout": "x" }));
    shop.write("src/big.ts", &"export const a = 1;\n".repeat(200_000));
    let made = json!({ "type": "create", "structuredPatch": [] });
    shop.hook(&shop.event("s1", "Write", json!({ "file_path": shop.at("src/big.ts") }), made));
    assert_eq!(shop.acts()[0]["places"][0]["toLine"], 200_000);
    // seconds on a busy machine, and hours before
    assert!(started.elapsed().as_secs() < 60, "{:?}", started.elapsed());
}

/// the program an act was done by is found above the hook, and its end is found once it is gone
#[cfg(target_os = "linux")]
#[test]
fn an_act_of_a_program_that_died_is_ended() {
    let shop = Shop::new("died");
    let agent = shop.dir.join("claude");
    std::fs::copy("/bin/sh", &agent).unwrap();
    shop.write("src/pay.ts", &CODE.replacen("return 1", "return 2", 1));
    let event = shop.event("s1", "Edit", json!({ "file_path": shop.at("src/pay.ts") }), json!({}));
    let mut command = Command::new(&agent);
    // a shell that has more to do starts the hook as a process of its own
    command.args(["-c", "\"$0\" act hook; exit 0", BIN]).current_dir(shop.dir.join("repo"));
    command.env("XDG_STATE_HOME", shop.dir.join("state")).env_remove("DELURIO_SESSION");
    asked(&shop.heard(&mut command, &event.to_string()));
    let kept = std::fs::read_to_string(shop.state().join("acts.jsonl")).unwrap();
    assert!(kept.contains("\"program\":{\"pid\":"), "{kept}");
    // the next session to write ends it
    shop.edits("s2", "src/pay.ts", 7, "  return 3;");
    let kept = std::fs::read_to_string(shop.state().join("acts.jsonl")).unwrap();
    assert!(kept.contains("\"by\":\"delurio\""), "{kept}");
}

#[test]
fn nothing_the_hook_meets_stops_an_agent() {
    let shop = Shop::new("stops-nothing");
    let quiet = |out: Output| assert_eq!((out.status.code(), text(&out.stdout)), (Some(0), String::new()));
    let hook = |event: &str| shop.heard(&mut shop.command(&["act", "hook"]), event);
    quiet(hook(""));
    quiet(hook("{\"hook_event_name\":3}"));
    quiet(shop.heard(&mut shop.command(&["act", "hook", "--what"]), "{}"));
    // nobody listens to what it says
    let mut deaf = shop.command(&["act", "hook"]).stdin(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap();
    drop(deaf.stderr.take());
    assert_eq!(deaf.wait().unwrap().code(), Some(0));
    // an edit where there are no graphs
    let elsewhere = shop.event("s1", "Write", json!({ "file_path": "/nowhere/a.ts" }), json!({ "type": "create" }));
    quiet(shop.hook(&elsewhere));
    // a record that cannot be written
    std::fs::create_dir_all(shop.state().parent().unwrap()).unwrap();
    std::fs::write(shop.state(), "in the way").unwrap();
    quiet(shop.edits("s1", "src/pay.ts", 3, "  return 2;"));
    // a project whose file cannot be read, or that pins a release that keeps no acts
    for file in ["version: [", "version: 0.31.0\n"] {
        shop.write("delurio.yaml", file);
        quiet(shop.edits("s1", "src/pay.ts", 3, "  return 4;"));
    }
}
