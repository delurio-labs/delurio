//! What an agent did, F(desktop.agents.watch) `actsTab`: an act's two ends, whether its evidence holds, what a review
//! passed over and what else rests on a clause, over records written by hand that hold each value an act can have.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};

use delurio_core::{
    check::VERSION,
    cite::{clause::digest, graphs::Graphs},
};
use gpui_kit::{TestAppContext, accesskit::Action};
use serde_json::{Value, json};

use crate::{
    agent_graph::{detail, shop, steps, touches, until, until_looked, worktree},
    agents::{Kept, ago, look_again, options, show},
    support::{Desk, git},
};

const LIST: &str = "ListBox \"What it did\"";
const TILL: &str = "till/flow.yaml";
const CODE: &str = "src/refund.rs";

/// Giving money back in a shop, held to two guards.
const FLOW: &str = "\
schema: delurio-graph/0
kind: flow
id: shop.till
title: Give the money back
context:
  by: { values: [clerk, owner], initial: clerk }
  paid: { values: [true, false], initial: true }
guards:
  mayRefund: \"by == 'owner'\"
  isPaid: \"paid\"
initial: asked
states:
  asked:
    title: Ask for the money back
    by: human
    on:
      REFUND: { guard: mayRefund, target: refunded }
  refunded:
    type: final
    title: The money is back
";

const NEEDS: &str = "\
schema: delurio-graph/0
kind: needs
id: shop.till
needs:
  - id: back-in-a-day
    need: A customer has the money back within a day.
    evidence:
      - state: refunded
";

const SOURCE: &str = "\
fn ask() {}

fn refund(by: &str) -> bool {
    by == \"owner\"
}
";

/// A shop with that flow and the code of it, a commit old, and a record.
async fn till(cx: &mut TestAppContext) -> (Desk, Kept, PathBuf) {
    let pin = format!("delurio: {VERSION}\ngraphs: [.]\n");
    let files = [("delurio.yaml", &*pin), (TILL, FLOW), ("till/needs.yaml", NEEDS), (CODE, SOURCE)];
    let mut desk = Desk::judged(&files, cx).await;
    let kept = Kept::shown_in(&mut desk);
    let shop = desk.path("");
    git(&shop, &["init", "--quiet"]);
    commit(&shop, 60);
    (desk, kept, shop)
}

/// Commits everything, so many minutes ago.
fn commit(folder: &Path, minutes: u64) {
    git(folder, &["add", "."]);
    let at = format!("@{} +0000", ago(minutes) / 1000);
    let ran = Command::new("git")
        .args(["-c", "user.name=a", "-c", "user.email=a@example.com", "commit", "--quiet", "--message", "a"])
        .current_dir(folder)
        .envs([("GIT_COMMITTER_DATE", &at), ("GIT_AUTHOR_DATE", &at)])
        .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .status();
    assert!(ran.expect("git is installed").success());
}

/// Has a file last written so many minutes ago.
fn written(file: &Path, minutes: u64) {
    let file = fs::File::options().write(true).open(file).expect("it is there");
    file.set_modified(SystemTime::now() - Duration::from_secs(minutes * 60)).expect("its time can be set");
}

/// Evidence that is a clause of the flow as it is now.
fn clause(shop: &Path, kind: &str, name: &str, more: Value) -> Value {
    let graphs = Graphs::under(&[shop.to_string_lossy().into_owned()], false);
    let named = graphs.clause("shop.till", kind, name).expect("it can be read").expect("it is there");
    let mut evidence = json!({
        "id": "e", "source": "clause", "clause": { "graph": "shop.till", "kind": kind, "name": name },
        "clauseDigest": digest(&named), "link": "tookFrom", "givenBy": "agent",
    });
    let Value::Object(more) = more else { panic!("what is said of evidence has names") };
    evidence.as_object_mut().expect("it is one").extend(more);
    evidence
}

fn place() -> Value {
    json!([{ "path": CODE, "fromLine": 3, "toLine": 5, "name": "refund" }])
}

/// Goes to what the agent chosen did.
fn show_acts(desk: &mut Desk, count: usize) -> String {
    show(desk);
    let tab = desk.node("Tab", &format!("Acts ({count})"));
    desk.ask(Action::Click, tab);
    until(desk, LIST)
}

