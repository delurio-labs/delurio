// A check's result kept by what it read (`delurio_check::cache`): a part's key changes with any text its reads hold (a
// buffer, a file made or deleted, a buffer outside the folder), and not with a file they do not hold; the same texts
// typed back give the same key; the folder's key is its saved files'. The cache keeps what the texts decide, the most
// recently used first, and forgets all at once.

use std::collections::BTreeMap;
use std::sync::Arc;

use delurio_check::cache::{Cache, Key};
use delurio_check::child::Outcome;
use delurio_check::plan::{Part, Plan};
use delurio_check::request::{Buffers, Request, Settings};
use delurio_core::sources::{Disk, Overlay, Sources};

const FLOW: &str = "schema: delurio-graph/0\nkind: flow\nid: a.b\ninitial: s\nstates:\n  s: { type: final }\n";

fn folder(name: &str) -> String {
    let root = std::env::temp_dir().join(format!("delurio-cache-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for unit in ["düzenle", "日本語"] {
        std::fs::create_dir_all(root.join(unit)).unwrap();
        std::fs::write(root.join(unit).join("flow.yaml"), FLOW).unwrap();
    }
    std::fs::write(root.join("domain.yaml"), "kind: domain\n").unwrap();
    std::fs::create_dir_all(root.join("viz")).unwrap();
    std::fs::write(root.join("viz/index.html"), "<p>").unwrap();
    root.to_string_lossy().into_owned()
}

/// the key of the check of `file`'s part, with `buffers` over the disk
fn key_of(root: &str, file: &str, buffers: &Buffers) -> Key {
    let mut over = Overlay::on_disk();
    for (path, text) in buffers {
        match text {
            Some(text) => over.put(path, text.clone()),
            None => over.delete(path),
        }
    }
    let sources: Arc<dyn Sources> = Arc::new(over);
    let plan = Plan::of(root, &sources);
    let part = plan.part_of(file).unwrap();
    let reads = plan.reads(&part, &sources);
    let request = Request::part(&plan, &part, &reads, buffers, &Settings::default());
    Key::of(&request, &reads, &sources)
}

fn buffers(of: &[(&str, Option<&str>)]) -> Buffers {
    of.iter().map(|(p, t)| (p.to_string(), t.map(Arc::from))).collect::<BTreeMap<_, _>>()
}

#[test]
fn a_parts_key_is_the_texts_its_reads_hold() {
    let root = folder("key");
    let edit = format!("{root}/düzenle/flow.yaml");
    let other = format!("{root}/日本語/flow.yaml");
    let none = key_of(&root, &edit, &Buffers::new());
    // its own flow.yaml and the domain, nothing of the other unit, nothing in viz/
    assert_eq!(none.files(), 2);
    let typed = format!("{FLOW}# ğ\n");
    let changed = key_of(&root, &edit, &buffers(&[(&edit, Some(&typed))]));
    assert_ne!(changed, none);
    // typed back: the same texts, the same key
    assert_eq!(key_of(&root, &edit, &buffers(&[(&edit, Some(FLOW))])), none);
    // another unit's file is not read by this check
    assert_eq!(key_of(&root, &edit, &buffers(&[(&other, Some(&typed))])), none);
    // a shared file is
    let domain = format!("{root}/domain.yaml");
    assert_ne!(key_of(&root, &edit, &buffers(&[(&domain, Some("kind: domain\n# ş\n"))])), none);
    // a file deleted in the editor, and one made there
    assert_ne!(key_of(&root, &edit, &buffers(&[(&domain, None)])), none);
    let made = format!("{root}/düzenle/needs.yaml");
    assert_ne!(key_of(&root, &edit, &buffers(&[(&made, Some("kind: needs\n"))])), none);
    // a buffer outside the folder (an application's file under --app) is part of it too
    let outside = format!("{root}-app/src/a.ts");
    assert_ne!(key_of(&root, &edit, &buffers(&[(&outside, Some("x"))])), none);
    // a file made on the disk is seen, as the key reads the folder
    std::fs::write(format!("{root}/düzenle/binding.yaml"), "kind: binding\n").unwrap();
    assert_ne!(key_of(&root, &edit, &Buffers::new()), none);
}

#[test]
fn the_folders_key_is_its_saved_files() {
    let root = folder("folder");
    let disk: Arc<dyn Sources> = Arc::new(Disk);
    let plan = Plan::of(&root, &disk);
    let request = Request::folder(&plan, &Settings::default());
    let reads = plan.reads(&Part::Whole, &disk);
    let before = Key::of(&request, &reads, &disk);
    assert_eq!(before.files(), 3);
    let strict = Request::folder(&plan, &Settings { strict: true, ..Settings::default() });
    assert_ne!(Key::of(&strict, &reads, &disk), before);
    std::fs::write(format!("{root}/日本語/flow.yaml"), format!("{FLOW}# 日本\n")).unwrap();
    assert_ne!(Key::of(&request, &reads, &disk), before);
}

#[test]
fn the_cache_keeps_what_the_texts_decide_and_gives_up_the_oldest() {
    let root = folder("lru");
    let edit = format!("{root}/düzenle/flow.yaml");
    let keys: Vec<Key> =
        (0..3).map(|i| key_of(&root, &edit, &buffers(&[(&edit, Some(&format!("{FLOW}# {i}\n")))]))).collect();
    let found = |n: i32| Outcome::Found { sarif: format!("{n}"), exit: 0 };
    let mut cache = Cache::new(2);
    assert!(cache.put(keys[0].clone(), &found(0)));
    assert!(cache.put(keys[1].clone(), &found(1)));
    // the first used again: the second is now the oldest
    assert_eq!(cache.get(&keys[0]), Some(found(0)));
    assert!(cache.put(keys[2].clone(), &found(2)));
    assert_eq!((cache.get(&keys[1]), cache.len()), (None, 2));
    assert_eq!(cache.get(&keys[0]), Some(found(0)));
    // only what the texts decide
    assert!(cache.put(keys[1].clone(), &Outcome::Panicked { said: "it panicked".into() }));
    for not in [
        Outcome::TooLarge { limit_mb: 2048, setting: "check.unitMemoryMb" },
        Outcome::Failed { said: "signal 9".into() },
        Outcome::Killed,
    ] {
        assert!(!cache.put(keys[0].clone(), &not));
    }
    cache.clear();
    assert!(cache.is_empty());
}

/// Two links that lead back up double the folders at every level, and a walk through them has no end in sight.
#[cfg(unix)]
#[test]
fn no_walk_goes_into_a_folder_that_a_link_leads_to() {
    use delurio_core::check::{check_folders, graph_dirs, graph_files};
    use std::os::unix::fs::symlink;

    let dir = std::env::temp_dir().join(format!("delurio-links-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (graphs, beside) = (dir.join("graphs"), dir.join("beside"));
    std::fs::create_dir_all(graphs.join("shop")).unwrap();
    std::fs::create_dir_all(&beside).unwrap();
    // it names a domain and starts a flow, neither there: both are looked for in every folder
    let flow = "schema: delurio-graph/0\nkind: flow\nid: shop.buy\ndomain: gone\ninitial: s\nstates:\n  s: { on: { GO: { target: done, starts: { flow: shop.gone } } } }\n  done: { type: final }\n";
    std::fs::write(graphs.join("shop/flow.yaml"), flow).unwrap();
    std::fs::write(beside.join("flow.yaml"), flow).unwrap();
    symlink(beside.join("flow.yaml"), graphs.join("shop/nav.yaml")).unwrap();
    for name in ["a", "b", "c"] {
        symlink(&graphs, graphs.join("shop").join(name)).unwrap();
    }
    symlink(&beside, graphs.join("beside")).unwrap();

    // the folder given may itself be a link
    let given = dir.join("given");
    symlink(&graphs, &given).unwrap();
    let root = given.to_string_lossy().into_owned();
    assert_eq!(graph_dirs(&root), [format!("{root}/shop")]);
    let mut files = Vec::new();
    graph_files(&root, &mut files);
    // a file that a link leads to is still read
    assert_eq!(files, [format!("{root}/shop/flow.yaml"), format!("{root}/shop/nav.yaml")]);

    std::fs::remove_file(graphs.join("shop/nav.yaml")).unwrap();
    let disk: Arc<dyn Sources> = Arc::new(Disk);
    let plan = Plan::of(&root, &disk);
    let reads = plan.reads(&Part::Whole, &disk);
    let request = Request::folder(&plan, &Settings::default());
    assert_eq!(Key::of(&request, &reads, &disk).files(), 1);
    // and the check itself ends
    assert!(!check_folders(&[root], None).broken);
    std::fs::remove_dir_all(&dir).unwrap();
}
