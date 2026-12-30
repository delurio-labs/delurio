use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

use serde_json::Value;
use tempfile::TempDir;

use super::*;
use crate::act::{Place, Who, Word};
use crate::program::Program;
use crate::readings::{Read, ReadHow};

const DAY: u64 = 24 * 60 * 60 * 1000;
const START: Time = Time(1_000 * DAY);

fn record() -> (TempDir, Record) {
    let dir = tempfile::tempdir().unwrap();
    let record = Record::in_folder(dir.path().join("delurio"));
    (dir, record)
}

fn later(days: u64) -> Time {
    Time(START.0 + days * DAY)
}

fn checkout(folder: &str) -> Checkout {
    Checkout { folder: folder.into(), git_common_dir: Some("/shop/.git".into()), commit: None }
}

fn new(session: &str, kind: Kind) -> NewAct {
    NewAct {
        who: Who { agent: "Agent".into(), session: session.into(), ..Who::default() },
        kind,
        checkout: checkout("/shop"),
        places: vec![Place {
            path: "src/pay.ts".into(),
            from_line: Some(3),
            to_line: Some(9),
            name: Some("pay".into()),
        }],
        touches: Vec::new(),
        citations: Vec::new(),
    }
}

fn clause(kind: &str) -> NewEvidence {
    let clause = Clause { graph: "shop.pay".into(), kind: kind.into(), name: "mayPay".into() };
    NewEvidence {
        rests: Rests::Clause { clause, clause_digest: "ab12".into(), graph_commit: None },
        link: Link::TookFrom,
    }
}

fn word(text: &str) -> NewEvidence {
    let word = Word { text: text.into(), by: "Ada".into(), at: START, place: None };
    NewEvidence { rests: Rests::Word { word }, link: Link::TookFrom }
}

fn touch(flow: &str, step: Option<&str>, how: How) -> Touch {
    Touch { flow: flow.into(), step: step.map(Into::into), how }
}

fn one_step() -> Vec<(String, String)> {
    vec![("shop.pay".into(), "paying".into())]
}

fn only(record: &Record) -> Act {
    let reader = record.read().unwrap();
    let [act] = reader.acts().all() else { panic!("not one act: {:?}", reader.acts()) };
    act.clone()
}

fn add_raw(record: &Record, text: &str) {
    use std::io::Write;
    std::fs::OpenOptions::new().append(true).open(record.file()).unwrap().write_all(text.as_bytes()).unwrap();
}

#[test]
fn an_act_is_read_as_it_was_told() {
    let (_dir, r) = record();
    let mut told = new("s", Kind::ChangesCode);
    told.touches = vec![touch("shop.pay", Some("paying"), How::Citation)];
    told.citations = vec![clause("guard")];
    let act = r.act_at(told, START).unwrap();
    assert_eq!(only(&r), act);
    let given = r.give_at(&act.id, "s", clause("step"), one_step(), later(1)).unwrap();
    r.judge(&given.id, Found::Differs, Judge::Agent, Some("another")).unwrap();
    r.judge(&given.id, Found::Agrees, Judge::Replay, None).unwrap();
    r.end_at(&act.id, "s", later(2)).unwrap();
    let act = only(&r);
    assert_eq!(act.evidence.iter().map(|e| e.given_by).collect::<Vec<_>>(), [GivenBy::Citation, GivenBy::Agent]);
    assert_eq!(act.evidence[0].judgement, None);
    let last = act.evidence[1].judgement.as_ref().unwrap();
    assert_eq!((last.result, last.judged_by), (Found::Agrees, Judge::Replay));
    assert_eq!(act.ended.unwrap().at, later(2));
}

#[test]
fn the_record_is_only_added_to() {
    let (_dir, r) = record();
    let mut before = Vec::new();
    let mut is_added_to = || {
        let now = std::fs::read(r.file()).unwrap();
        assert!(now.starts_with(&before) && now.len() > before.len());
        before = now;
    };
    let act = r.act(new("s", Kind::ChangesCode)).unwrap();
    is_added_to();
    let given = r.give(&act.id, "s", clause("guard"), one_step()).unwrap();
    is_added_to();
    r.judge(&given.id, Found::Agrees, Judge::Check, None).unwrap();
    is_added_to();
    r.end(&act.id, "s").unwrap();
    is_added_to();
}

