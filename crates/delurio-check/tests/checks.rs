// The checks an editor runs, coalesced (`delurio_check::checks`): one check a part, killed by an edit of a file it
// reads and by a newer one; a part whose last check took longer than the bound runs on save only, and so does one
// killed after running longer; one folder check at a time, the saves made meanwhile marking it stale and running one
// more; and a part whose last check ran out of its memory runs on save only. A shell stands for the child: it reads its
// request and answers after a time its words say (uzun: 30 s, yavaş: 1.5 s, orta: 0.5 s, else at once), or as a check
// out of memory aborts (taşkın).

#![cfg(unix)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use delurio_check::checks::{Checks, Done, Finished, SaveOnly, Started, Tier, Why};
use delurio_check::child::{Limits, Outcome, Program};
use delurio_check::plan::{Part, Plan};
use delurio_check::request::{Buffers, Request, Settings};
use delurio_core::sources::{Disk, Sources};

const FLOW: &str = "schema: delurio-graph/0\nkind: flow\nid: a.b\ninitial: s\nstates:\n  s: { type: final }\n";

fn folder(name: &str) -> String {
    let root = std::env::temp_dir().join(format!("delurio-checks-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for unit in ["düzenle", "taşkın", "uzun", "yavaş", "日本語"] {
        std::fs::create_dir_all(root.join(unit)).unwrap();
        std::fs::write(root.join(unit).join("flow.yaml"), FLOW).unwrap();
    }
    std::fs::write(root.join("domain.yaml"), "kind: domain\n").unwrap();
    root.to_string_lossy().into_owned()
}

fn checks(limits: Limits) -> (Checks, Receiver<Done>) {
    // `exec`: a sleep of the shell's own child would outlive a killed shell and hold its output open until it ends
    let script = "req=$(cat); case \"$req\" in *uzun*) exec sleep 30;; *yava*) sleep 1.5;; *orta*) sleep 0.5;; \
                  *taşkın*) echo 'memory allocation of 8 bytes failed' >&2; exit 134;; esac; echo '{}'";
    let program = Program { path: "/bin/sh".into(), args: vec!["-c".to_string(), script.to_string()] };
    let (tx, rx) = mpsc::channel();
    (Checks::new(program, limits, move |done| tx.send(done).unwrap()), rx)
}

fn disk() -> Arc<dyn Sources> {
    Arc::new(Disk)
}

/// a part's check, as the editor asks for it
fn ask(c: &mut Checks, plan: &Plan, part: &Part, buffers: &Buffers, why: Why) -> Started {
    let reads = plan.reads(part, &disk());
    let request = Request::part(plan, part, &reads, buffers, &Settings::default());
    c.part(part, reads, &request, why).unwrap()
}

fn next(rx: &Receiver<Done>) -> Done {
    rx.recv_timeout(Duration::from_secs(20)).unwrap()
}

#[test]
fn one_check_a_part_killed_by_an_edit_of_what_it_reads() {
    let root = folder("edit");
    let plan = Plan::of(&root, &disk());
    let (mut c, rx) = checks(Limits::default());
    let uzun = Part::Unit(format!("{root}/uzun"));
    let Started::Running(first) = ask(&mut c, &plan, &uzun, &BTreeMap::new(), Why::Paused) else { panic!() };
    // another unit's file: not read, not killed
    assert!(c.changed(&format!("{root}/日本語/flow.yaml")).is_empty());
    assert!(c.is_running(&uzun));
    // a shared file is read by every unit
    assert_eq!(c.changed(&format!("{root}/domain.yaml")), std::slice::from_ref(&uzun));
    assert!(!c.is_running(&uzun));
    let done = next(&rx);
    assert_eq!((done.id, &done.tier, &done.outcome), (first, &Tier::Part(uzun.clone()), &Outcome::Killed));
    assert_eq!(c.finished(done), None);
    // killed at once: not slow, so a pause starts it again; a newer one takes its place
    let Started::Running(second) = ask(&mut c, &plan, &uzun, &BTreeMap::new(), Why::Paused) else { panic!() };
    let Started::Running(third) = ask(&mut c, &plan, &uzun, &BTreeMap::new(), Why::Paused) else { panic!() };
    let done = next(&rx);
    assert_eq!((done.id, &done.outcome), (second, &Outcome::Killed));
    assert_eq!(c.finished(done), None);
    assert!(c.is_running(&uzun));
    // dropped: every child it runs is killed
    drop(c);
    let done = next(&rx);
    assert_eq!((done.id, &done.outcome), (third, &Outcome::Killed));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_part_slower_than_the_bound_runs_on_save_only() {
    let root = folder("slow");
    let plan = Plan::of(&root, &disk());
    let limits = Limits { save_only_after: Duration::from_millis(1000), ..Limits::default() };
    let (mut c, rx) = checks(limits);
    let (yavaş, düzenle) = (Part::Unit(format!("{root}/yavaş")), Part::Unit(format!("{root}/düzenle")));
    assert!(matches!(ask(&mut c, &plan, &yavaş, &BTreeMap::new(), Why::Paused), Started::Running(_)));
    assert!(matches!(ask(&mut c, &plan, &düzenle, &BTreeMap::new(), Why::Paused), Started::Running(_)));
    let mut found = Vec::new();
    for _ in 0..2 {
        match c.finished(next(&rx)) {
            Some(Finished::Part { part, outcome: Outcome::Found { sarif, exit: 0 }, took }) => {
                assert_eq!(sarif, "{}\n");
                found.push((part, took));
            }
            other => panic!("{other:?}"),
        }
    }
    found.sort();
    assert_eq!(found[0].0, düzenle);
    assert!(found[0].1 < Duration::from_millis(1000), "{found:?}");
    assert_eq!(found[1].0, yavaş);
    assert!(found[1].1 >= Duration::from_millis(1500), "{found:?}");
    // a pause: the slow one says it waits for a save, the quick one runs
    assert_eq!(
        ask(&mut c, &plan, &yavaş, &BTreeMap::new(), Why::Paused),
        Started::SaveOnly(SaveOnly::Slow(found[1].1))
    );
    assert!(matches!(ask(&mut c, &plan, &düzenle, &BTreeMap::new(), Why::Paused), Started::Running(_)));
    assert!(matches!(ask(&mut c, &plan, &yavaş, &BTreeMap::new(), Why::Saved), Started::Running(_)));
    let _ = c.finished(next(&rx));
    let _ = c.finished(next(&rx));

    // one killed after running longer than the bound counts as slow too
    let uzun = Part::Unit(format!("{root}/uzun"));
    assert!(matches!(ask(&mut c, &plan, &uzun, &BTreeMap::new(), Why::Paused), Started::Running(_)));
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!(c.changed(&format!("{root}/uzun/flow.yaml")), std::slice::from_ref(&uzun));
    assert!(c.took(&uzun).is_some_and(|t| t >= Duration::from_millis(1200)));
    let killed = next(&rx);
    assert_eq!((&killed.tier, &killed.outcome), (&Tier::Part(uzun.clone()), &Outcome::Killed));
    assert_eq!(c.finished(killed), None);
    assert!(matches!(ask(&mut c, &plan, &uzun, &BTreeMap::new(), Why::Paused), Started::SaveOnly(SaveOnly::Slow(_))));

    // one that ran out of its memory: on save only, whatever it took
    let taşkın = Part::Unit(format!("{root}/taşkın"));
    assert!(matches!(ask(&mut c, &plan, &taşkın, &BTreeMap::new(), Why::Paused), Started::Running(_)));
    match c.finished(next(&rx)) {
        Some(Finished::Part { part, outcome: Outcome::TooLarge { limit_mb: 2048, .. }, took }) => {
            assert_eq!(part, taşkın);
            assert!(took < Duration::from_millis(1000));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(ask(&mut c, &plan, &taşkın, &BTreeMap::new(), Why::Paused), Started::SaveOnly(SaveOnly::TooLarge));
    assert!(matches!(ask(&mut c, &plan, &taşkın, &BTreeMap::new(), Why::Saved), Started::Running(_)));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn one_folder_check_at_a_time_and_the_saves_meanwhile_make_it_stale() {
    // the folder's own name makes the shell take its time
    let root = folder("orta");
    let plan = Plan::of(&root, &disk());
    let (mut c, rx) = checks(Limits::default());
    let request = Request::folder(&plan, &Settings::default());
    // the saved files: no buffer
    assert!(request.buffers.is_empty());
    let Started::Running(first) = c.folder(&request).unwrap() else { panic!() };
    assert_eq!(c.folder(&request).unwrap(), Started::Queued);
    assert_eq!(c.folder(&request).unwrap(), Started::Queued);
    // an edit does not touch it: the folder's check runs on save
    assert!(c.changed(&format!("{root}/日本語/flow.yaml")).is_empty());
    let done = next(&rx);
    assert_eq!(done.id, first);
    match c.finished(done) {
        Some(Finished::Folder { outcome: Outcome::Found { .. }, stale: true, again: true, took }) => {
            assert!(took >= Duration::from_millis(500));
        }
        other => panic!("{other:?}"),
    }
    assert!(!c.folder_running());
    // the one more, for both saves
    assert!(matches!(c.folder(&request).unwrap(), Started::Running(_)));
    assert!(matches!(c.finished(next(&rx)), Some(Finished::Folder { stale: false, again: false, .. })));
    let _ = std::fs::remove_dir_all(&root);
}