/// All of the act shown, once it says this.
#[track_caller]
fn act(desk: &mut Desk, words: &str) -> String {
    let tree = until_looked(desk, words);
    let from = tree.find(LIST).expect("the acts are listed");
    let act = tree[from..].split_once("\n    Heading ").map(|(_, act)| act);
    act.unwrap_or_else(|| panic!("an act is shown:\n{tree}")).to_owned()
}

/// The names of the items of a list.
fn items(desk: &mut Desk, list: &str) -> Vec<String> {
    let tree = desk.tree_of(&format!("List {list:?}"));
    let names = tree.lines().filter_map(|line| line.trim_start().strip_prefix("ListItem \""));
    names.filter_map(|name| name.split('"').next()).map(str::to_owned).collect()
}

/// What was found of a piece of an act's evidence.
fn judge(kept: &Kept, act: &str, evidence: &str, result: &str, by: &str) {
    let found = json!({
        "v": 1, "at": ago(0), "event": "judgement", "act": act, "evidence": evidence, "result": result, "judgedBy": by,
    });
    kept.write(&found.to_string());
}

#[gpui_kit::test]
async fn an_act_has_its_piece_of_code_and_its_clause_side_by_side(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = till(cx).await;
    written(&shop.join(CODE), 30);
    let evidence = [clause(&shop, "guard", "mayRefund", json!({}))];
    kept.act(
        "a",
        &shop,
        9,
        json!({ "places": place(), "evidence": evidence, "touches": touches("shop.till", &["asked"]) }),
    );
    show_acts(&mut desk, 1);
    let act = act(&mut desk, "Show Ask for the money back in the graph");
    insta::assert_snapshot!("an_act_with_both_ends", act);
}

#[gpui_kit::test]
async fn a_piece_written_since_is_found_by_its_name_or_said_to_be_gone(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = till(cx).await;
    let code = shop.join(CODE);
    kept.act("a", &shop, 9, json!({ "places": place() }));
    fs::write(&code, SOURCE.replace("fn ask() {}\n", "fn ask() {}\n\nfn tell() {}\n")).expect("it is there");
    show_acts(&mut desk, 1);
    let since = act(&mut desk, "The file was written after this. Here is refund as it is now.");
    assert!(since.contains("fn refund(by: &str) -> bool {\\n    by == \\\"owner\\\"\\n}"), "{since}");
    assert!(!since.contains("fn tell"), "its old lines are others by now: {since}");

    let gone = "This can no longer be shown: shop is gone, or the piece has changed since.";
    fs::write(&code, "fn ask() {}\n").expect("it is there");
    assert!(!act(&mut desk, gone).contains("fn ask"));
    fs::remove_file(&code).expect("it is there");
    act(&mut desk, gone);
}

#[gpui_kit::test]
async fn no_file_outside_the_worktree_is_read(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = till(cx).await;
    let secret = kept.dir.path().join("secret");
    fs::write(&secret, "the key of the till\n").expect("it can be written");
    written(&secret, 30);
    #[cfg(unix)]
    std::os::unix::fs::symlink(&secret, shop.join("src/link")).expect("it can be made");
    let up = format!("../{}/secret", kept.dir.path().file_name().expect("it has a name").display());
    for (id, path) in [("a", secret.to_str().expect("a path in Unicode")), ("b", &up), ("c", "src/link")] {
        kept.act(id, &shop, 9, json!({ "session": "a", "places": [{ "path": path, "fromLine": 1 }] }));
    }
    show_acts(&mut desk, 3);
    until_looked(&mut desk, "This can no longer be shown");
    for at in 0..3 {
        let (rows, _) = options(&mut desk, LIST);
        assert_eq!(rows.len(), 3);
        desk.press(if at == 0 { "f6 f6 f6" } else { "down enter" });
        let tree = until_looked(&mut desk, "This can no longer be shown");
        assert!(!tree.contains("the key of the till"), "{tree}");
    }
}

