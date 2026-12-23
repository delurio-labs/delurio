// T0 gives what the whole check gives, where it reads: every graph file's `schema` findings read in parts are
// `validate_file`'s, place for place and word for word, and a flow folder's load from the values T0 lends is the load
// from the files. On the CLI's examples as they are, on files made to be read in parts (a domain of many actions,
// findings about the keys, Turkish and Japanese keys, CRLF line ends), after edits of every kind laid as buffers,
// each read by one T0 that keeps what it read before; and, run by hand, on the folder DELURIO_T0_ROOT names
// (delurio's own graphs) with random edits on its largest files. Each finding T0 places on its range from the tokens of
// the part it is in is placed where the whole text's tokens place it, and the symbols T0 reads in parts are the whole
// text's.

use delurio_core::check::CheckResult;
use delurio_core::graph::load;
use delurio_core::nodepath::{join2, normalize};
use delurio_core::schemas::validate_file;
use delurio_lang::diag::{Age, Diagnostic, Tier};
use delurio_lang::index::{FileKind, Symbol, symbols_of};
use delurio_lang::t0::{Read, T0, value_of_parts};
use delurio_lang::workspace::{Snapshot, Workspace};

/// a finding as both sides give it, to compare
type Said = (usize, usize, String, String, String);

fn said(r: &CheckResult) -> Said {
    (r.line, r.column, r.message.clone(), r.graph.clone(), r.element.clone())
}

/// the whole check's schema findings of the file, in the snapshot
fn whole(snap: &Snapshot, path: &str) -> Vec<Said> {
    let mut out: Vec<Said> = snap
        .reading(|| validate_file(path))
        .into_iter()
        .map(|f| (f.line, f.column, f.message, f.graph.unwrap_or_else(|| path.to_string()), f.element))
        .collect();
    out.sort();
    out
}

fn of_t0(t0: &mut T0, snap: &Snapshot, path: &str) -> (Vec<Said>, Read, Vec<CheckResult>) {
    let found = t0.file(snap, path);
    let mut out: Vec<Said> = found.schema.iter().map(said).collect();
    out.sort();
    (out, found.read, found.schema)
}

/// T0 places the finding where the whole text's tokens place it
fn placed_holds(t0: &mut T0, snap: &Snapshot, finding: CheckResult, what: &str) {
    let age = Age::of(snap);
    let ours = t0.place(snap, finding.clone(), Tier::T0, age);
    let theirs = Diagnostic::in_snapshot(finding, Tier::T0, age, snap);
    assert_eq!(ours.bytes, theirs.bytes, "{what}: {} placed", theirs.finding.message);
    assert!(ours.bytes.start <= ours.bytes.end);
}

/// T0's findings of the file are the whole check's, and placed as the whole text's tokens place them; how T0 read it
fn holds(t0: &mut T0, snap: &Snapshot, path: &str, what: &str) -> Read {
    let (t, read, found) = of_t0(t0, snap, path);
    let w = whole(snap, path);
    if t != w
        && let Ok(dump) = std::env::var("DELURIO_T0_DUMP")
        && let Some(text) = snap.text(path)
    {
        let _ = std::fs::write(dump, &*text);
    }
    assert_eq!(t, w, "{what}: {path} read {read:?}");
    for f in found {
        placed_holds(t0, snap, f, what);
    }
    symbols_hold(t0, snap, path, what);
    read
}

/// the symbols T0 gives of a file that is YAML are the whole text's
fn symbols_hold(t0: &mut T0, snap: &Snapshot, path: &str, what: &str) {
    let Some(text) = snap.text(path) else { return };
    let parsed = delurio_core::yaml::parse_document(&text);
    if !parsed.doc.errors.is_empty() || delurio_core::yaml::unsupported(&text).is_some() {
        return;
    }
    let kind = snap.reading(|| delurio_core::schemas::schema_kind_of(path));
    let Some(fk) = FileKind::of(path, kind) else { return };
    let key = |s: &Symbol| (s.bytes.start, s.bytes.end, s.kind, s.role, s.name.clone(), s.scope.clone());
    let mut ours: Vec<_> = t0.symbols(snap, path).iter().map(key).collect();
    let mut theirs: Vec<_> = symbols_of(path, fk, &[], &parsed.doc, &text).iter().map(key).collect();
    ours.sort();
    theirs.sort();
    assert_eq!(ours, theirs, "{what}: the symbols of {path}");
    for s in t0.symbols(snap, path) {
        assert!(text.get(s.bytes.clone()).is_some(), "{what}: {s:?} on a character boundary of {path}");
    }
}