/// every key the record can hold, so that a new one is looked at: none is for a file's text, a diff, a command, a
/// conversation or an environment value (D:act-keeps-no-content)
#[test]
fn an_act_has_no_place_for_content() {
    fn keys(value: &Value, into: &mut BTreeSet<String>) {
        match value {
            Value::Object(fields) => {
                for (key, value) in fields {
                    into.insert(key.clone());
                    keys(value, into);
                }
            }
            Value::Array(items) => items.iter().for_each(|item| keys(item, into)),
            _ => {}
        }
    }
    let (_dir, r) = record();
    let full = |kind| {
        let mut act = new("s", kind);
        let some = || Some("x".to_string());
        act.who = Who {
            agent: "Agent".into(),
            session: "s".into(),
            parent_session: some(),
            on_behalf_of: some(),
            job: some(),
            why: some(),
            program: Program::of(std::process::id()),
        };
        act.checkout.commit = some();
        act
    };
    let read = Read {
        clause: Clause { graph: "shop.pay".into(), kind: "guard".into(), name: "mayPay".into() },
        digest: "ab12".into(),
    };
    r.readings().keep_at("s", ReadHow::Asked, &[read], START).unwrap();
    let mut code = full(Kind::ChangesCode);
    code.touches = vec![touch("shop.pay", None, How::Affected)];
    let code = r.act(code).unwrap();
    let mut guard = clause("guard");
    let Rests::Clause { graph_commit, .. } = &mut guard.rests else { unreachable!() };
    *graph_commit = Some("c".into());
    let given = r.give(&code.id, "s", guard, one_step()).unwrap();
    r.judge(&given.id, Found::Agrees, Judge::Agent, Some("other")).unwrap();
    let graph = r.act(full(Kind::EditsGraph)).unwrap();
    let mut said = word("yes");
    let Rests::Word { word } = &mut said.rests else { unreachable!() };
    word.place = Some("an issue".into());
    r.give(&graph.id, "s", said, Vec::new()).unwrap();
    r.give(
        &graph.id,
        "s",
        NewEvidence { rests: Rests::App { app: "it pays".into() }, link: Link::TookFrom },
        Vec::new(),
    )
    .unwrap();
    r.end(&graph.id, "s").unwrap();

    let mut held = BTreeSet::new();
    for line in std::fs::read_to_string(r.file()).unwrap().lines() {
        keys(&serde_json::from_str(line).unwrap(), &mut held);
    }
    let mut known: BTreeSet<String> =
        "v at event act id due agent session parentSession onBehalfOf job why kind repository
        gitCommonDir commit places path fromLine toLine name touches flow step how evidence source clause graph
        clauseDigest graphCommit word text by where app link givenBy readId result judgedBy judgedInSession"
            .split_whitespace()
            .map(str::to_string)
            .collect();
    if Program::of(std::process::id()).is_some() {
        known.extend(["program", "pid", "start"].map(str::to_string));
        if cfg!(target_os = "linux") {
            known.extend(["boot", "space"].map(str::to_string));
        }
    }
    assert_eq!(held, known);
}

#[test]
fn a_step_is_never_told_without_what_led_to_it() {
    let (_dir, r) = record();
    let wrong = [
        ("a known step of affected", Kind::ChangesCode, touch("f", Some("a"), How::Affected)),
        ("an unknown step of edited lines", Kind::EditsGraph, touch("f", None, How::EditedLines)),
        ("lines of a graph in code", Kind::ChangesCode, touch("f", Some("a"), How::EditedLines)),
        ("evidence nobody gave yet", Kind::ChangesCode, touch("f", Some("a"), How::Evidence)),
        ("a scenario in a review", Kind::Reviews, touch("f", Some("a"), How::Scenario)),
    ];
    for (case, kind, touch) in wrong {
        let mut act = new("s", kind);
        act.touches = vec![touch];
        assert!(matches!(r.act(act), Err(NotKept::NotSoTold(_))), "{case}");
    }
    let act = r.act(new("s", Kind::ChangesCode)).unwrap();
    assert_eq!(act.touches, []);
    assert!(!only(&r).step_is_known());
    // a cited flow, or a part of one that leads to no step, is a graph that is known
    let mut whole = new("s", Kind::ChangesCode);
    whole.touches = vec![touch("f", None, How::Citation)];
    assert!(!r.act(whole).unwrap().step_is_known());
}