#[gpui_kit::test]
async fn once_the_worktree_is_gone_its_clauses_are_read_here(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = till(cx).await;
    let fix = worktree(&kept, &shop);
    let evidence = [clause(&shop, "guard", "mayRefund", json!({}))];
    kept.act("a", &fix, 9, json!({ "places": place(), "evidence": evidence }));
    fs::remove_dir_all(&fix).expect("it is there");
    show_acts(&mut desk, 1);
    let act = act(&mut desk, "trees/fix is gone, so the graph is read from this folder.");
    assert!(act.contains("This can no longer be shown: trees/fix is gone, or the piece has changed since."), "{act}");
    assert!(act.contains("shop.till, guard mayRefund: mayRefund:") && act.contains("What it names exists"), "{act}");
}

#[gpui_kit::test]
async fn a_graph_s_edit_rests_on_a_word_a_need_or_the_app(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = till(cx).await;
    let word = json!({ "text": "Only the owner\ngives money back", "by": "Ada", "at": ago(20), "where": "the till" });
    let mut alone = word.clone();
    alone.as_object_mut().expect("it is one").remove("where");
    let given = |rests: Value| {
        let mut evidence = json!({ "id": "e", "link": "tookFrom", "givenBy": "agent" });
        let (all, Value::Object(rests)) = (evidence.as_object_mut().expect("it is one"), rests) else { panic!() };
        all.extend(rests);
        evidence
    };
    let edited = |evidence: Value| {
        let guard = json!([{ "path": TILL, "fromLine": 9, "toLine": 9, "name": "guards/mayRefund" }]);
        let touched = touches("shop.till", &["asked"]);
        json!({ "kind": "editsGraph", "session": "a", "places": guard, "touches": touched, "evidence": [evidence] })
    };
    written(&shop.join(TILL), 30);
    kept.act("1", &shop, 9, edited(given(json!({ "source": "word", "word": word }))));
    kept.act("2", &shop, 8, edited(given(json!({ "source": "word", "word": alone }))));
    kept.act("3", &shop, 7, edited(given(json!({ "source": "app", "app": "The clerk's screen has no button" }))));
    kept.act("4", &shop, 6, edited(clause(&shop, "need", "back-in-a-day", json!({}))));
    show_acts(&mut desk, 4);

    let need = act(&mut desk, "A need of shop.till: A customer has the money back within a day.");
    assert!(need.contains("Heading \"What the change rests on\"") && !need.contains("In the graph"), "{need}");
    assert!(need.contains("mayRefund: \\\"by == 'owner'\\\"") && need.contains("shop.till"), "its lines: {need}");
    assert!(!need.contains("What else rests"), "that is asked of a clause that code rests on: {need}");
    let all = ["What it names exists", "Nobody has checked yet whether it does what it says"];
    assert_eq!(items(&mut desk, "Does the evidence hold?"), all, "{need}");

    desk.press("f6 f6 f6 down enter");
    act(&mut desk, "The app as it is today: The clerk's screen has no button");
    assert_eq!(items(&mut desk, "Does the evidence hold?"), all[1..]);
    desk.press("down enter");
    let words = act(&mut desk, "“Only the owner\\ngives money back” Ada, today, ");
    assert!(!words.contains("the till\""), "{words}");
    desk.press("down enter");
    act(&mut desk, ", the till\"");
}