/// the load T0 gives a flow's folder is the folder's load read from the files
fn load_holds(t0: &mut T0, snap: &Snapshot, dir: &str, what: &str) {
    let finding = t0.load(snap, dir).finding;
    if let Some(f) = finding.clone() {
        placed_holds(t0, snap, f, what);
    }
    let ours = finding.map(|r| (r.rule, r.file, r.line, r.column, r.message));
    let theirs = snap.reading(|| match load(dir) {
        Ok(_) => None,
        Err(err) => {
            let flow = join2(dir, "flow.yaml");
            let (file, at) = delurio_core::check::load_place(dir, &flow, &err);
            Some(("load".to_string(), file, at.line, at.column, err.first_line().to_string()))
        }
    });
    // a newer format is the format check's, which T0 says as `format-newer`
    match (&ours, &theirs) {
        (Some((rule, ..)), _) if rule == "format-newer" => {}
        _ => assert_eq!(ours, theirs, "{what}: the load of {dir}"),
    }
}

fn examples() -> String {
    normalize(&format!("{}/../../examples", env!("CARGO_MANIFEST_DIR"))).trim_end_matches('/').to_string()
}

/// every graph file under a folder, and every flow folder
fn graph_files(root: &str) -> (Vec<String>, Vec<String>) {
    let (mut files, mut flows) = (Vec::new(), Vec::new());
    let mut todo = vec![std::path::PathBuf::from(root)];
    while let Some(dir) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if p.is_dir() {
                if name != "node_modules" && !name.starts_with('.') && name != "viz" {
                    todo.push(p);
                }
            } else if name.ends_with(".yaml") || (name.ends_with(".json") && dir.ends_with("catalog")) {
                if name == "flow.yaml" {
                    flows.push(dir.to_string_lossy().into_owned());
                }
                files.push(p.to_string_lossy().into_owned());
            }
        }
    }
    files.sort();
    flows.sort();
    (files, flows)
}