#[test]
fn evidence_tells_an_unknown_step_and_adds_none_to_a_known_one() {
    let (_dir, r) = record();
    let mut act = new("s", Kind::ChangesCode);
    act.touches = vec![touch("shop.pay", None, How::Affected), touch("shop.refund", None, How::Affected)];
    let act = r.act(act).unwrap();
    r.give(&act.id, "s", clause("invariant"), Vec::new()).unwrap();
    assert!(!only(&r).step_is_known());
    r.give(&act.id, "s", clause("guard"), one_step()).unwrap();
    r.give(&act.id, "s", clause("step"), vec![("shop.pay".into(), "paid".into())]).unwrap();
    let told = [touch("shop.refund", None, How::Affected), touch("shop.pay", Some("paying"), How::Evidence)];
    assert_eq!(only(&r).touches, told);

    // a word leads to no step, whatever the caller says
    let graph = r.act(new("s", Kind::EditsGraph)).unwrap();
    r.give(&graph.id, "s", word("yes"), one_step()).unwrap();
    assert_eq!(r.read().unwrap().acts().get(&graph.id).unwrap().touches, []);
}

#[test]
fn a_review_is_about_each_clause_it_compares_and_a_test_about_each_step_it_walks() {
    let (_dir, r) = record();
    let review = r.act(new("s", Kind::Reviews)).unwrap();
    for step in ["paying", "paid"] {
        let compared = NewEvidence { link: Link::ComparedWith, ..clause("step") };
        r.give(&review.id, "s", compared, vec![("shop.pay".into(), step.into())]).unwrap();
    }
    let test = r.act(new("s", Kind::Tests)).unwrap();
    r.steps(&test.id, "s", vec![touch("shop.pay", Some("paying"), How::Scenario)]).unwrap();
    assert!(matches!(
        r.steps(&test.id, "s", vec![touch("shop.pay", Some("paid"), How::Comparison)]),
        Err(NotKept::NotSoTold(_))
    ));
    let reader = r.read().unwrap();
    let steps =
        |id: &str| reader.acts().get(id).unwrap().touches.iter().map(|t| t.step.clone().unwrap()).collect::<Vec<_>>();
    assert_eq!(steps(&review.id), ["paying", "paid"]);
    assert_eq!(steps(&test.id), ["paying"]);
}

#[test]
fn a_graph_edit_rests_outside_the_graph_and_other_acts_on_it() {
    let (_dir, r) = record();
    let graph = r.act(new("s", Kind::EditsGraph)).unwrap().id;
    let code = r.act(new("s", Kind::ChangesCode)).unwrap().id;
    let give = |act: &str, new| r.give(act, "s", new, Vec::new());
    assert!(matches!(give(&graph, clause("guard")), Err(NotKept::WrongSide(Kind::EditsGraph))));
    assert!(matches!(give(&code, word("yes")), Err(NotKept::WrongSide(Kind::ChangesCode))));
    give(&graph, clause("need")).unwrap();
    give(&graph, word("yes")).unwrap();
    give(&code, clause("need")).unwrap();
}

#[test]
fn an_act_is_added_to_by_its_own_session_until_it_ends() {
    let (_dir, r) = record();
    let act = r.act(new("s", Kind::ChangesCode)).unwrap().id;
    assert!(matches!(r.give(&act, "other", clause("guard"), Vec::new()), Err(NotKept::NotItsAct(_))));
    assert!(matches!(r.end(&act, "other"), Err(NotKept::NotItsAct(_))));
    assert!(matches!(r.end("a0", "s"), Err(NotKept::NoSuchAct(_))));
    let given = r.give(&act, "s", clause("guard"), Vec::new()).unwrap();
    r.end(&act, "s").unwrap();
    assert!(matches!(r.give(&act, "s", clause("guard"), Vec::new()), Err(NotKept::HasEnded(_))));
    r.judge(&given.id, Found::Agrees, Judge::Agent, Some("other")).unwrap();
}