#[gpui_kit::test]
async fn each_question_about_the_evidence_is_answered_in_words(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = till(cx).await;
    let may = |more: Value| clause(&shop, "guard", "mayRefund", more);
    let other = |more: Value| {
        let mut evidence = may(more);
        evidence["clauseDigest"] = "0123456789ab".into();
        evidence
    };
    let gone = json!({ "clause": { "graph": "shop.till", "kind": "guard", "name": "mayGive" } });
    let unread = json!({ "clause": { "graph": "shop.broken", "kind": "guard", "name": "mayGive" } });
    fs::create_dir(shop.join("broken")).expect("a folder in it");
    fs::write(shop.join("broken/flow.yaml"), "id: shop.broken\nkind: flow\nguards: {\n").expect("it can be written");

    let (there, read, same) = ("What it names exists", "The agent read it first", "It has not changed since");
    let unchecked = "Nobody has checked yet whether it does what it says";
    let unshown = "Nothing shows that the agent read it first";
    let cases = [
        (may(json!({})), None, [there, unshown, same, unchecked]),
        (
            may(json!({ "readId": "r" })),
            Some(("agrees", "check")),
            [there, read, same, "A check found that it does what the clause says"],
        ),
        (
            may(json!({})),
            Some(("agrees", "replay")),
            [there, unshown, same, "A replay found that it does what the clause says"],
        ),
        (
            may(json!({})),
            Some(("agrees", "agent")),
            [there, unshown, same, "Another agent found that it does what the clause says"],
        ),
        (may(json!({})), Some(("differs", "agent")), [there, unshown, same, "It does not do what the clause says"]),
        (may(json!({})), Some(("graphSilent", "agent")), [there, unshown, same, "The graph says nothing about this"]),
        (other(json!({})), None, [there, unshown, "The clause changed after this", unchecked]),
        (
            may(gone),
            None,
            ["What it names no longer exists", unshown, "It isn't known whether it has changed since", unchecked],
        ),
        (
            may(unread),
            None,
            [
                "Its graph can't be read, so it isn't known whether it exists",
                unshown,
                "It isn't known whether it has changed since",
                unchecked,
            ],
        ),
    ];
    let count = cases.len();
    for (at, (mut evidence, judged, _)) in cases.clone().into_iter().enumerate() {
        evidence["id"] = format!("{at}.e").into();
        let minutes = 20 - u64::try_from(at).expect("there are few");
        kept.act(&at.to_string(), &shop, minutes, json!({ "session": "a", "kind": if at % 2 == 0 { "changesCode" } else { "tests" }, "evidence": [evidence] }));
        if let Some((result, by)) = judged {
            judge(&kept, &at.to_string(), &format!("{at}.e"), result, by);
        }
    }
    show_acts(&mut desk, count);
    desk.press("f6 f6 f6");
    // the last one written is the newest, and the first in the list
    for (at, (_, _, answers)) in cases.iter().enumerate().rev() {
        if at + 1 < count {
            desk.press("down enter");
        }
        let said = desk.when(
            |desk| {
                let is_there = desk.tree().contains("List \"Does the evidence hold?\"");
                if is_there { items(desk, "Does the evidence hold?") } else { Vec::new() }
            },
            |said| said == answers,
        );
        assert_eq!(said.len(), 4);
    }
    let (rows, _) = options(&mut desk, LIST);
    let verdicts: Vec<_> = rows.iter().rev().filter_map(|row| row.rsplit(". ").next()).collect();
    let (stale, holds) = ("Evidence is stale", "Evidence holds");
    let unknown = "Its graph can't be read, so it isn't known whether the evidence holds";
    let (differs, silent) = ("Does not do what the graph says", "The graph says nothing about it");
    assert_eq!(verdicts, ["Not checked yet", holds, holds, holds, differs, silent, stale, stale, unknown]);
}

#[gpui_kit::test]
async fn a_clause_that_changed_says_when_as_the_history_has_it(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = till(cx).await;
    let evidence = [clause(&shop, "guard", "mayRefund", json!({}))];
    kept.act("a", &shop, 50, json!({ "evidence": evidence }));
    show_acts(&mut desk, 1);
    act(&mut desk, "It has not changed since");

    let flow = shop.join(TILL);
    fs::write(&flow, FLOW.replace("by == 'owner'", "by == 'owner' and paid")).expect("it is there");
    // in no commit yet, nothing tells when
    act(&mut desk, "ListItem \"The clause changed after this\"");
    assert!(options(&mut desk, LIST).0[0].ends_with("Evidence is stale"));
    // one that touched another part of the file is not it
    let changed = fs::read_to_string(&flow).expect("it is there");
    fs::write(&flow, FLOW.replace("The money is back", "It is back")).expect("it is there");
    commit(&shop, 40);
    fs::write(&flow, changed).expect("it is there");
    commit(&shop, 30);
    let said = act(&mut desk, "ListItem \"The clause changed after this, ");
    let minutes_of = |minutes: u64| {
        let at = jiff::Timestamp::from_millisecond(ago(minutes).cast_signed()).expect("it is a moment");
        at.to_zoned_datetime(jiff::tz::TimeZone::system()).strftime("%H:%M").to_string()
    };
    assert!([30, 31].iter().any(|minutes| said.contains(&format!("{}\"", minutes_of(*minutes)))), "{said}");
}