/// a folder under the temp dir with a Turkish and Japanese name, removed when dropped
struct Folder(std::path::PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let top = std::env::temp_dir().join(format!("delurio-lang-t0-{name}-{}", std::process::id()));
        std::fs::create_dir_all(top.join("ağaç 日本")).expect("a folder");
        Folder(top)
    }
    fn file(&self, name: &str) -> String {
        self.0.join("ağaç 日本").join(name).to_string_lossy().into_owned()
    }
    fn dir(&self) -> String {
        self.0.join("ağaç 日本").to_string_lossy().into_owned()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// a domain of `n` actions, each with a route, a title and a refusal; one in four has a key the schema refuses
fn domain(n: usize) -> String {
    let mut s = String::from(
        "# a domain read in parts\nschema: delurio-graph/0\nkind: domain\nid: demo.api\nstatus: approved\n\nentities:\n  Öğrenci:\n    type: object\n    properties:\n      ad: { type: string }\n  Ders:\n    type: object\n    properties:\n      başlık: { type: string }\n\nactions: # each one an operation\n",
    );
    for i in 0..n {
        s.push_str(&format!(
            "  act{i}:\n    route: POST /v1/şey/{i}\n    title: Bir şey yapar 日本語 {i}\n    refusals:\n      - {{ code: NOT_FOUND, status: 404 }}\n"
        ));
        if i % 4 == 3 {
            s.push_str("    yanlış: 1\n");
        }
        if i % 7 == 0 {
            s.push_str("# a comment at the left edge\n\n");
        }
    }
    s.push_str("invariants:\n  - { id: one, never: 'false' }\n");
    s
}

#[test]
fn t0_goes_to_a_background_thread_with_its_snapshot() {
    fn send<T: Send + 'static>() {}
    send::<T0>();
    let root = examples();
    let path = format!("{root}/sign-out/flow.yaml");
    let snap = Workspace::on_disk(&root).snapshot();
    let mut t0 = T0::new();
    let first = std::thread::spawn(move || {
        let found = t0.file(&snap, &path);
        (t0, snap, path, found)
    });
    let (mut t0, snap, path, found) = first.join().expect("the thread");
    assert!(matches!(found.read, Read::Parts { .. }), "{:?}", found.read);
    assert_eq!(t0.file(&snap, &path).read, Read::Unchanged);
    t0.forget(&path);
    assert_ne!(t0.file(&snap, &path).read, Read::Unchanged);
}

#[test]
fn every_example_file_reads_in_parts_as_it_reads_whole() {
    let root = examples();
    let (files, flows) = graph_files(&root);
    assert!(files.len() >= 20, "{files:?}");
    let ws = Workspace::on_disk(&root);
    let snap = ws.snapshot();
    let mut t0 = T0::new();
    for f in &files {
        holds(&mut t0, &snap, f, "as it is");
        // a second run reads nothing
        assert_eq!(t0.file(&snap, f).read, Read::Unchanged);
    }
    for d in &flows {
        load_holds(&mut t0, &snap, d, "as it is");
    }
}

#[test]
fn a_large_domain_is_read_in_parts_and_only_the_part_that_changed_again() {
    let folder = Folder::new("domain");
    let path = folder.file("domain.yaml");
    let text = domain(60);
    std::fs::write(&path, &text).expect("written");
    let mut ws = Workspace::on_disk(&folder.dir());
    let mut t0 = T0::new();
    let read = holds(&mut t0, &ws.snapshot(), &path, "as written");
    let Read::Parts { parsed, of } = read else { panic!("{read:?}") };
    assert_eq!(parsed, of);
    assert!(of > 60, "{of}");
    let found = whole(&ws.snapshot(), &path);
    assert!(found.iter().filter(|s| s.2.contains("yanlış")).count() == 15, "{found:#?}");
    // a word typed into one action's title: that part alone is read again
    let typed = text.replacen("Bir şey yapar 日本語 30", "Bir şey yapar 日本語 ğ30", 1);
    ws.open(&path, typed.as_str(), 1);
    assert_eq!(holds(&mut t0, &ws.snapshot(), &path, "a word typed"), Read::Parts { parsed: 1, of });
    // a key added above every action moves their findings, and reads only its own part and the one above it (whose
    // blank line is now the new key's)
    let moved = typed.replacen("status: approved\n", "status: approved\ntitle: Ödeme 日本\n", 1);
    ws.open(&path, moved.as_str(), 2);
    assert_eq!(holds(&mut t0, &ws.snapshot(), &path, "a key added above"), Read::Parts { parsed: 2, of: of + 1 });
    // the value from the parts is the file's own
    let value = value_of_parts(&t0, &path).expect("read in parts");
    assert_eq!(Some(value), delurio_core::yaml::read_yaml(&moved).ok());
}

/// each key is read against the one before, in the part it changed alone where the parts are the same: what is typed at
/// the start, the indent and the end of every line, and then deleted, is read as the whole text is
#[test]
fn what_is_typed_and_deleted_at_every_line_is_read_as_whole() {
    let folder = Folder::new("typed");
    let path = folder.file("domain.yaml");
    let text = domain(4);
    std::fs::write(&path, &text).expect("written");
    let mut ws = Workspace::on_disk(&folder.dir());
    let mut t0 = T0::new();
    holds(&mut t0, &ws.snapshot(), &path, "as written");
    let mut places = Vec::new();
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let indent = line.len() - line.trim_start_matches(' ').len();
        places.extend([start, start + indent, start + line.trim_end_matches('\n').len()]);
        start += line.len();
    }
    places.push(text.len());
    places.dedup();
    let typed =
        ["ğ", " ", ":", "\n", "\r", "\t", "#", "-", "---\n", "? ", "x: 1\n", "  x: 1\n", "    x: 1\n", "\n# ş\n"];
    // three at each place, each in its turn: all of them at every place takes minutes
    let mut turn = typed.iter().cycle();
    let mut one = 0;
    for &at in &places {
        for with in turn.by_ref().take(3) {
            let edited = format!("{}{with}{}", &text[..at], &text[at..]);
            for (what, now) in [("typed", &edited), ("deleted", &text)] {
                ws.open(&path, now.as_str(), 1);
                let read = holds(&mut t0, &ws.snapshot(), &path, &format!("{with:?} {what} at {at}"));
                one += usize::from(matches!(read, Read::Parts { parsed: 1, .. }));
            }
        }
    }
    assert!(one > places.len() * 3, "{one} read in one part");
}

