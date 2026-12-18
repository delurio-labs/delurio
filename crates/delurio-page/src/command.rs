//! `delurio page`: the page of a graph, or of every graph under a folder and their index, and `--watch` / `--serve`.
//! The port of the page half of cli.ts (navPage, flowPage, treePages, writePages and the page arguments).
//!
//! The pages of a folder are written on several threads, each graph whole on one (its model, its two layouts, its
//! files), and what each says is printed in the folder's order once the graphs before it are done: the lines and the
//! files are those of one graph after the other. One thread per core, at most 8; `DELURIO_PAGE_THREADS=<n>` sets
//! another number (1: one graph after the other on one thread), for a machine with little memory to spare.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

use delurio_core::affected::AFFECTED_USAGE;
use delurio_core::changes::{check_changes, flow_domain};
use delurio_core::check::{CHECK_USAGE, count, graph_dirs};
use delurio_core::coverage::COVERAGE_USAGE;
use delurio_core::diff::DIFF_USAGE;
use delurio_core::error::Error;
use delurio_core::graph::Graph;
use delurio_core::graph::{given, humanize, load, read_error};
use delurio_core::init::INIT_USAGE;
use delurio_core::js;
use delurio_core::kit::Kit;
use delurio_core::kit::{KIT_FONT, resolve_kit};
use delurio_core::lazy::Lazy;
use delurio_core::model::{AssertionResult, Model, model_error};
use delurio_core::nav::{Level, check_goals, findings, load_nav, menu_rows, view_of};
use delurio_core::nodepath::{basename, join2, relative, resolve1};
use delurio_core::openapi_export::OPENAPI_USAGE;
use delurio_core::screen_only::screen_only;
use delurio_core::starts::check_starts_walk;
use delurio_core::story::{main_story_walk, narrate, steps_by_events};
use delurio_core::wireframe::render_screens;

use crate::html::{PageInput, render_page};
use crate::index_page::{IndexEntry, render_index_page};
use crate::mermaid::render_mermaid;
use crate::nav_page::{NavPageInput, render_nav_mermaid, render_nav_page};
use crate::spine::{View, render_spine};
use crate::watch::{Rendered, watch_pages};
use delurio_core::actors::Actors;

/// the usage lines of `page`
pub const PAGE_USAGE: &str = "  delurio page <graph dir | graphs folder> [--out <dir>] [--kit <kit>] [--locale <code>] [--strict] [--watch] [--serve [--port <n>]]
    writes the graph's page: <out>/index.html and its diagram (default out: <graph dir>/viz); on a folder of graphs,
    the page of each at <out>/<its path> and an index of them all at <out>/index.html (default out: <folder>/viz);
    --watch writes them again on every change under the folder; --serve also shows them at http://127.0.0.1:<port>/
    (default 4600) and reloads the open page after each write";

/// the usage of the whole command line, as cli.ts writes it
pub fn usage() -> String {
    [
        "usage:",
        CHECK_USAGE,
        PAGE_USAGE,
        DIFF_USAGE,
        AFFECTED_USAGE,
        COVERAGE_USAGE,
        OPENAPI_USAGE,
        INIT_USAGE,
        "  every command runs the release delurio.yaml pins (SPEC.md §14), fetched once into the user's cache;
    --no-switch runs this one",
    ]
    .join("\n")
}

fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    let i = args.iter().position(|a| a == name)?;
    args.get(i + 1).map(String::as_str)
}