#[gpui_kit::test]
async fn a_clause_met_before_it_was_in_a_commit_changed_only_after_that(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = till(cx).await;
    let flow = shop.join(TILL);
    let met = FLOW.replace("by == 'owner'", "by == 'owner' and paid");
    fs::write(&flow, &met).expect("it is there");
    let evidence = [clause(&shop, "guard", "mayRefund", json!({}))];
    kept.act("a", &shop, 50, json!({ "evidence": evidence }));
    commit(&shop, 40);
    fs::write(&flow, FLOW.replace("by == 'owner'", "by == 'clerk'")).expect("it is there");
    show_acts(&mut desk, 1);
    // the commit that brought what the act met is no change of it
    act(&mut desk, "ListItem \"The clause changed after this\"");
    commit(&shop, 30);
    fs::write(shop.join("till/notes.txt"), "").expect("its folder is there");
    fs::write(&flow, FLOW.replace("by == 'owner'", "by == 'clerk' or paid")).expect("it is there");
    act(&mut desk, "ListItem \"The clause changed after this, ");
}

#[gpui_kit::test]
async fn a_time_past_every_calendar_is_shown_as_the_last_one(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = till(cx).await;
    kept.act("a", &shop, 9, json!({ "places": place(), "at": u64::MAX }));
    show_acts(&mut desk, 1);
    let (rows, _) = options(&mut desk, LIST);
    assert!(rows[0].contains(" 9999, "), "{rows:?}");
}

#[gpui_kit::test]
async fn the_newest_act_is_picked_again_when_the_acts_are_shown_again(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = till(cx).await;
    kept.act("a", &shop, 9, json!({ "places": place() }));
    show_acts(&mut desk, 1);
    assert_eq!(options(&mut desk, LIST).1, Some(0));
    // to the other tab and back, by the keyboard: the files' own views have one of that name
    desk.press("shift-tab shift-tab");
    while !desk.keyboard().starts_with("Tab \"Acts") {
        desk.press("shift-tab");
    }
    desk.press("left enter right enter");
    desk.when(|desk| options(desk, LIST).1, |picked| *picked == Some(0));
}

#[gpui_kit::test]
async fn a_review_of_several_places_says_which_of_them_it_was_of_none(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = till(cx).await;
    let places = json!([{ "path": CODE, "name": "refund" }, { "path": CODE, "name": "ask" }]);
    let compared = clause(&shop, "guard", "mayRefund", json!({ "link": "comparedWith" }));
    kept.act("a", &shop, 9, json!({ "kind": "reviews", "places": places, "evidence": [compared] }));
    judge(&kept, "a", "e", "differs", "agent");
    show_acts(&mut desk, 1);
    act(&mut desk, "The repository differs from guard mayRefund");
    assert_eq!(items(&mut desk, "What it compared"), ["The repository differs from guard mayRefund"]);
}

#[gpui_kit::test]
async fn an_act_with_no_evidence_or_no_step_says_so_and_what_can_be_done(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = till(cx).await;
    kept.act("a", &shop, 9, json!({ "places": place(), "evidence": [] }));
    show_acts(&mut desk, 1);
    let act =
        act(&mut desk, "Status \"No evidence was given for this. The agent can still give it, propose the change");
    assert!(act.contains("Status \"Its step is unknown.\""), "{act}");
    for none in ["Does the evidence hold?", "In the graph\"", "took its evidence from", "rests on", "Its steps"] {
        assert!(!act.contains(none), "{none}: {act}");
    }
    let (rows, picked) = options(&mut desk, LIST);
    assert!(rows[0].ends_with(": Changed code in src/refund.rs. No evidence"), "{rows:?}");
    assert_eq!(picked, Some(0));
}