#[test]
fn findings_about_the_keys_are_placed_as_whole_and_move_with_their_part() {
    let folder = Folder::new("frame");
    let path = folder.file("domain.yaml");
    // an unknown top-level key, and an action name the schema refuses
    let text = domain(12).replacen("status: approved\n", "status: approved\nbilinmeyen: 1\n", 1).replacen(
        "  act5:\n",
        "  act 5 boşluklu:\n",
        1,
    );
    std::fs::write(&path, &text).expect("written");
    let mut ws = Workspace::on_disk(&folder.dir());
    let mut t0 = T0::new();
    let first = holds(&mut t0, &ws.snapshot(), &path, "with findings about the keys");
    assert!(matches!(first, Read::Parts { .. }), "{first:?}");
    let keys = whole(&ws.snapshot(), &path);
    assert!(keys.iter().any(|s| s.2.contains("bilinmeyen")), "{keys:?}");
    // a line typed above them: the keys are the same, so their findings are kept and moved
    let moved = text.replacen("# a domain read in parts\n", "# a domain read in parts\n# ğ 日本\n", 1);
    ws.open(&path, moved.as_str(), 1);
    holds(&mut t0, &ws.snapshot(), &path, "a line above the keys' findings");
    // a key renamed: placed again
    let renamed = moved.replacen("bilinmeyen: 1", "bilinmiyor: 1", 1);
    ws.open(&path, renamed.as_str(), 2);
    holds(&mut t0, &ws.snapshot(), &path, "a key renamed");
    // a required key gone: its finding is at the file's first key, after the comments of the first part; a comment
    // line taken out there moves it, though the keys stay the same
    let gone = renamed.replacen("\nid: ", "\nidd: ", 1);
    ws.open(&path, gone.as_str(), 3);
    let keys = whole(&ws.snapshot(), &path);
    assert!(keys.iter().any(|s| s.2.contains("\"id\" is missing")), "{keys:?}");
    holds(&mut t0, &ws.snapshot(), &path, "a required key gone");
    let shorter = gone.replacen("# ğ 日本\n", "", 1);
    ws.open(&path, shorter.as_str(), 4);
    holds(&mut t0, &ws.snapshot(), &path, "a comment line above the first key taken out");
}

#[test]
fn what_cannot_be_read_in_parts_is_read_whole_and_says_why() {
    let folder = Folder::new("whole");
    let path = folder.file("domain.yaml");
    let text = domain(8);
    std::fs::write(&path, &text).expect("written");
    let mut ws = Workspace::on_disk(&folder.dir());
    let mut t0 = T0::new();
    holds(&mut t0, &ws.snapshot(), &path, "as written");
    let cases: Vec<(&str, String)> = vec![
        ("not YAML", text.replacen("title: Bir şey yapar 日本語 3\n", "title: [Bir şey\n", 1)),
        ("a key twice", text.replacen("status: approved\n", "status: approved\nstatus: draft\n", 1)),
        ("an action twice", text.replacen("  act2:\n", "  act1:\n", 1)),
        ("a document marker", format!("---\n{text}")),
        ("an anchor", text.replacen("title: Bir şey yapar 日本語 1\n", "title: &a Bir\n", 1)),
        ("a tab", text.replacen("  act3:\n", "\tact3:\n", 1)),
        ("text before the keys", format!("  girinti: 1\n{text}")),
        ("a list at the top", "- a\n- b\n".to_string()),
        ("a key with a flow value over lines", text.replacen("status: approved\n", "status: [a,\nb]\n", 1)),
        ("CRLF", text.replace('\n', "\r\n")),
        ("an empty file", String::new()),
    ];
    for (what, edited) in &cases {
        ws.open(&path, edited.as_str(), 1);
        holds(&mut t0, &ws.snapshot(), &path, what);
        // and back
        ws.open(&path, text.as_str(), 2);
        holds(&mut t0, &ws.snapshot(), &path, what);
    }
}