#[test]
fn a_change_is_not_judged_by_its_own_session() {
    let (_dir, r) = record();
    let code = r.act(new("s", Kind::ChangesCode)).unwrap().id;
    let given = r.give(&code, "s", clause("guard"), Vec::new()).unwrap().id;
    let judge = |evidence: &str, by, session| r.judge(evidence, Found::Agrees, by, session);
    assert!(matches!(judge(&given, Judge::Agent, Some("s")), Err(NotKept::ItsOwnChange)));
    assert!(matches!(judge(&given, Judge::Agent, None), Err(NotKept::ItsOwnChange)));
    judge(&given, Judge::Replay, Some("s")).unwrap();
    for none in ["", "a0.1", &format!("{code}.2")] {
        assert!(matches!(judge(none, Judge::Check, None), Err(NotKept::NoSuchEvidence(_))), "{none}");
    }
    let review = r.act(new("s", Kind::Reviews)).unwrap().id;
    let compared = r.give(&review, "s", clause("guard"), Vec::new()).unwrap().id;
    judge(&compared, Judge::Agent, Some("s")).unwrap();
}

#[test]
fn evidence_names_the_reading_its_session_made_before_the_act() {
    let (_dir, r) = record();
    let guard = Clause { graph: "shop.pay".into(), kind: "guard".into(), name: "mayPay".into() };
    let read = |session: &str, at| {
        let read = Read { clause: guard.clone(), digest: "ab12".into() };
        r.readings().keep_at(session, ReadHow::Asked, &[read], at).unwrap();
    };
    read("other", START);
    let late = r.act_at(new("s", Kind::ChangesCode), later(1)).unwrap().id;
    read("s", later(2));
    assert_eq!(r.give_at(&late, "s", clause("guard"), Vec::new(), later(3)).unwrap().read_id, None);
    let mut after = new("s", Kind::ChangesCode);
    after.citations = vec![clause("guard")];
    let after = r.act_at(after, later(3)).unwrap();
    assert_eq!(after.evidence[0].read_id, r.readings().all().unwrap().last().map(|r| r.id.clone()));
}

#[test]
fn what_the_agent_says_is_kept_in_a_line_and_what_a_person_said_whole() {
    let (_dir, r) = record();
    let mut act = new("s", Kind::EditsGraph);
    act.who.job = Some(format!("fix\n  the {}", "ü".repeat(300)));
    let act = r.act(act).unwrap();
    let job = act.who.job.unwrap();
    assert!(job.starts_with("fix the ü") && job.ends_with('…') && job.chars().count() == 200, "{job}");
    let said = "ü".repeat(2000);
    r.give(&act.id, "s", word(&said), Vec::new()).unwrap();
    assert!(matches!(r.give(&act.id, "s", word(&(said + "ü")), Vec::new()), Err(NotKept::TooLong { most: 2000, .. })));
}

#[test]
fn sessions_that_write_at_once_lose_nothing() {
    let (_dir, r) = record();
    std::thread::scope(|scope| {
        for session in 0..8 {
            let r = r.clone();
            scope.spawn(move || {
                let session = format!("s-{session}");
                for _ in 0..25 {
                    let act = r.act(new(&session, Kind::ChangesCode)).unwrap();
                    r.give(&act.id, &session, clause("guard"), Vec::new()).unwrap();
                    r.end(&act.id, &session).unwrap();
                }
            });
        }
        let mut reader = r.read().unwrap();
        while reader.acts().all().iter().filter(|act| act.ended.is_some()).count() < 200 {
            reader.refresh().unwrap();
            assert_eq!((reader.acts().broken(), reader.acts().newer()), (0, 0));
        }
    });
    let reader = r.read().unwrap();
    assert!(reader.acts().all().iter().all(|act| act.evidence.len() == 1 && act.ended.is_some()));
}