fn has(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

/// what a page says, in order: `console.log` lines (stdout) and `console.error` lines (stderr), printed when it is
/// its turn
#[derive(Default)]
struct Said(Vec<(bool, String)>);

impl Said {
    fn out(&mut self, line: String) {
        self.0.push((false, line));
    }
    fn err(&mut self, line: String) {
        self.0.push((true, line));
    }
    fn print(self) {
        use std::io::Write;
        let (stdout, stderr) = (std::io::stdout(), std::io::stderr());
        for (to_err, line) in self.0 {
            // a closed pipe drops the rest, as Node's console does
            let _ = if to_err { writeln!(stderr.lock(), "{line}") } else { writeln!(stdout.lock(), "{line}") };
        }
    }
}

struct Paged {
    code: i32,
    entry: IndexEntry,
}

/// `mkdirSync(out, { recursive: true })`: a folder that cannot be made fails the write after it
fn make_dir(out: &str) {
    let _ = std::fs::create_dir_all(out);
}

/// `writeFileSync(path, text)`; a file that cannot be written (the TS crashed on it) is a load error of the graph
fn write(path: &str, text: &str) -> Result<(), Error> {
    std::fs::write(path, text).map_err(|e| Error::graph(read_error(&e, path), None))
}

fn nav_page(dir: &str, out: &str, args: &[String], said: &mut Said) -> Result<Paged, Error> {
    let loaded = load_nav(dir, flag(args, "--locale"))?;
    let (g, warnings) = (&loaded.g, &loaded.warnings);
    let views = g.personas.iter().map(|p| view_of(g, p)).collect::<Result<Vec<_>, _>>()?;
    let rows = menu_rows(g, &views)?;
    let goals = check_goals(g, &views);
    let found = findings(g, &views, &goals)?;
    make_dir(out);
    let page = render_nav_page(&NavPageInput {
        g,
        views: &views,
        rows: &rows,
        goals: &goals,
        found: &found,
        repo: None,
        warnings,
    });
    write(&join2(out, "index.html"), &page)?;
    write(&join2(out, "nav.mmd"), &render_nav_mermaid(g))?;
    let problems = found.iter().filter(|f| f.level == Level::Problem).count();
    said.out(format!(
        "{}: {}, {} to move, {} {} of user; {}, {}",
        g.id,
        count(g.pages.len(), "page"),
        count(g.specs.len(), "way"),
        g.personas.len(),
        if g.personas.len() == 1 { "kind" } else { "kinds" },
        count(problems, "problem"),
        count(found.len() - problems, "note")
    ));
    for w in warnings {
        said.err(format!("warning: {w}"));
    }
    Ok(Paged {
        code: if has(args, "--strict") && (!warnings.is_empty() || problems > 0) { 2 } else { 0 },
        entry: IndexEntry {
            path: String::new(),
            kind: "nav",
            id: Some(g.id.clone()),
            title: format!("{}: where people go", g.title),
            status: Some(g.status.clone()),
            holds: 0,
            total: problems,
            warnings: warnings.clone(),
            error: None,
        },
    })
}

fn flow_page(dir: &str, out: &str, args: &[String], said: &mut Said) -> Result<Paged, Error> {
    let warnings: RefCell<Vec<String>> = RefCell::new(Vec::new());
    let warn = |m: &str| {
        let mut w = warnings.borrow_mut();
        if !w.iter().any(|x| x == m) {
            w.push(m.to_string());
        }
    };
    let g = load(dir)?;
    let kit = resolve_kit(dir, g.ui().kit(), flag(args, "--kit"))?;
    let model = Model::new(g.flow.clone());
    // the walk `check` makes: a situation that differs from one walked only in the variables only the screens read is
    // not walked again (SPEC.md §2), which keeps the first situation of every finding and every way and state the flow
    // takes, and keeps a flow with many such variables from outgrowing the machine
    let tutorial = join2(dir, "tutorial.yaml");
    let tutorial_text = if exists(&tutorial) { std::fs::read_to_string(&tutorial).ok() } else { None };
    let folded = screen_only(&g, &model, tutorial_text.as_deref());
    // a lazy walk whose page fails is walked again from every start, so that what fails is said as that walk says it;
    // the warnings the failed one gave are taken back
    let mark = warnings.borrow().len();
    let walked = match page_walked(&g, &model, kit.as_ref(), &folded, out, true, &warn) {
        Ok(w) => w,
        Err(_) => {
            warnings.borrow_mut().truncate(mark);
            page_walked(&g, &model, kit.as_ref(), &folded, out, false, &warn)?
        }
    };
    let Walked { pairs, starts, lazy, assertions } = walked;
    let violated: Vec<&str> = assertions.iter().filter(|a| a.violation.is_some()).map(|a| a.id.as_str()).collect();
    let id = g.flow().id_text();
    said.out(format!(
        "{id}: {}, {} from {}{}, {}/{} assertions hold",
        count(g.flow().state_names().len(), "state"),
        count(pairs, "configuration"),
        count(starts, "start"),
        match (folded.is_empty(), lazy) {
            (true, false) => String::new(),
            (true, true) => " (each standing for every starting value not read on the way to it)".to_string(),
            (false, false) => format!(" (told apart by all but {}, only the screens read)", count(folded.len(), "variable")),
            (false, true) => format!(
                " (told apart by all but {}, only the screens read, each standing for every starting value not read on the way to it)",
                count(folded.len(), "variable")
            ),
        },
        assertions.len() - violated.len(),
        assertions.len()
    ));
    for a in &violated {
        said.out(format!("  violated: {a}"));
    }
    let warnings = warnings.into_inner();
    for w in &warnings {
        said.err(format!("warning: {w}"));
    }
    Ok(Paged {
        code: if has(args, "--strict") && (!violated.is_empty() || !warnings.is_empty()) { 2 } else { 0 },
        entry: IndexEntry {
            path: String::new(),
            kind: "flow",
            id: Some(id),
            title: given(&g.flow, "title").map_or_else(|| humanize(&g.flow().id_text()), js::to_js_string),
            status: given(&g.flow, "status").map(js::to_js_string),
            holds: assertions.len() - violated.len(),
            total: assertions.len(),
            warnings,
            error: None,
        },
    })
}

/// what a flow's page says of its walk
struct Walked {
    pairs: usize,
    starts: usize,
    lazy: bool,
    assertions: Vec<AssertionResult>,
}

/// a flow's page from its walk, lazy (`delurio_core::lazy`) or from every start apart: the page, its diagram and the
/// warnings, in the order `check` gives them
fn page_walked(
    g: &Graph,
    model: &Model,
    kit: Option<&Kit>,
    folded: &[usize],
    out: &str,
    lazy: bool,
    warn: &dyn Fn(&str),
) -> Result<Walked, Error> {
    let ex = if lazy { Lazy::walk(model, folded)? } else { Lazy::every(model, folded)? };
    let assertions = delurio_core::lazy::check_assertions(model, &ex)?;
    let finals = delurio_core::lazy::final_paths(model, &ex);
    let declared = match g.flow().main() {
        None => None,
        Some(m) => steps_by_events(model, m)?,
    };
    if g.flow().main().is_some() && declared.is_none() {
        warn("the declared main story cannot be walked: an event is not possible where it is sent");
    }
    let main_steps = match declared {
        Some(steps) => Some(steps),
        None => match main_story_walk(g, model, &ex) {
            Ok(found) => found.map(|f| delurio_core::lazy::steps_to(model, &ex, &f)).transpose()?,
            Err(_) => return Err(model_error("the main story is not told over the lazy walk", None)),
        },
    };
    let main = main_steps.as_ref().map(|s| narrate(g, model, s));
    // the domain is looked up once: `checkChanges(g)` and the page each looked it up, and found the same; the diagram
    // draws a step by one of its actors in the actor's kind, with its title (SPEC.md §5, Actors)
    let domain = flow_domain(g, None);
    let actors = Actors::of(domain.as_ref());
    let spine_main = render_spine(g, &ex.ex, View::Main, main_steps.as_deref(), &actors)?;
    let spine_full = render_spine(g, &ex.ex, View::Full, main_steps.as_deref(), &actors)?;
    let screens = render_screens(g, &mut |m| warn(m), kit);
    // a font file the kit lists that cannot be embedded: the page is drawn without it (SPEC.md §8)
    for f in kit.iter().flat_map(|k| &k.findings).filter(|f| f.rule == KIT_FONT) {
        warn(&f.message);
    }
    let hand_overs = check_starts_walk(g, model, &ex)?;
    for h in &hand_overs {
        for p in &h.problems {
            warn(&format!("{} starts {}: {p}", h.from, h.flow));
        }
    }
    for p in check_changes(g, || domain.clone()).map(|c| c.problems).unwrap_or_default() {
        warn(&p);
    }
    make_dir(out);
    let page = render_page(&PageInput {
        g,
        m: model,
        lz: &ex,
        assertions: &assertions,
        finals: &finals,
        main: main.as_ref(),
        spine_main: &spine_main,
        spine_full: &spine_full,
        screens: &screens,
        kit,
        hand_overs: &hand_overs,
        domain: domain.as_ref(),
        folded: folded.len(),
    })?;
    write(&join2(out, "index.html"), &page)?;
    write(&join2(out, "flow.mmd"), &render_mermaid(g, &ex.ex))?;
    Ok(Walked { pairs: ex.len(), starts: ex.ex.starts, lazy: ex.is_lazy(), assertions })
}

fn exists(path: &str) -> bool {
    std::path::Path::new(path).exists()
}

fn is_graph(dir: &str) -> bool {
    exists(&join2(dir, "flow.yaml")) || exists(&join2(dir, "nav.yaml"))
}

struct Written {
    code: i32,
    message: String, // why a graph could not be loaded, when one could not
}

/// `err.message.split('\n')[0].replace(/:$/, '')`: the first line of a load error, without a colon at its end
fn said_of(err: &Error) -> String {
    let first = err.first_line();
    first.strip_suffix(':').unwrap_or(first).to_string()
}

/// how many graphs are written at once: one per core, at most 8 (each holds its model and its own elkjs), or
/// `DELURIO_PAGE_THREADS`
fn jobs(graphs: usize) -> usize {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let cores = std::env::var("DELURIO_PAGE_THREADS").ok().and_then(|n| n.parse().ok()).unwrap_or(cores);
    cores.clamp(1, 8).min(graphs.max(1))
}

// the stack a page is written on: elkjs may recurse deeply in QuickJS, whose own limit is 64 MB (elk.rs)
const STACK: usize = 256 * 1024 * 1024;

/// one graph of a folder: its page written, and what it says
fn one_page(dir: &str, root: &str, out: &str, args: &[String]) -> (String, bool, Said, Result<Paged, Error>) {
    let path = relative(root, dir);
    let nav = !exists(&join2(dir, "flow.yaml"));
    let target = join2(out, &path);
    let mut said = Said::default();
    let paged = if nav { nav_page(dir, &target, args, &mut said) } else { flow_page(dir, &target, args, &mut said) };
    (path, nav, said, paged)
}

/// every graph of the folder written, each on a thread of its own, `each` given them in the folder's order
fn each_page(
    dirs: &[String],
    root: &str,
    out: &str,
    args: &[String],
    mut each: impl FnMut(String, bool, Said, Result<Paged, Error>),
) {
    let next = AtomicUsize::new(0);
    let (tx, rx) = mpsc::channel();
    std::thread::scope(|s| {
        for _ in 0..jobs(dirs.len()) {
            let tx = tx.clone();
            let next = &next;
            let spawned = std::thread::Builder::new().stack_size(STACK).spawn_scoped(s, move || {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    let Some(dir) = dirs.get(i) else { break };
                    if tx.send((i, one_page(dir, root, out, args))).is_err() {
                        break;
                    }
                }
            });
            if spawned.is_err() {
                break;
            }
        }
        drop(tx);
        let mut done = BTreeMap::new();
        let mut want = 0;
        for (i, page) in rx {
            done.insert(i, page);
            while let Some((path, nav, said, paged)) = done.remove(&want) {
                each(path, nav, said, paged);
                want += 1;
            }
        }
        // a thread that could not be started leaves its graphs to this one
        while want < dirs.len() {
            let (path, nav, said, paged) = one_page(&dirs[want], root, out, args);
            each(path, nav, said, paged);
            want += 1;
        }
    });
}

