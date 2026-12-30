//! `delurio act` and `delurio acts` on the built binary: a made-up shop in a git repository of its own, agents that work
//! in it, and the person who reads what they did. The record is in a state folder of the test's.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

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
      LEAVE: left
  done: { type: final, title: Paid }
  left: { type: final, title: Left }
assertions:
  - id: paid-once
    never: \"state == 'cart' and paid\"
";

const NEEDS: &str = "\
schema: delurio-graph/0
kind: needs
id: shop.pay
needs:
  - id: pay-once
    need: A person pays once.
    evidence:
      - state: done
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

impl Shop {
    fn new(name: &str) -> Shop {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("acts-command").join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("repo")).unwrap();
        let shop = Shop { dir };
        shop.write("graphs/pay/flow.yaml", FLOW);
        shop.write("graphs/pay/needs.yaml", NEEDS);
        shop.write("src/pay.ts", CODE);
        shop.git(&["init", "--quiet"]);
        shop.git(&["config", "core.autocrlf", "false"]);
        shop.commit();
        shop
    }

    fn write(&self, path: &str, text: &str) {
        let at = self.dir.join("repo").join(path);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }

    fn edit(&self, path: &str, from: &str, to: &str) {
        let text = std::fs::read_to_string(self.dir.join("repo").join(path)).unwrap();
        assert!(text.contains(from), "{path} has no {from:?}");
        self.write(path, &text.replacen(from, to, 1));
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

    fn commit(&self) {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--message", "x"]);
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(BIN);
        command.args(args).current_dir(self.dir.join("repo"));
        let state = self.dir.join("state");
        command.env("XDG_STATE_HOME", &state).env("LOCALAPPDATA", &state).env("HOME", &state);
        for name in ["DELURIO_SESSION", "CLAUDE_CODE_SESSION_ID", "CODEX_THREAD_ID", "DELURIO_AGENT", "DELURIO_FOR"] {
            command.env_remove(name);
        }
        command.env_remove("DELURIO_JOB").env_remove("DELURIO_PARENT_SESSION").env("TZ", "UTC");
        command
    }

    /// where the record is, in the folder that this system's environment names
    fn state(&self) -> PathBuf {
        let of_mac = if cfg!(target_os = "macos") { "Library/Application Support" } else { "" };
        self.dir.join("state").join(of_mac).join("delurio")
    }

    /// as an agent of this session runs it
    fn agent(&self, session: &str, args: &[&str]) -> Output {
        self.command(args).env("DELURIO_SESSION", session).env("DELURIO_AGENT", "Robot").output().unwrap()
    }

    /// as an agent, with an answer in JSON and this exit
    fn told(&self, session: &str, args: &[&str], exit: i32) -> Value {
        let out = self.agent(session, &[args, &["--json"]].concat());
        assert_eq!(out.status.code(), Some(exit), "{args:?}: {}", text(&out.stderr));
        serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{args:?}: {e}: {}", text(&out.stdout)))
    }

    /// as the person runs it in a terminal
    fn person(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn acts(&self, args: &[&str]) -> Value {
        let out = self.person(&[&["acts"], args, &["--json"]].concat());
        assert_eq!(out.status.code(), Some(0), "{args:?}: {}", text(&out.stderr));
        serde_json::from_slice(&out.stdout).unwrap()
    }

    /// the act of a changed `pay`, by its id
    fn changed(&self, session: &str) -> String {
        self.edit("src/pay.ts", "return 1;", "return 2;");
        id(&self.told(session, &["act", "change", "src/pay.ts"], 0))
    }
}

fn id(answer: &Value) -> String {
    answer["acts"][0]["id"].as_str().unwrap_or_else(|| panic!("no act: {answer}")).to_string()
}

#[test]
fn a_change_of_code_is_kept_with_its_step_and_what_it_cites() {
    let shop = Shop::new("change");
    // asked for before the change, so read before it
    assert!(shop.agent("s1", &["cite", "F(shop.pay) mayPay", "--graphs", "graphs"]).status.success());
    shop.edit("src/pay.ts", "return 1;", "return 2;");
    let args = ["act", "change", "src/pay.ts", "--for", "Ada", "--job", "Let people pay", "--why", "It was asked"];
    let told = shop.told("s1", &args, 0);
    assert_eq!((&told["schema"], &told["asks"], &told["refused"]), (&json!("delurio-act/0"), &json!([]), &json!([])));
    let act = &told["acts"][0];
    assert_eq!(act["touches"], json!([{ "flow": "shop.pay", "step": "cart", "how": "citation" }]));
    assert_eq!(act["places"], json!([{ "path": "src/pay.ts", "fromLine": 3, "toLine": 3, "name": "pay" }]));
    assert_eq!(
        (&act["agent"], &act["onBehalfOf"], &act["job"]),
        (&json!("Robot"), &json!("Ada"), &json!("Let people pay"))
    );
    assert_eq!((&act["kind"], &act["status"]), (&json!("changesCode"), &json!("working")));

    let read = &shop.acts(&["show", act["id"].as_str().unwrap()])["acts"][0];
    let evidence = &read["evidence"][0];
    assert_eq!(evidence["clause"], json!({ "graph": "shop.pay", "kind": "guard", "name": "mayPay" }));
    assert_eq!((&evidence["givenBy"], &evidence["result"]), (&json!("citation"), &json!("unknown")));
    let answers = &evidence["answers"];
    assert_eq!(
        (&answers["exists"], &answers["readBefore"], &answers["same"]),
        (&json!("yes"), &json!("yes"), &json!("yes"))
    );
    assert_eq!((&answers["readHow"], &read["verdict"]), (&json!("asked"), &json!("notJudged")));
}

#[test]
fn an_act_that_leads_nowhere_is_asked_once_and_its_evidence_tells_the_step() {
    let shop = Shop::new("ask");
    shop.edit("src/pay.ts", "export function other() {\n  return 1;", "export function other() {\n  return 2;");
    let out = shop.agent("s1", &["act", "change", "src/pay.ts"]);
    let said = text(&out.stdout);
    assert!(said.contains("step unknown") && said.contains("has no evidence and no known step"), "{said}");
    let act = said.split(' ').next().unwrap().to_string();
    // a name that is not there: the nearest, and nothing kept
    let wrong = shop.told("s1", &["act", "evidence", &act, "F(shop.pay) mayPya"], 2);
    assert_eq!(
        (&wrong["refused"][0]["code"], &wrong["refused"][0]["nearest"][0]),
        (&json!("CLAUSE_UNKNOWN"), &json!("F(shop.pay) `mayPay`"))
    );
    assert_eq!(wrong["acts"][0]["evidence"], json!([]));
    let given = shop.told("s1", &["act", "evidence", &act, "F(shop.pay) mayPay"], 0);
    assert_eq!(given["acts"][0]["touches"], json!([{ "flow": "shop.pay", "step": "cart", "how": "evidence" }]));
    assert_eq!((&given["acts"][0]["evidence"][0]["link"], &given["asks"]), (&json!("tookFrom"), &json!([])));
    // it was not asked for before the act, and that is said as not known
    let read = shop.acts(&["show", &act]);
    assert_eq!(read["acts"][0]["evidence"][0]["answers"]["readBefore"], "unknown");
}

#[test]
fn a_change_of_a_graph_rests_outside_the_graph() {
    let shop = Shop::new("graph");
    shop.edit("graphs/pay/flow.yaml", "title: The cart", "title: Your cart");
    // a graph and code in one run are an act each
    shop.edit("src/pay.ts", "return 1;", "return 2;");
    let told = shop.told("s1", &["act", "change", "."], 0);
    let kinds: Vec<&Value> = told["acts"].as_array().unwrap().iter().map(|a| &a["kind"]).collect();
    assert_eq!(kinds, [&json!("editsGraph"), &json!("changesCode")]);
    assert_eq!(told["acts"][0]["touches"], json!([{ "flow": "shop.pay", "step": "cart", "how": "editedLines" }]));
    assert!(told["asks"][0].as_str().unwrap().contains("--word"), "{told}");
    let (graph, code) = (id(&told), told["acts"][1]["id"].as_str().unwrap().to_string());

    let word = ["--word", "Call it your cart", "--by", "Ada", "--when", "2026-12-30T09:00+09:00", "--where", "issue 4"];
    let code_of = |answer: Value| answer["refused"][0]["code"].as_str().unwrap().to_string();
    assert_eq!(code_of(shop.told("s1", &["act", "evidence", &graph, "F(shop.pay) mayPay"], 2)), "WRONG_SIDE");
    assert_eq!(code_of(shop.told("s1", &[&["act", "evidence", &code], &word[..]].concat(), 2)), "WRONG_SIDE");
    assert_eq!(code_of(shop.told("s2", &[&["act", "evidence", &graph], &word[..]].concat(), 2)), "NOT_ITS_ACT");
    shop.told("s1", &[&["act", "evidence", &graph], &word[..]].concat(), 0);
    shop.told("s1", &["act", "evidence", &graph, "F(shop.pay) needs/pay-once"], 0);
    let act = &shop.acts(&["show", &graph])["acts"][0];
    let said =
        json!({ "text": "Call it your cart", "by": "Ada", "at": "2026-12-30T00:00:00.000Z", "where": "issue 4" });
    assert_eq!((&act["evidence"][0]["word"], &act["evidence"][1]["clause"]["kind"]), (&said, &json!("need")));
}

#[test]
fn another_session_judges_and_the_answers_follow_the_graph() {
    let shop = Shop::new("judge");
    let act = shop.changed("s1");
    let evidence = format!("{act}.1");
    let verdict = || shop.acts(&["show", &act])["acts"][0]["verdict"].clone();
    let own = shop.told("s1", &["act", "judge", &evidence, "agrees"], 2);
    assert_eq!(own["refused"][0]["code"], "ITS_OWN_CHANGE");
    assert_eq!(verdict(), "notJudged");
    shop.told("s2", &["act", "judge", &evidence, "agrees"], 0);
    let read = &shop.acts(&["show", &act])["acts"][0];
    assert_eq!((&read["verdict"], &read["evidence"][0]["judgedBy"]), (&json!("holds"), &json!("agent")));
    // the clause's text changes, then goes, and comes back: nothing of it is kept
    shop.edit("graphs/pay/flow.yaml", "\"not paid\"", "\"paid == false\"");
    assert_eq!(shop.acts(&["show", &act])["acts"][0]["evidence"][0]["answers"]["same"], "no");
    assert_eq!(verdict(), "stale");
    shop.write("graphs/pay/flow.yaml", &FLOW.replace("mayPay", "canPay"));
    assert_eq!(shop.acts(&["show", &act])["acts"][0]["evidence"][0]["answers"]["exists"], "no");
    // a comment is no change of what it says
    shop.write("graphs/pay/flow.yaml", &FLOW.replace("guards:", "guards: # who may"));
    assert_eq!(verdict(), "holds");
}

#[test]
fn a_review_rests_on_what_it_compared_and_finds_it_itself() {
    let shop = Shop::new("review");
    let told =
        shop.told("s1", &["act", "review", "F(shop.pay) mayPay", "F(shop.pay) paid-once", "--at", "src/pay.ts"], 0);
    let act = &told["acts"][0];
    assert_eq!(act["touches"], json!([{ "flow": "shop.pay", "step": "cart", "how": "comparison" }]));
    assert_eq!(act["places"], json!([{ "path": "src/pay.ts" }]));
    let given: Vec<(&Value, &Value)> =
        act["evidence"].as_array().unwrap().iter().map(|e| (&e["link"], &e["givenBy"])).collect();
    assert_eq!(given, [(&json!("comparedWith"), &json!("agent")); 2]);
    shop.told("s1", &["act", "judge", &format!("{}.2", id(&told)), "differs"], 0);
    assert_eq!(shop.acts(&[])["acts"][0]["verdict"], "differs");
    // one wrong name: no review of half of them is kept
    shop.told("s1", &["act", "review", "F(shop.pay) mayPay", "F(shop.pay) nothing"], 2);
    assert_eq!(shop.acts(&[])["acts"].as_array().unwrap().len(), 1);
}

#[test]
fn the_acts_of_every_worktree_are_listed_newest_first() {
    let shop = Shop::new("list");
    let first = shop.changed("s1");
    shop.git(&["worktree", "add", "--quiet", "--detach", "../other"]);
    let other = shop.dir.join("other");
    std::fs::write(other.join("src/pay.ts"), CODE.replacen("return 1", "return 3", 1)).unwrap();
    let mut there = shop.command(&["act", "change", "src/pay.ts", "--session", "s2", "--agent", "Robot", "--json"]);
    let out = there.current_dir(&other).output().unwrap();
    let second = id(&serde_json::from_slice(&out.stdout).unwrap());
    let ids = |answer: Value| -> Vec<String> {
        answer["acts"].as_array().unwrap().iter().map(|a| a["id"].as_str().unwrap().to_string()).collect()
    };
    assert_eq!(ids(shop.acts(&[])), [second.clone(), first.clone()]);
    let last = shop.acts(&["--last", "1"]);
    assert_eq!((&last["more"], ids(last.clone())), (&json!(1), vec![second.clone()]));
    // the clause changes in this worktree alone, and the act of the other rests on that one's graphs
    shop.edit("graphs/pay/flow.yaml", "\"not paid\"", "\"paid == false\"");
    let same = |answer: &Value, i: usize| answer["acts"][i]["evidence"][0]["answers"]["same"].clone();
    let on = shop.acts(&["on", "F(shop.pay) mayPay"]);
    assert_eq!((same(&on, 0), same(&on, 1)), (json!("yes"), json!("no")));
    // and on this one's once it is gone
    std::fs::remove_dir_all(&other).unwrap();
    let gone = shop.acts(&["show", &second]);
    assert_eq!((same(&gone, 0), &gone["acts"][0]["worktreeIsThere"]), (json!("no"), &json!(false)));
    assert_eq!(shop.person(&["acts", "on", "F(shop.pay) mayPya"]).status.code(), Some(2));
    assert_eq!(ids(shop.acts(&["on", "F(shop.pay) paid-once"])), Vec::<String>::new());
    let said = text(&shop.person(&["acts", "--last", "1"]).stdout);
    assert!(said.contains("Robot, it did not say for whom") && said.ends_with("1 older: --last 2\n"), "{said}");
}

#[test]
fn a_session_ends_its_acts() {
    let shop = Shop::new("end");
    let act = shop.changed("s1");
    assert_eq!(shop.told("s2", &["act", "end", &act], 2)["refused"][0]["code"], "NOT_ITS_ACT");
    assert_eq!(shop.told("s2", &["act", "end"], 0)["acts"], json!([]));
    let ended = shop.told("s1", &["act", "end"], 0);
    assert_eq!((&ended["acts"][0]["status"], &ended["acts"][0]["endedBy"]), (&json!("ended"), &json!("session")));
    let late = shop.told("s1", &["act", "evidence", &act, "F(shop.pay) mayPay"], 2);
    assert_eq!(late["refused"][0]["code"], "ACT_ENDED");
}

#[test]
fn nothing_stops_the_agent_s_work() {
    let shop = Shop::new("stops");
    shop.edit("src/pay.ts", "return 1;", "return 2;");
    // where the state folder should be is a file
    std::fs::write(shop.dir.join("state"), "").unwrap();
    let told = shop.told("s1", &["act", "change", "src/pay.ts"], 0);
    assert_eq!((&told["refused"][0]["code"], &told["acts"]), (&json!("RECORD_UNWRITABLE"), &json!([])));
    // and to the person that is not "no agent"
    let read = shop.person(&["acts"]);
    assert_eq!((read.status.code(), text(&read.stdout)), (Some(1), String::new()));
    assert!(text(&read.stderr).contains("cannot be read"), "{}", text(&read.stderr));
    std::fs::remove_file(shop.dir.join("state")).unwrap();
    assert_eq!(shop.told("s1", &["act", "change", "graphs"], 0)["refused"][0]["code"], "NOTHING_CHANGED");
    std::fs::remove_dir_all(shop.dir.join("repo/graphs")).unwrap();
    assert_eq!(shop.told("s1", &["act", "change", "src"], 0)["refused"][0]["code"], "NO_GRAPHS");
    assert!(!shop.state().join("acts.jsonl").exists());
    // who acts is said, never supposed
    for (args, missing) in [(&["--agent", "Robot"], "no session"), (&["--session", "s1"], "no agent")] {
        let out = shop.person(&[&["act", "change", "src/pay.ts"][..], args].concat());
        assert_eq!(out.status.code(), Some(1));
        assert!(text(&out.stderr).contains(missing), "{}", text(&out.stderr));
    }
}

#[test]
fn the_shares_count_steps_and_evidence() {
    let shop = Shop::new("shares");
    let act = shop.changed("s1");
    shop.told("s2", &["act", "judge", &format!("{act}.1"), "agrees"], 0);
    shop.write("src/free.ts", "export const a = 1;\n");
    shop.told("s1", &["act", "change", "src/free.ts"], 0);
    let shares = shop.acts(&["shares"]);
    let of = |key: &str| shares[key].as_u64().unwrap();
    assert_eq!((of("acts"), of("stepKnown"), of("holds"), of("noEvidence"), of("readBefore")), (2, 1, 1, 1, 0));
    assert_eq!((&shares["kinds"][0]["kind"], &shares["kinds"][0]["acts"]), (&json!("changesCode"), &json!(2)));
    let said = text(&shop.person(&["acts", "shares"]).stdout);
    assert!(said.contains("step known: 1 of 2 (50%)\nevidence holds: 1 of 2 (50%)\n"), "{said}");
}

#[test]
fn an_act_is_shown_from_anywhere_by_its_own_graphs() {
    let shop = Shop::new("anywhere");
    let act = shop.changed("s1");
    let shown = |args: &[&str], at: &Path| {
        let out = shop.command(&[&["acts", "show", &act, "--json"], args].concat()).current_dir(at).output().unwrap();
        let read: Value = serde_json::from_slice(&out.stdout).unwrap();
        read["acts"][0]["evidence"][0]["answers"]["exists"].clone()
    };
    let nowhere = std::env::temp_dir();
    assert_eq!(shown(&[], &nowhere), "yes");
    std::fs::remove_dir_all(shop.dir.join("repo")).unwrap();
    // no graphs to ask: that is not that the clause is gone
    assert_eq!(shown(&[], &nowhere), "unknown");
}

#[test]
fn only_the_person_erases() {
    let shop = Shop::new("erase");
    let act = shop.changed("s1");
    let out = shop.agent("s1", &["acts", "erase", "--all"]);
    assert_eq!((out.status.code(), shop.acts(&[])["acts"].as_array().unwrap().len()), (Some(1), 1));
    // which acts is said, and one way
    assert_eq!(shop.person(&["acts", "erase"]).status.code(), Some(1));
    assert_eq!(shop.person(&["acts", "erase", "--all", "--repository"]).status.code(), Some(1));
    let erased = |args: &[&str]| text(&shop.person(&[&["acts", "erase"], args].concat()).stdout);
    assert_eq!(erased(&["--folder", "../nowhere"]), "0 acts erased\n");
    // a folder in the worktree stands for it
    assert_eq!(erased(&["--folder", "src"]), "1 act erased\n");
    assert_eq!(shop.person(&["acts", "show", &act]).status.code(), Some(2));
    assert_eq!(text(&shop.person(&["acts"]).stdout), "no agent's work is recorded for this repository\n");
}

#[test]
fn an_agent_s_words_move_no_cursor() {
    let shop = Shop::new("plain");
    shop.edit("src/pay.ts", "return 1;", "return 2;");
    shop.told("s1", &["act", "change", "src/pay.ts", "--job", "a\u{1b}[2Jb", "--for", "A\u{7}da"], 0);
    let said = shop.person(&["acts"]).stdout;
    assert!(said.iter().all(|b| *b == b'\n' || *b >= b' '), "{}", text(&said));
}