#[test]
fn a_flows_load_from_the_lent_values_is_its_load() {
    let root = examples();
    let flow_dir = format!("{root}/qauth-authorize");
    let path = format!("{flow_dir}/flow.yaml");
    let ui = format!("{flow_dir}/ui.yaml");
    let text = std::fs::read_to_string(&path).expect("the flow");
    let mut ws = Workspace::on_disk(&root);
    let mut t0 = T0::new();
    holds(&mut t0, &ws.snapshot(), &path, "as it is");
    load_holds(&mut t0, &ws.snapshot(), &flow_dir, "as it is");
    let initial = text.lines().find(|l| l.starts_with("initial:")).expect("an initial state").to_string();
    let edits: Vec<(&str, String)> = vec![
        ("an initial state that is not there", text.replacen(&initial, "initial: yok_ğ", 1)),
        ("a newer format", text.replacen("schema: delurio-graph/0", "schema: delurio-graph/9", 1)),
        ("not YAML", text.replacen(&initial, "initial: [", 1)),
    ];
    for (what, edited) in &edits {
        ws.open(&path, edited.as_str(), 1);
        let snap = ws.snapshot();
        holds(&mut t0, &snap, &path, what);
        load_holds(&mut t0, &snap, &flow_dir, what);
    }
    // a ui node naming a state that is not there, typed in ui.yaml
    ws.open(&path, text.as_str(), 2);
    let ui_text = std::fs::read_to_string(&ui).expect("the ui");
    let broken = ui_text.replacen("in: [", "in: [olmayan_日本, ", 1);
    assert_ne!(broken, ui_text, "the ui names a state");
    ws.open(&ui, broken.as_str(), 1);
    let snap = ws.snapshot();
    holds(&mut t0, &snap, &ui, "a ui node naming an unknown state");
    load_holds(&mut t0, &snap, &flow_dir, "a ui node naming an unknown state");
    assert!(t0.load(&snap, &flow_dir).finding.is_some_and(|r| r.message.contains("olmayan_日本")));
}

/// a tiny random source, the same on every run
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

/// the text with one random edit: a character typed, one deleted, a line doubled, cut, or added
fn edit(text: &str, rng: &mut Rng) -> String {
    const TYPED: [&str; 16] =
        ["a", "ğ", "日", " ", ":", "\n", "-", "#", "'", "{", "}", "[", ",", "İ", "\t", "  x: 1\n"];
    let bounds: Vec<usize> = text.char_indices().map(|(i, _)| i).chain([text.len()]).collect();
    let at = bounds[rng.below(bounds.len())];
    let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let line_end = text[at..].find('\n').map_or(text.len(), |i| at + i + 1);
    match rng.below(8) {
        0 | 1 => format!("{}{}{}", &text[..at], TYPED[rng.below(TYPED.len())], &text[at..]),
        // a line's indent taken out, or two more spaces before it (shift-tab, tab)
        6 => format!("{}{}", &text[..line_start], text[line_start..].trim_start_matches(' ')),
        7 => format!("{}  {}", &text[..line_start], &text[line_start..]),
        2 => {
            let next = bounds.iter().find(|&&b| b > at).copied().unwrap_or(text.len());
            format!("{}{}", &text[..at], &text[next..])
        }
        3 => format!("{}{}", &text[..line_end], &text[line_start..]),
        4 => format!("{}{}", &text[..line_start], &text[line_end..]),
        _ => format!("{}  ek_{}: değer\n{}", &text[..line_start], rng.below(99), &text[line_start..]),
    }
}