#[gpui_kit::test]
async fn a_review_says_what_it_found_of_each_clause_and_what_it_passed_over(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = till(cx).await;
    let compared =
        |id: &str, kind: &str, name: &str| clause(&shop, kind, name, json!({ "id": id, "link": "comparedWith" }));
    let mut changed = compared("e5", "variable", "paid");
    changed["clauseDigest"] = "0123456789ab".into();
    let evidence = [
        compared("e1", "guard", "mayRefund"),
        compared("e2", "step", "asked"),
        compared("e3", "step", "refunded"),
        compared("e4", "variable", "by"),
        changed,
    ];
    let review = json!({ "kind": "reviews", "places": place(), "evidence": evidence, "touches": touches("shop.till", &["asked"]) });
    kept.act("a", &shop, 9, review);
    for (id, result) in [("e1", "agrees"), ("e2", "differs"), ("e3", "graphSilent"), ("e5", "agrees")] {
        judge(&kept, "a", id, result, "agent");
    }
    show_acts(&mut desk, 1);
    let said = act(&mut desk, "It did not look at 1 of the flow's 2 guards: isPaid.");
    let found = [
        "src/refund.rs, refund agrees with guard mayRefund",
        "src/refund.rs, refund differs from step asked",
        "The graph says nothing about src/refund.rs, refund",
        "src/refund.rs, refund was compared with variable by. What came of it isn't recorded",
        "src/refund.rs, refund agrees with variable paid. The clause changed after this",
    ];
    assert_eq!(items(&mut desk, "What it compared"), found);
    assert!(said.contains("compared with") && !said.contains("Does the evidence hold?"), "{said}");

    let both = [compared("e6", "guard", "mayRefund"), compared("e7", "guard", "isPaid")];
    kept.act("b", &shop, 1, json!({ "kind": "reviews", "session": "a", "evidence": both }));
    until_looked(&mut desk, "Acts (2)");
    desk.press("f6 f6 f6 home enter");
    act(&mut desk, "It looked at every one of the flow's 2 guards.");
    assert!(items(&mut desk, "What it compared")[0].starts_with("The repository was compared with guard mayRefund"));
}

#[gpui_kit::test]
async fn what_else_rests_on_the_clause_is_listed_whole(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = till(cx).await;
    let may = || [clause(&shop, "guard", "mayRefund", json!({}))];
    kept.act("a", &shop, 1, json!({ "evidence": may() }));
    show_acts(&mut desk, 1);
    act(&mut desk, "Nothing else rests on this clause.");
    kept.act("r", &shop, 4, json!({ "agent": "Codex", "kind": "reviews", "places": place(), "evidence": may() }));
    kept.act("t", &shop, 3, json!({ "agent": "Codex", "kind": "tests", "evidence": may() }));
    kept.act("n", &shop, 2, json!({ "evidence": [clause(&shop, "guard", "isPaid", json!({}))] }));
    let name = "What else rests on this clause";
    act(&mut desk, &format!("List {name:?}"));
    let others = ["Codex: Replayed the app", "Codex: Compared the repository with a graph, src/refund.rs"];
    assert_eq!(items(&mut desk, name), others);

    for at in 0..120 {
        kept.act(&format!("m{at}"), &shop, 10 + at, json!({ "agent": format!("M{at}"), "evidence": may() }));
    }
    act(&mut desk, "Button \"Show 22 more\"");
    assert_eq!(items(&mut desk, name).len(), 100);
    let more = desk.node("Button", "Show 22 more");
    desk.ask(Action::Click, more);
    let all = items(&mut desk, name);
    assert_eq!((all.len(), all[0].as_str()), (122, "M119: Changed code"));
    assert_eq!(all[120..], others);
    assert!(!desk.tree().contains(" more\""), "{}", desk.tree());
}