#[test]
fn a_line_cut_in_half_spoils_only_itself() {
    let (_dir, r) = record();
    r.act_at(new("s", Kind::ChangesCode), START).unwrap();
    let mut reader = r.read().unwrap();
    add_raw(&r, r#"{"v":1,"at":1,"event":"act","act":"a1","#);
    // it may still be being written
    assert!(!reader.refresh().unwrap());
    assert_eq!(reader.acts().broken(), 0);
    let next = r.act_at(new("s", Kind::ChangesCode), START).unwrap();
    assert!(reader.refresh().unwrap());
    assert_eq!((reader.acts().all().len(), reader.acts().broken()), (2, 1));
    assert_eq!(reader.acts().get(&next.id), Some(&next));
}

#[test]
fn a_whole_line_without_its_end_is_not_lost() {
    let (_dir, r) = record();
    let act = r.act(new("s", Kind::ChangesCode)).unwrap();
    let bytes = std::fs::read(r.file()).unwrap();
    std::fs::write(r.file(), &bytes[..bytes.len() - 1]).unwrap();
    r.end(&act.id, "s").unwrap();
    assert!(only(&r).ended.is_some());
}

#[test]
fn a_newer_line_is_counted_and_left_and_erased_with_its_act() {
    let (_dir, r) = record();
    let act = r.act_at(new("s", Kind::ChangesCode), START).unwrap().id;
    let newer = format!(r#"{{"v":2,"at":1,"event":"mood","act":"{act}","mood":"fine"}}"#);
    let theirs = r#"{"v":2,"at":1,"event":"act","act":"b1","repository":"/other","kind":"dreams"}"#;
    add_raw(&r, &format!("{newer}\n{theirs}\n"));
    let reader = r.read().unwrap();
    assert_eq!((reader.acts().all().len(), reader.acts().newer()), (1, 2));
    r.end_at(&act, "s", START).unwrap();
    // a write 90 days later erases the act, and what the newer release said of it
    r.act_at(new("later", Kind::ChangesCode), later(90)).unwrap();
    let text = std::fs::read_to_string(r.file()).unwrap();
    assert!(!text.contains(&act) && text.contains(theirs), "{text}");
    r.erase(&Erase::Folder("/other".into())).unwrap();
    assert!(!std::fs::read_to_string(r.file()).unwrap().contains("dreams"));
}

#[test]
fn a_field_that_was_added_is_passed_over() {
    let (_dir, r) = record();
    r.act(new("s", Kind::ChangesCode)).unwrap();
    let text = std::fs::read_to_string(r.file()).unwrap().replace(r#""event":"act""#, r#""event":"act","mood":"fine""#);
    std::fs::write(r.file(), text).unwrap();
    assert_eq!(only(&r).who.session, "s");
}

#[test]
fn an_act_is_erased_90_days_after_it_ended() {
    let (_dir, r) = record();
    let ids = |r: &Record| r.read().unwrap().acts().all().iter().map(|act| act.id.clone()).collect::<Vec<_>>();
    let goes_on = r.act_at(new("s", Kind::ChangesCode), START).unwrap().id;
    let ended = r.act_at(new("s", Kind::ChangesCode), START).unwrap().id;
    r.end_at(&ended, "s", later(5)).unwrap();
    let last = r.act_at(new("s", Kind::ChangesCode), Time(later(95).0 - 1)).unwrap().id;
    assert_eq!(ids(&r), [goes_on.as_str(), &ended, &last]);
    let next = r.act_at(new("s", Kind::ChangesCode), later(95)).unwrap().id;
    assert_eq!(ids(&r), [goes_on, last, next]);
}

#[test]
fn a_reader_follows_an_erasing() {
    let (_dir, r) = record();
    let act = r.act_at(new("s", Kind::ChangesCode), START).unwrap().id;
    r.end_at(&act, "s", START).unwrap();
    let mut reader = r.read().unwrap();
    for _ in 0..3 {
        r.act_at(new("s", Kind::ChangesCode), later(91)).unwrap();
    }
    assert!(reader.refresh().unwrap());
    assert_eq!((reader.acts().all().len(), reader.acts().get(&act)), (3, None));
    assert!(!reader.refresh().unwrap());
    r.erase(&Erase::All).unwrap();
    assert!(reader.refresh().unwrap());
    assert_eq!(reader.acts().all(), []);
}

#[test]
fn the_person_erases_a_folder_or_everything() {
    let (_dir, r) = record();
    let read = |session: &str, name: &str| {
        let digest = if name == "mayPay" { "ab12" } else { "cd34" };
        let clause = Clause { graph: "shop.pay".into(), kind: "guard".into(), name: name.into() };
        r.readings().keep_at(session, ReadHow::Asked, &[Read { clause, digest: digest.into() }], START).unwrap();
    };
    let act = |session: &str, folder: &str| {
        let mut act = new(session, Kind::ChangesCode);
        act.checkout = checkout(folder);
        r.act_at(act, later(1)).unwrap().id
    };
    read("gone", "mayPay");
    read("both", "mayPay");
    read("both", "mayRefund");
    read("stays", "mayPay");
    act("gone", "/shop-b");
    act("both", "/shop-b");
    let left = act("both", "/shop-c");
    r.give_at(&left, "both", clause("guard"), Vec::new(), later(1)).unwrap();
    assert_eq!(r.erase(&Erase::Folder("/shop-b".into())).unwrap(), 2);
    assert_eq!(only(&r).id, left);
    // of a session with an act left, only the reading that act rests on
    let readings: Vec<_> = r.readings().all().unwrap().into_iter().map(|r| (r.session, r.clause.name)).collect();
    assert_eq!(readings, [("both".into(), "mayPay".into()), ("stays".into(), "mayPay".into())]);
    assert_eq!(r.erase(&Erase::Repository(checkout("/shop"))).unwrap(), 1);
    act("both", "/shop-c");
    assert_eq!(r.erase(&Erase::All).unwrap(), 1);
    assert!(!r.file().exists());
    assert_eq!(r.readings().all().unwrap(), []);
    // there is nothing left to erase, and that is no failure
    assert_eq!(r.erase(&Erase::All).unwrap(), 0);
}

#[test]
fn an_act_whose_session_is_over_is_ended_by_delurio() {
    let (_dir, r) = record();
    let silent = r.act_at(new("silent", Kind::ChangesCode), START).unwrap().id;
    r.act_at(new("speaks", Kind::ChangesCode), START).unwrap();
    r.act_at(new("speaks", Kind::ChangesCode), later(1)).unwrap();
    assert_eq!(r.end_abandoned_at(later(1)).unwrap(), 0);
    assert_eq!(r.end_abandoned_at(Time(later(1).0 + 1)).unwrap(), 1);
    let ended = r.read().unwrap().acts().get(&silent).unwrap().ended.unwrap();
    assert_eq!((ended.at, ended.by), (Time(later(1).0 + 1), EndedBy::Delurio));
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn an_act_goes_on_as_long_as_its_program_runs() {
    let (_dir, r) = record();
    let mut program = Command::new("sleep").arg("60").spawn().unwrap();
    let mut act = new("s", Kind::ChangesCode);
    act.who.program = Program::of(program.id());
    assert!(act.who.program.is_some());
    r.act_at(act, START).unwrap();
    assert_eq!(r.end_abandoned_at(later(30)).unwrap(), 0);
    program.kill().unwrap();
    program.wait().unwrap();
    assert_eq!(r.end_abandoned_at(START).unwrap(), 1);
}

#[cfg(unix)]
#[test]
fn the_record_is_its_person_s_alone() {
    use std::os::unix::fs::PermissionsExt;
    let (_dir, r) = record();
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let open = |p: &Path, mode| std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)).unwrap();
    let act = r.act_at(new("s", Kind::ChangesCode), START).unwrap().id;
    assert_eq!((mode(&r.folder), mode(&r.file()), mode(&r.folder.join(LOCK))), (0o700, 0o600, 0o600));
    // a copy that came back open to others is closed again
    open(&r.folder, 0o755);
    open(&r.file(), 0o644);
    r.end_at(&act, "s", START).unwrap();
    assert_eq!((mode(&r.folder), mode(&r.file())), (0o700, 0o600));
    r.act_at(new("s", Kind::ChangesCode), later(91)).unwrap();
    assert_eq!(mode(&r.file()), 0o600);
}

#[test]
fn a_record_that_cannot_be_written_says_where_it_is() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("delurio"), "a file where the folder should be").unwrap();
    let r = Record::in_folder(dir.path().join("delurio"));
    let why = r.act(new("s", Kind::ChangesCode)).unwrap_err();
    assert!(matches!(&why, NotKept::Unwritable { path, .. } if *path == r.file()), "{why}");
}

