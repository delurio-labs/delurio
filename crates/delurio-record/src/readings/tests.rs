use serde_json::{Value, json};
use tempfile::TempDir;

use super::*;

const DAY: u64 = 24 * 60 * 60 * 1000;

fn readings() -> (TempDir, Readings) {
    let dir = tempfile::tempdir().unwrap();
    let readings = Readings::in_folder(dir.path().join("delurio"));
    (dir, readings)
}

fn clause(name: &str) -> Clause {
    Clause { graph: "shop.pay".into(), kind: "guard".into(), name: name.into() }
}

fn read(name: &str) -> Read {
    Read { clause: clause(name), digest: "ab12".into() }
}

fn names(r: &Readings) -> Vec<String> {
    r.all().unwrap().into_iter().map(|r| r.clause.name).collect()
}

#[test]
fn a_reading_holds_what_was_read_and_nothing_more() {
    let (_dir, r) = readings();
    r.keep_at("s-1", ReadHow::Asked, &[read("mayPay")], Time(1_000 * DAY + 7)).unwrap();
    // what the session was given already is not said again
    r.keep_at(
        "s-1",
        ReadHow::FileRead,
        &[read("mayPay"), Read { digest: "cd34".into(), ..read("cart") }],
        Time(1_000 * DAY + 8),
    )
    .unwrap();
    let text = std::fs::read_to_string(r.file()).unwrap();
    let lines: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let at = 1_000 * DAY / 1000;
    let asked = json!({
        "session": "s-1", "graph": "shop.pay", "kind": "guard", "name": "mayPay", "digest": "ab12", "at": at, "ms": 7,
    });
    let mut opened = asked.clone();
    (opened["ms"], opened["name"], opened["digest"]) = (json!(8), json!("cart"), json!("cd34"));
    opened["how"] = json!("fileRead");
    assert_eq!(lines, [asked, opened]);
}

#[test]
fn a_line_of_0_30_0_is_read_and_counts_from_the_end_of_its_second() {
    let (_dir, r) = readings();
    std::fs::create_dir_all(&r.folder).unwrap();
    let old = r#"{"at":1700000000,"digest":"ab12","graph":"shop.pay","kind":"guard","name":"mayPay","session":"s"}"#;
    std::fs::write(r.file(), format!("{old}\n")).unwrap();
    let all = r.all().unwrap();
    assert_eq!((all[0].how, all[0].at), (ReadHow::Asked, Time(1_700_000_000_999)));
    assert_eq!(r.before("s", &clause("mayPay"), "ab12", Time(1_700_000_000_999)), None);
    assert_eq!(r.before("s", &clause("mayPay"), "ab12", Time(1_700_000_001_000)).unwrap().id, all[0].id);
}

#[test]
fn only_the_same_session_and_text_were_read_before() {
    let (_dir, r) = readings();
    r.keep_at("s", ReadHow::FileRead, &[read("mayPay")], Time(5_000)).unwrap();
    r.keep_at("s", ReadHow::Asked, &[read("mayPay")], Time(5_500)).unwrap();
    let before = |session: &str, name: &str, digest: &str| r.before(session, &clause(name), digest, Time(7_000));
    assert_eq!(before("s", "mayPay", "ab12").unwrap().how, ReadHow::Asked);
    assert_eq!(before("other", "mayPay", "ab12"), None);
    assert_eq!(before("s", "mayPay", "changed"), None);
    assert_eq!(before("s", "mayRefund", "ab12"), None);
}

#[test]
fn a_reading_is_erased_after_90_days() {
    let (_dir, r) = readings();
    let keep = |name, at| r.keep_at("s", ReadHow::Asked, &[read(name)], Time(at)).unwrap();
    keep("first", 1_000 * DAY);
    keep("second", 1_050 * DAY);
    keep("third", 1_090 * DAY);
    assert_eq!(names(&r), ["first", "second", "third"]);
    keep("fourth", 1_090 * DAY + 1000);
    assert_eq!(names(&r), ["second", "third", "fourth"]);
    // a run that keeps nothing erases too: every one of these is long past
    r.erase_old().unwrap();
    assert_eq!(names(&r), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn the_readings_are_their_person_s_alone() {
    use std::os::unix::fs::PermissionsExt;
    let (_dir, r) = readings();
    r.keep_at("s", ReadHow::Asked, &[read("a")], Time(1_000 * DAY)).unwrap();
    r.keep_at("s", ReadHow::Asked, &[read("b")], Time(1_100 * DAY)).unwrap();
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(&r.folder), mode(&r.file())), (0o700, 0o600));
}