// every graph under the folder, each into <out>/<its path>, and the index of them all. A graph that cannot be loaded
// is listed as such and the rest are still written: exit 1 when one cannot be loaded, else 2 under --strict when one
// would fail on its own, else 0.
fn tree_pages(root: &str, out: &str, args: &[String]) -> Written {
    let dirs = graph_dirs(root);
    if dirs.is_empty() {
        let message =
            format!("{root} is not a graph and holds none: there is no flow.yaml or nav.yaml in it or under it");
        eprintln!("error: {message}");
        return Written { code: 1, message };
    }
    let mut entries: Vec<IndexEntry> = Vec::new();
    let mut broken = false;
    let mut failing = false;
    each_page(&dirs, root, out, args, |path, nav, mut said, paged| {
        match paged {
            Ok(Paged { code, mut entry }) => {
                entry.path = path;
                entries.push(entry);
                failing |= code != 0;
            }
            Err(err) => {
                broken = true;
                let message = said_of(&err);
                said.err(format!("error: {path}: {message}"));
                entries.push(IndexEntry {
                    path: path.clone(),
                    kind: if nav { "nav" } else { "flow" },
                    id: None,
                    title: path,
                    status: None,
                    holds: 0,
                    total: 0,
                    warnings: Vec::new(),
                    error: Some(message),
                });
            }
        }
        said.print();
    });
    make_dir(out);
    let index = join2(out, "index.html");
    if let Err(err) = write(&index, &render_index_page(&basename(&resolve1(root)), &entries)) {
        eprintln!("error: {}", err.message);
        return Written { code: 1, message: err.message };
    }
    let written = entries.iter().filter(|e| e.error.is_none()).count();
    println!("wrote {index} and the pages of {} under {out}", count(written, "graph"));
    let first_error = entries.iter().find(|e| e.error.is_some());
    Written {
        code: if broken {
            1
        } else if failing {
            2
        } else {
            0
        },
        message: first_error.map_or_else(String::new, |e| format!("{}: {}", e.path, e.error.as_deref().unwrap_or(""))),
    }
}