/// `rounds` random edits of the file, each from the text as it is or from the last edit, held to the whole check by
/// one T0; how many were read in parts
fn fuzz(path: &str, dir: &str, flow_dir: Option<&str>, rounds: usize, seed: u64) -> usize {
    let text = std::fs::read_to_string(path).expect("the file");
    let mut ws = Workspace::on_disk(dir);
    let mut t0 = T0::new();
    let mut rng = Rng(seed);
    let mut current = text.clone();
    let mut in_parts = 0;
    for round in 0..rounds {
        // a short run of edits, then back to the text as it is
        current = if round % 5 == 0 { edit(&text, &mut rng) } else { edit(&current, &mut rng) };
        ws.open(path, current.as_str(), round as i32 + 1);
        let snap = ws.snapshot();
        let read = holds(&mut t0, &snap, path, &format!("edit {round} (seed {seed})"));
        if matches!(read, Read::Parts { .. }) {
            in_parts += 1;
        }
        if let Some(flow_dir) = flow_dir {
            load_holds(&mut t0, &snap, flow_dir, &format!("edit {round} (seed {seed})"));
        }
    }
    in_parts
}

#[test]
fn random_edits_of_a_large_domain_read_as_whole() {
    let folder = Folder::new("fuzz");
    let path = folder.file("domain.yaml");
    std::fs::write(&path, domain(40)).expect("written");
    let in_parts = fuzz(&path, &folder.dir(), None, 150, 0x5eed_0001);
    // the edits are blunt (a bracket, a tab, a doubled key), and four in five build on the last: most leave the text
    // no YAML, which is read whole
    assert!(in_parts > 25, "{in_parts} of 150 read in parts");
}

#[test]
fn random_edits_of_the_examples_flows_read_as_whole() {
    let root = examples();
    let (_, flows) = graph_files(&root);
    for (i, dir) in flows.iter().enumerate() {
        for name in ["flow.yaml", "ui.yaml"] {
            let path = format!("{dir}/{name}");
            if std::path::Path::new(&path).exists() {
                fuzz(&path, &root, Some(dir), 40, 0xf10e_0000 + i as u64);
            }
        }
    }
}

/// by hand, on delurio's own graphs: `DELURIO_T0_ROOT=~/delurio/graphs cargo test --release -p delurio-lang --test t0
/// -- --ignored`; DELURIO_T0_ROUNDS edits of each of the six largest files (200), from DELURIO_T0_SEED, and on a
/// failure the text written to DELURIO_T0_DUMP
#[test]
#[ignore]
fn delurio_graphs_read_in_parts_as_whole() {
    let Ok(root) = std::env::var("DELURIO_T0_ROOT") else { return };
    let root = normalize(&root).trim_end_matches('/').to_string();
    let (files, flows) = graph_files(&root);
    let ws = Workspace::on_disk(&root);
    let snap = ws.snapshot();
    let mut t0 = T0::new();
    let mut parts = 0;
    for f in &files {
        if matches!(holds(&mut t0, &snap, f, "as it is"), Read::Parts { .. }) {
            parts += 1;
        }
    }
    for d in &flows {
        load_holds(&mut t0, &snap, d, "as it is");
    }
    eprintln!("{} files, {parts} read in parts; {} flows loaded", files.len(), flows.len());
    let mut largest: Vec<(u64, String)> =
        files.iter().map(|f| (std::fs::metadata(f).map_or(0, |m| m.len()), f.clone())).collect();
    largest.sort();
    let rounds: usize = std::env::var("DELURIO_T0_ROUNDS").ok().and_then(|n| n.parse().ok()).unwrap_or(200);
    let seed: u64 = std::env::var("DELURIO_T0_SEED").ok().and_then(|n| n.parse().ok()).unwrap_or(0xde1_0000);
    for (i, (_, f)) in largest.iter().rev().take(6).enumerate() {
        let dir = std::path::Path::new(f).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        let flow_dir = (f.ends_with("flow.yaml") || f.ends_with("ui.yaml")).then_some(dir.as_str());
        let in_parts = fuzz(f, &root, flow_dir, rounds, seed + i as u64);
        eprintln!("{f}: {rounds} random edits held, {in_parts} read in parts");
    }
}