#[test]
fn a_record_that_cannot_be_read_is_not_an_empty_one() {
    let (_dir, r) = record();
    assert_eq!(r.read().unwrap().acts().all(), []);
    std::fs::create_dir_all(r.file()).unwrap();
    assert!(r.read().is_err());
}

#[test]
fn a_writer_that_stopped_holds_up_nobody_for_long() {
    let (_dir, r) = record();
    r.act(new("s", Kind::ChangesCode)).unwrap();
    let _held = r.hold().unwrap();
    let NotKept::Unwritable { source, .. } = r.act(new("s", Kind::ChangesCode)).unwrap_err() else { panic!() };
    assert_eq!(source.kind(), io::ErrorKind::TimedOut);
}

/// the file may not grow past a size, as on a full disk: the system writes a part of the line and then refuses
#[cfg(unix)]
#[test]
fn a_full_disk_leaves_the_record_as_it_was() {
    const FOLDER: &str = "DELURIO_TEST_FULL_DISK";
    if let Some(folder) = std::env::var_os(FOLDER) {
        // the child, under the limit
        let r = Record::in_folder(folder.into());
        let before = std::fs::read(r.file()).unwrap();
        let mut act = new("s", Kind::ChangesCode);
        act.places = vec![act.places[0].clone(); 200];
        assert!(matches!(r.act(act), Err(NotKept::Unwritable { .. })));
        assert_eq!(std::fs::read(r.file()).unwrap(), before);
        r.act(new("s", Kind::ChangesCode)).unwrap();
        return;
    }
    let (_dir, r) = record();
    r.act(new("s", Kind::ChangesCode)).unwrap();
    let this = "record::tests::a_full_disk_leaves_the_record_as_it_was";
    let child = Command::new("sh")
        .args(["-c", r#"trap '' XFSZ; ulimit -f 8; exec "$0" --exact "$1""#])
        .arg(std::env::current_exe().unwrap())
        .arg(this)
        .env(FOLDER, &r.folder)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&child.stdout);
    assert!(child.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&child.stderr));
    assert_eq!(r.read().unwrap().acts().all().len(), 2);
}