// one graph's page, or the pages of every graph under the folder
fn write_pages(dir: &str, out: &str, args: &[String]) -> Written {
    if !is_graph(dir) {
        return tree_pages(dir, out, args);
    }
    let flow = exists(&join2(dir, "flow.yaml"));
    let mut said = Said::default();
    let paged =
        on_big_stack(|| if flow { flow_page(dir, out, args, &mut said) } else { nav_page(dir, out, args, &mut said) });
    said.print();
    match paged {
        Ok(Paged { code, .. }) => {
            println!(
                "wrote {} and {}",
                join2(out, "index.html"),
                join2(out, if flow { "flow.mmd" } else { "nav.mmd" })
            );
            Written { code, message: String::new() }
        }
        Err(err) => {
            let message = said_of(&err);
            eprintln!("error: {message}");
            Written { code: 1, message }
        }
    }
}

/// `f` run on a thread with the stack a layout may need
fn on_big_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| match std::thread::Builder::new().stack_size(STACK).spawn_scoped(s, f) {
        Ok(h) => h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)),
        Err(e) => {
            eprintln!("error: no thread can be started to write the page: {e}");
            std::process::exit(1)
        }
    })
}

/// `Number(s)` of what `--port` is given: blank is 0, a decimal, `Infinity` or a 0x / 0o / 0b integer, else NaN
fn number_of(s: &str) -> f64 {
    let t = js::trim(s);
    if t.is_empty() {
        return 0.0;
    }
    let radix = |digits: &str, radix: u32| {
        if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
            return f64::NAN;
        }
        digits.chars().fold(0.0, |n, c| n * f64::from(radix) + f64::from(c.to_digit(radix).unwrap_or(0)))
    };
    match t.get(..2) {
        Some("0x" | "0X") => return radix(&t[2..], 16),
        Some("0o" | "0O") => return radix(&t[2..], 8),
        Some("0b" | "0B") => return radix(&t[2..], 2),
        _ => {}
    }
    match t {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    if !t.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-')) {
        return f64::NAN;
    }
    t.parse::<f64>().unwrap_or(f64::NAN)
}