#[gpui_kit::test]
async fn a_step_leads_to_its_act_and_the_act_to_its_step(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = shop(cx).await;
    let act_on = |id: &str, minutes: u64, flow: &str, step: &str, kind: &str| {
        kept.act(id, &shop, minutes, json!({ "session": "a", "kind": kind, "touches": touches(flow, &[step]) }));
    };
    act_on("1", 9, "shop.ship", "packing", "reviews");
    act_on("2", 7, "shop.pay", "charging", "changesCode");
    act_on("3", 5, "shop.pay", "charging", "tests");
    act_on("4", 4, "shop.pay", "voided", "tests");
    show(&mut desk);
    steps(&mut desk);
    let charge =
        desk.node("Button", "Charge it, runs on the server. Claude Code changes its code. Claude Code tests it");
    desk.ask(Action::Click, charge);
    // the older of its two acts, by the keyboard
    desk.press("f6 f6 f6 f6 f6 tab tab");
    assert!(desk.keyboard().starts_with("Button \"Open the act: Changed code, "), "{}", desk.keyboard());
    desk.press("enter");
    until(&mut desk, "Show Charge it in the graph");
    assert_eq!(desk.keyboard(), "Heading \"Changed code\"");
    assert_eq!(options(&mut desk, LIST).1, Some(2));

    desk.press("tab");
    assert_eq!(desk.keyboard(), "Button \"Show Charge it in the graph\"");
    desk.press("enter");
    desk.when(Desk::keyboard, |on| on == "Heading \"Charge it\"");
    assert!(detail(&mut desk).contains("Claude Code tests it"), "{}", detail(&mut desk));

    // a step of another graph, and one that is not in the drawing
    for (row, step, there) in [(3, "Pack it", "Heading \"Pack it\""), (0, "voided", "voided. Claude Code tests it")] {
        let tab = desk.node("Tab", "Acts (4)");
        desk.ask(Action::Click, tab);
        until(&mut desk, LIST);
        let (rows, picked) = desk.when(|desk| options(desk, LIST), |(rows, _)| rows.len() == 4);
        assert_eq!(picked, Some(0), "the newest is picked: {rows:?}");
        let row = desk.node("ListBoxOption", &rows[row]);
        desk.ask(Action::Click, row);
        let words = format!("Show {step} in the graph");
        until(&mut desk, &words);
        let button = desk.node("Button", &words);
        desk.ask(Action::Click, button);
        let tree = until(&mut desk, there);
        assert!(tree.contains("<- keyboard"), "{tree}");
    }
    let acts = desk.tree_of("List \"What it did about this step\"");
    assert!(acts.contains("Button \"Open the act: Replayed the app against shop.pay, "), "{acts}");
    let open = acts.lines().find_map(|line| line.trim().strip_prefix("Button \"")?.split('"').next());
    let open = desk.node("Button", open.expect("it has one"));
    desk.ask(Action::Click, open);
    until(&mut desk, "Show voided in the graph");
    assert_eq!(desk.keyboard(), "Heading \"Replayed the app against shop.pay\"");
}

#[gpui_kit::test]
async fn the_act_picked_stays_as_others_come_and_the_tab_as_agents_change(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = till(cx).await;
    kept.act("b", &shop, 30, json!({ "agent": "Codex", "kind": "tests" }));
    kept.act("a1", &shop, 9, json!({ "session": "a", "places": place() }));
    show_acts(&mut desk, 1);
    act(&mut desk, "Changed code in src/refund.rs\"");
    desk.press("f6 f6 f6 f6");
    assert_eq!(desk.keyboard(), "Heading \"Changed code in src/refund.rs\"");
    kept.act("a2", &shop, 1, json!({ "session": "a", "kind": "reviews" }));
    until_looked(&mut desk, "Acts (2)");
    desk.when(|desk| options(desk, LIST), |(rows, picked)| rows.len() == 2 && *picked == Some(1));
    assert_eq!(desk.keyboard(), "Heading \"Changed code in src/refund.rs\"");

    let codex = options(&mut desk, "ListBox \"At work\"").0.pop().expect("both are at work");
    let codex = desk.node("ListBoxOption", &codex);
    desk.ask(Action::Click, codex);
    let tree = until(&mut desk, "Heading \"Replayed the app\"");
    assert!(tree.contains("Heading \"In the running app\"") && tree.contains("Tab \"Acts (1)\""), "{tree}");
    look_again(&mut desk);
    assert_eq!(options(&mut desk, LIST).1, Some(0));
}

#[gpui_kit::test]
async fn several_pieces_of_evidence_are_each_answered_for(cx: &mut TestAppContext) {
    let (mut desk, kept, shop) = till(cx).await;
    let evidence = ["mayRefund", "isPaid"].map(|name| clause(&shop, "guard", name, json!({ "id": name })));
    kept.act("a", &shop, 9, json!({ "evidence": evidence }));
    judge(&kept, "a", "mayRefund", "agrees", "check");
    judge(&kept, "a", "isPaid", "differs", "check");
    show_acts(&mut desk, 1);
    let act = act(&mut desk, "Nothing else rests on guard isPaid.");
    let last = |desk: &mut Desk, of: &str| items(desk, &format!("Does the evidence hold? guard {of}")).pop();
    assert!(last(&mut desk, "mayRefund").is_some_and(|said| said.starts_with("A check found")), "{act}");
    assert_eq!(last(&mut desk, "isPaid").as_deref(), Some("It does not do what the clause says"));
    assert!(options(&mut desk, LIST).0[0].ends_with("Does not do what the graph says"), "the worst says it");
}