fn git(folder: &Path, args: &[&str]) {
    let who = ["-c", "user.name=Ada", "-c", "user.email=ada@example.com", "-c", "commit.gpgsign=false"];
    let out = Command::new("git").arg("-C").arg(folder).args(who).args(args).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

#[test]
fn a_repository_is_one_in_all_its_worktrees() {
    let (dir, r) = record();
    let (main, tree, other) = (dir.path().join("shop"), dir.path().join("shop-b"), dir.path().join("other"));
    for folder in [&main, &other] {
        std::fs::create_dir_all(folder.join("src")).unwrap();
        git(folder, &["init", "--quiet"]);
    }
    assert_eq!(Checkout::of(&main).commit, None);
    git(&main, &["commit", "--quiet", "--allow-empty", "-m", "first"]);
    git(&main, &["worktree", "add", "--quiet", tree.to_str().unwrap()]);
    let at = Checkout::of(&main.join("src"));
    assert_eq!(at, Checkout::of(&main));
    assert_eq!(at.commit.as_ref().map(String::len), Some(40));
    assert_ne!(at.folder, Checkout::of(&tree).folder);
    for folder in [&main, &tree, &other] {
        r.act(NewAct { checkout: Checkout::of(folder), ..new("s", Kind::ChangesCode) }).unwrap();
    }
    git(&main, &["worktree", "remove", tree.to_str().unwrap()]);
    let reader = r.read().unwrap();
    let there: Vec<bool> = reader.acts().of(&at).map(|act| act.checkout.is_there()).collect();
    assert_eq!(there, [false, true]);
    // the folder that is gone is still found by its name
    assert_eq!(r.erase(&Erase::Folder(tree)).unwrap(), 1);
    assert_eq!(r.read().unwrap().acts().of(&at).count(), 1);
}

#[test]
fn a_folder_without_git_is_a_repository_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    let at = Checkout::of(dir.path());
    assert_eq!((&at.git_common_dir, &at.commit), (&None, &None));
    assert!(at.is_there() && at.is_of(&at) && !at.is_of(&checkout("/shop")));
}

#[test]
fn a_session_is_told_again_once_an_hour_has_gone_by() {
    const HOUR: u64 = 60 * 60 * 1000;
    let (_dir, r) = record();
    let at = |minutes: u64| Time(START.0 + minutes * 60 * 1000);
    let was_told = |minutes: u64| r.was_told_at("s", Kind::ChangesCode, HOUR, at(minutes));
    assert!(!was_told(0));
    // one that has its evidence and its step was asked for nothing
    let mut whole = new("s", Kind::ChangesCode);
    whole.touches = vec![touch("shop.pay", Some("paying"), How::Citation)];
    whole.citations = vec![clause("guard")];
    r.act_at(whole, at(0)).unwrap();
    r.act_at(new("another", Kind::ChangesCode), at(0)).unwrap();
    assert!(!was_told(1));
    // each act since does not put it off
    for minutes in [1, 40, 59] {
        r.act_at(new("s", Kind::ChangesCode), at(minutes)).unwrap();
    }
    assert!(was_told(60) && !was_told(61));
    r.act_at(new("s", Kind::ChangesCode), at(61)).unwrap();
    assert!(was_told(62) && !r.was_told_at("s", Kind::EditsGraph, HOUR, at(62)));
}