/// `delurio page <args>`
pub fn page_main(rest: &[String]) -> i32 {
    let with_value = ["--out", "--kit", "--locale", "--port"];
    let dir = rest
        .iter()
        .enumerate()
        .find(|(i, a)| !a.starts_with("--") && !(*i > 0 && with_value.contains(&rest[i - 1].as_str())))
        .map(|(_, a)| a.as_str());
    let Some(dir) = dir else {
        eprintln!("{}", usage());
        return 1;
    };
    if !std::path::Path::new(dir).is_dir() {
        eprintln!("error: {dir} is not a folder");
        return 1;
    }
    let out = resolve1(&flag(rest, "--out").map_or_else(|| join2(dir, "viz"), str::to_string));
    let first = write_pages(dir, &out, rest);
    let serve = has(rest, "--serve");
    if !serve && !has(rest, "--watch") {
        return first.code;
    }
    let port = flag(rest, "--port").map_or(4600.0, number_of);
    if port.fract() != 0.0 || !(1.0..=65535.0).contains(&port) {
        eprintln!("error: --port is a port number, not {}", flag(rest, "--port").unwrap_or("undefined"));
        return 1;
    }
    watch_pages(
        dir,
        &out,
        || {
            let again = write_pages(dir, &out, rest);
            Rendered { ok: again.code != 1, message: again.message }
        },
        if serve { Some(port as u16) } else { None },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_port_as_number_reads_it() {
        // node -e "for (const s of ['4600', ' 80 ', '0x10', '1e3', '', 'abc', '12.5', '-1']) console.log(Number(s))"
        assert_eq!(number_of("4600"), 4600.0);
        assert_eq!(number_of(" 80 "), 80.0);
        assert_eq!(number_of("0x10"), 16.0);
        assert_eq!(number_of("1e3"), 1000.0);
        assert_eq!(number_of(""), 0.0);
        assert!(number_of("abc").is_nan());
        assert_eq!(number_of("12.5"), 12.5);
        assert_eq!(number_of("-1"), -1.0);
    }

    // A page of 24 disclosures, each a variable only the screens read: walked whole, 2^24 situations (16 million,
    // beyond what a page may hold), walked as check walks it, one (SPEC.md §2). The page is written, and its count
    // says how it walked.
    #[test]
    fn a_page_walks_a_flow_as_check_does() {
        let dir = std::env::temp_dir().join(format!("delurio-page-folded-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("catalog")).expect("the folder is made");
        let n = 24;
        let mut flow =
            String::from("schema: delurio-graph/0\nkind: flow\nid: demo.disclosures\ninitial: page\ncontext:\n");
        let mut effects = String::from("effects:\n");
        let mut on = String::from("states:\n  page:\n    on:\n      LEAVE: left\n");
        let mut nodes = String::from(
            "nodes:\n  page: { type: page, component: Page, role: main, name: { literal: Page }, in: [page] }\n",
        );
        for i in 0..n {
            flow.push_str(&format!("  open{i}: {{ values: [false, true], initial: false }}\n"));
            effects.push_str(&format!(
                "  show{i}: {{ set: {{ open{i}: true }} }}\n  hide{i}: {{ set: {{ open{i}: false }} }}\n"
            ));
            on.push_str(&format!(
                "      TOGGLE{i}: [{{ guard: \"not open{i}\", target: page, effect: [show{i}] }}, {{ target: page, effect: [hide{i}] }}]\n"
            ));
            nodes.push_str(&format!(
                "  more{i}: {{ type: action, component: Button, role: button, text: {{ literal: More }}, in: [page], emits: TOGGLE{i} }}\n  words{i}: {{ type: text, component: Text, text: {{ literal: Words }}, in: [page], when: open{i} }}\n"
            ));
        }
        on.push_str("  left: { type: final, leavesPage: true }\n");
        let flow = format!("{flow}{effects}{on}");
        let ui = format!(
            "schema: delurio-graph/0\nkind: ui\nid: demo.disclosures\nflow: demo.disclosures\ncatalog: catalog/en.json\n{nodes}"
        );
        std::fs::write(dir.join("flow.yaml"), flow).expect("flow.yaml is written");
        std::fs::write(dir.join("ui.yaml"), ui).expect("ui.yaml is written");
        std::fs::write(dir.join("catalog/en.json"), "{}").expect("the catalog is written");
        let (d, out) = (dir.to_string_lossy().to_string(), dir.join("viz").to_string_lossy().to_string());
        let mut said = Said::default();
        let paged = flow_page(&d, &out, &[], &mut said);
        assert!(paged.is_ok(), "{:?}", paged.err());
        let lines: Vec<&str> = said.0.iter().map(|(_, l)| l.as_str()).collect();
        assert_eq!(
            lines.first().copied(),
            Some(
                "demo.disclosures: 2 states, 2 configurations from 1 start (told apart by all but 24 variables, only the screens read), 0/0 assertions hold"
            )
        );
        let page = std::fs::read_to_string(dir.join("viz/index.html")).expect("the page is written");
        assert!(page.contains(
            "in all 2 situations the model can reach (told apart by all but 24 variables, which only the screens read)"
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// a flow's page and its diagram, walked lazily or from every start, with the warnings it gave; the counts of
    /// situations taken out, as the two walks count differently and each says how it counts
    fn paged(dir: &str, out: &str, lazy: bool) -> (String, String, Vec<String>) {
        let warnings: RefCell<Vec<String>> = RefCell::new(Vec::new());
        let warn = |m: &str| warnings.borrow_mut().push(m.to_string());
        let g = load(dir).expect("the flow loads");
        let kit = resolve_kit(dir, g.ui().kit(), None).expect("the kit");
        let model = Model::new(g.flow.clone());
        let tutorial = std::fs::read_to_string(join2(dir, "tutorial.yaml")).ok();
        let folded = screen_only(&g, &model, tutorial.as_deref());
        let walked = page_walked(&g, &model, kit.as_ref(), &folded, out, lazy, &warn);
        assert!(walked.is_ok(), "{dir}: {:?}", walked.err());
        let counts =
            regex::Regex::new(r#"<td class="mono">\d+ of \d+</td>|<p>These hold in all [^<]*"#).expect("a regex");
        let page = std::fs::read_to_string(join2(out, "index.html")).expect("the page is written");
        let mmd = std::fs::read_to_string(join2(out, "flow.mmd")).expect("the diagram is written");
        (counts.replace_all(&page, "").into_owned(), mmd, warnings.into_inner())
    }

    // The page of a flow walked lazily, as `page` walks it, is the page of the walk from every start but for its
    // counts of situations: the examples, and each with its main story left out, which the page then finds itself.
    #[test]
    fn a_page_walked_lazily_is_the_page_of_every_start() {
        let root = std::env::temp_dir().join(format!("delurio-page-lazy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let examples = std::fs::canonicalize(format!("{}/../../examples", env!("CARGO_MANIFEST_DIR")))
            .expect("the examples")
            .to_string_lossy()
            .to_string();
        // a copy of the examples, so that each flow's kit and the flows it starts are where it looks for them
        let bare_root = root.join("examples");
        copy_dir(std::path::Path::new(&examples), &bare_root);
        let mut lazily = 0;
        for d in graph_dirs(&examples) {
            if !exists(&join2(&d, "flow.yaml")) {
                continue;
            }
            let g = load(&d).expect("the flow loads");
            let model = Model::new(g.flow.clone());
            if Lazy::walk(&model, &[]).is_ok_and(|lz| lz.is_lazy()) {
                lazily += 1;
            }
            let full = std::fs::canonicalize(&d).expect("the folder").to_string_lossy().to_string();
            let rel = full.trim_start_matches(&examples).trim_start_matches('/');
            let name = rel.replace('/', "-");
            // the example, and the example with no main story
            let copy = bare_root.join(rel);
            let flow = std::fs::read_to_string(copy.join("flow.yaml")).expect("flow.yaml");
            let mut kept: Vec<&str> = Vec::new();
            let mut in_main = false;
            for line in flow.lines() {
                if line.starts_with("main:") {
                    in_main = true;
                    continue;
                }
                if in_main && line.starts_with(' ') {
                    continue;
                }
                in_main = false;
                kept.push(line);
            }
            std::fs::write(copy.join("flow.yaml"), kept.join("\n") + "\n").expect("flow.yaml is written");
            for dir in [d.clone(), copy.to_string_lossy().to_string()] {
                let bare = if dir == d { "" } else { "-bare" };
                let at = |k: &str| root.join("out").join(format!("{name}{bare}-{k}")).to_string_lossy().to_string();
                let lazy = paged(&dir, &at("lazy"), true);
                let every = paged(&dir, &at("every"), false);
                assert_eq!(lazy.2, every.2, "{dir}: the warnings");
                assert_eq!(lazy.1, every.1, "{dir}: the diagram");
                assert_eq!(lazy.0, every.0, "{dir}: the page");
            }
        }
        assert!(lazily >= 4, "{lazily} examples walked lazily");
        let _ = std::fs::remove_dir_all(&root);
    }

    fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).expect("the folder is made");
        for e in std::fs::read_dir(from).expect("the folder is read").flatten() {
            let target = to.join(e.file_name());
            if e.path().is_dir() {
                copy_dir(&e.path(), &target);
            } else {
                std::fs::copy(e.path(), target).expect("the file is copied");
            }
        }
    }

    #[test]
    fn the_first_line_of_an_error() {
        let e = Error::graph("flow.yaml cannot be read:\nmore", None);
        assert_eq!(said_of(&e), "flow.yaml cannot be read");
    }
}
