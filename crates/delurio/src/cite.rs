//! `delurio cite`: the clause a citation names, as the graph has it now (SPEC.md §16, Asking for a clause). What a
//! citation names, its text, digest and steps are `delurio_core::cite`; here are the command line, the commit that has
//! the same clause, the two ways it is written, and the reading that is kept.

use std::io::Write;
use std::path::Path;
use std::sync::Arc;

use delurio_core::cite::clause::{self, Index, Place, Step};
use delurio_core::cite::graphs::{Graphs, Miss, Named};
use delurio_core::cite::{Mention, argument, mentions};
use delurio_core::config::shown;
use delurio_core::js::{self, Object, Value};
use delurio_core::nodepath::{basename, dirname};
use delurio_core::sources::{self, Overlay, Sources};
use delurio_core::yaml::parsing_once;
use delurio_record::{Clause, Read, ReadHow, Readings, session};

use crate::affected::{git, git_text};

pub const CITE_USAGE: &str = "  delurio cite <citation>... [--graphs <folder>]... [--session <id>] [--json]
    gives the part of a graph each citation names, as the graph has it now: its place, its text, its digest and the
    steps it leads to. A citation is one argument: \"F(<flow>) <name>\", D:<action>.<REFUSAL>, N:<page> (SPEC.md §16);
    keeps on this machine that the session read it; exit 0 all given, 1 it cannot run, 2 one names nothing or two things";

struct Asked {
    citations: Vec<String>,
    graphs: Vec<String>,
    session: Option<String>,
    json: bool,
}

fn asked(args: &[String]) -> Result<Asked, String> {
    let mut out = Asked { citations: Vec::new(), graphs: Vec::new(), session: None, json: false };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().cloned().ok_or_else(|| format!("{arg} is given no value"));
        match arg.as_str() {
            "--graphs" => out.graphs.push(value()?),
            "--session" => out.session = Some(value()?),
            "--json" => out.json = true,
            flag if flag.starts_with("--") => return Err(format!("{flag} is no option of cite")),
            citation => out.citations.push(citation.to_string()),
        }
    }
    if out.citations.is_empty() {
        return Err("no citation is given".to_string());
    }
    if out.graphs.is_empty() {
        return Err("no graphs: name their folder with --graphs, or in delurio.yaml (SPEC.md §14)".to_string());
    }
    if let Some(not) = out.graphs.iter().find(|g| !Path::new(g).is_dir()) {
        return Err(format!("{not} is not a folder"));
    }
    Ok(out)
}

/// why an argument is not given: why, and what to write in its place
struct NotGiven {
    why: String,
    nearest: Vec<String>,
}

/// a clause with everything `cite` says of it
struct Given {
    named: Named,
    places: Vec<Place>,
    messages: Object,
    digest: String,
    /// the commit the checkout is at, where it has the same clause
    commit: Option<String>,
    steps: Vec<Step>,
}

/// a whole flow or a section, as an index
struct Listed {
    named: Named,
    places: Vec<Place>,
    commit: Option<String>,
    index: Index,
}

enum Answer {
    Clause(Box<Given>),
    Index(Box<Listed>),
    Not(NotGiven),
}

/// what became of the readings
enum Reading {
    /// kept, for this session
    Kept(String),
    /// no session asked: nothing is kept, and nothing is missing
    NoSession,
    Failed(String),
}

/// the commit the checkout of `file` is at
fn head_of(file: &str) -> Option<String> {
    git_text(&dirname(file), &["rev-parse", "--verify", "HEAD"]).map(|h| h.trim().to_string())
}

/// the commit the checkout is at, where the part is the same in it, whatever else of its files changed
pub(crate) fn commit_of(named: &Named, graphs: &Graphs) -> Option<String> {
    let files = named.graph.files();
    let head = head_of(files.first()?)?;
    let mut then = Overlay::on_disk();
    for file in &files {
        let at = format!("{head}:./{}", basename(file));
        match git(&dirname(file), &["show", &at]) {
            Some(bytes) => then.put(file, String::from_utf8_lossy(&bytes).into_owned()),
            None => then.delete(file),
        }
    }
    let then: Arc<dyn Sources> = Arc::new(then);
    let hit = sources::reading(then, || graphs.reread(named))?;
    (hit.value == named.hit.value).then_some(head)
}

fn answer(text: &str, graphs: &Graphs, unread: &mut Vec<String>) -> Result<Answer, String> {
    let not = |why: String, nearest: Vec<String>| Ok(Answer::Not(NotGiven { why, nearest }));
    let Some(cited) = argument(text) else {
        if let [Mention { cited: None, text: line, .. }] = mentions(text).as_slice()
            && *line == text.trim()
        {
            return not("cites a line, which the next change moves: cite the part by its name".to_string(), Vec::new());
        }
        let forms = "is no citation: write F(<flow>), \"F(<flow>) <name>\", D:<name> or N:<name>, each one argument";
        return not(forms.to_string(), Vec::new());
    };
    let named = match graphs.find(&cited) {
        Ok(Some(named)) => named,
        Ok(None) => return not("is a pattern, which names no one part".to_string(), Vec::new()),
        Err(Miss::Unreadable(why)) => return Err(why),
        Err(miss) => {
            let why = miss.said();
            let (Miss::Unknown { nearest, .. } | Miss::Ambiguous { spellings: nearest, .. }) = miss else {
                return Err(why);
            };
            return not(why, nearest);
        }
    };
    let places = clause::places(&named);
    let commit = commit_of(&named, graphs);
    if named.hit.kind.is_index() {
        let index = clause::index(&named);
        return Ok(Answer::Index(Box::new(Listed { named, places, commit, index })));
    }
    let (steps, not_read) = clause::steps(&named, graphs);
    for line in not_read {
        if !unread.contains(&line) {
            unread.push(line);
        }
    }
    let (messages, digest) = (clause::messages_of(&named), clause::digest(&named));
    Ok(Answer::Clause(Box::new(Given { named, places, messages, digest, commit, steps })))
}

fn keep(given: &[&Given], asked: Option<&str>) -> Reading {
    let readings = Readings::of_environment();
    let Some(session) = session(asked) else {
        // an old record is erased all the same; one that cannot be is no failure of a run that keeps nothing
        let _ = readings.and_then(|r| r.erase_old());
        return Reading::NoSession;
    };
    let of = |g: &&Given| {
        let (graph, kind) = (g.named.graph.id.clone(), g.named.hit.kind.as_str().to_string());
        Read { clause: Clause { graph, kind, name: g.named.hit.name.clone() }, digest: g.digest.clone() }
    };
    let read: Vec<Read> = given.iter().map(of).collect();
    match readings.and_then(|r| r.keep(&session, ReadHow::Asked, &read)) {
        Ok(()) => Reading::Kept(session),
        Err(e) => Reading::Failed(e.to_string()),
    }
}

/// a text's lines two spaces in, whatever its own indent
fn indented(text: &str) -> String {
    let lead = |l: &str| l.len() - l.trim_start_matches(' ').len();
    let own = text.lines().filter(|l| !l.trim().is_empty()).map(lead).min().unwrap_or_default();
    text.lines().map(|l| format!("  {}", l.get(own..).unwrap_or_default()).trim_end().to_string() + "\n").collect()
}

fn at(p: &Place) -> String {
    format!("{}:{}\n", shown(".", &p.file), p.line)
}

fn head_line(citation: &str, named: &Named) -> String {
    let what = if named.hit.kind.as_str() == "flow" {
        format!("the flow {}", named.graph.id)
    } else {
        format!("{} of {}", named.hit.kind.with_article(), named.graph.id)
    };
    format!("{}: {what}\n", citation.trim())
}

fn clause_text(citation: &str, g: &Given, reading: &Reading) -> String {
    let mut out = head_line(citation, &g.named);
    let several = g.places.len() > 1;
    if !several {
        out.extend(g.places.iter().map(at));
    }
    let short = |s: &str, n: usize| s.chars().take(n).collect::<String>();
    let committed = match &g.commit {
        Some(c) => format!("as committed in {}", short(c, 8)),
        None => "not committed".to_string(),
    };
    out += &format!("text sha256:{}…{}, {committed}\n", short(&g.digest, 8), &g.digest[g.digest.len() - 8..]);
    // the states of the clause's own flow by their names, those of others by their flow too
    let own = g.named.graph.id.as_str();
    let step = |s: &Step| if s.flow == own { s.state.clone() } else { format!("F({}) `{}`", s.flow, s.state) };
    let steps: Vec<String> = g.steps.iter().map(step).collect();
    out += &format!("steps: {}\n", if steps.is_empty() { "none known".to_string() } else { steps.join(", ") });
    for p in &g.places {
        out.push('\n');
        if several {
            out += &at(p);
        }
        out += &indented(&p.text);
    }
    if !g.messages.is_empty() {
        out += "\nmessages:\n";
        for (key, message) in g.messages.iter() {
            out += &format!("  {key}: {}\n", js::stringify(message));
        }
    }
    match reading {
        Reading::Kept(session) => out += &format!("\nreading kept for session {}\n", short(session, 8)),
        Reading::NoSession => {}
        Reading::Failed(why) => out += &format!("\nreading not kept: {why}\n"),
    }
    out
}

fn index_text(citation: &str, listed: &Listed) -> String {
    let mut out = head_line(citation, &listed.named);
    out.extend(listed.places.iter().map(at));
    if let Some(title) = &listed.index.title {
        out += &format!("title: {title}\n");
    }
    for (kind, names) in &listed.index.parts {
        out += &format!("{kind}: {}\n", names.join(", "));
    }
    out
}

fn list<T>(items: impl IntoIterator<Item = T>, each: impl Fn(T) -> Value) -> Value {
    Value::Array(items.into_iter().map(each).collect())
}

fn object<const N: usize>(entries: [(&str, Value); N]) -> Value {
    Value::Object(entries.into_iter().collect())
}

fn json_of(citation: &str, answer: &Answer, reading: &Reading) -> Value {
    let words = |names: &[String]| list(names, |n| n.as_str().into());
    let mut out = Object::new();
    out.insert("citation", citation.into());
    let mut named_as = |named: &Named, places: Value, messages: &Object, commit: &Option<String>| {
        out.insert("graph", named.graph.id.as_str().into());
        out.insert("kind", named.hit.kind.as_str().into());
        out.insert("name", named.hit.name.as_str().into());
        out.insert("places", places);
        out.insert("messages", Value::Object(messages.clone()));
        out.insert("commit", commit.as_deref().map_or(Value::Null, Value::from));
    };
    let place = |p: &Place, text: bool| {
        let mut o = Object::new();
        o.insert("file", shown(".", &p.file).into());
        o.insert("line", p.line.into());
        o.insert("endLine", p.end_line.into());
        if text {
            o.insert("text", p.text.as_str().into());
        }
        Value::Object(o)
    };
    match answer {
        Answer::Not(not) => {
            out.insert("error", not.why.as_str().into());
            out.insert("nearest", words(&not.nearest));
        }
        Answer::Index(listed) => {
            let Listed { named, places, commit, index } = &**listed;
            named_as(named, list(places, |p| place(p, false)), &Object::new(), commit);
            out.insert("title", index.title.as_deref().map_or(Value::Null, Value::from));
            let parts: Object = index.parts.iter().map(|(kind, names)| (*kind, words(names))).collect();
            out.insert("parts", Value::Object(parts));
        }
        Answer::Clause(g) => {
            named_as(&g.named, list(&g.places, |p| place(p, true)), &g.messages, &g.commit);
            out.insert("digest", g.digest.as_str().into());
            let step = |s: &Step| object([("flow", s.flow.as_str().into()), ("state", s.state.as_str().into())]);
            out.insert("steps", list(&g.steps, step));
            let read = match reading {
                Reading::Kept(_) => object([("kept", true.into())]),
                Reading::NoSession => object([("kept", false.into()), ("why", "no session asked".into())]),
                Reading::Failed(why) => object([("kept", false.into()), ("why", why.as_str().into())]),
            };
            out.insert("read", read);
        }
    }
    Value::Object(out)
}

/// `delurio cite <args>`: the exit code
pub fn cite_main(args: &[String]) -> i32 {
    let asked = match asked(args) {
        Ok(asked) => asked,
        Err(why) => {
            eprintln!("delurio cite: {why}\nusage:\n{CITE_USAGE}");
            return 1;
        }
    };
    parsing_once(|| cite(&asked))
}

fn cite(asked: &Asked) -> i32 {
    let graphs = Graphs::under(&asked.graphs, true);
    if graphs.is_empty() {
        eprintln!("delurio cite: no graph is under {}", asked.graphs.join(", "));
        return 1;
    }
    let mut unread = Vec::new();
    let answers: Result<Vec<(&String, Answer)>, String> =
        asked.citations.iter().map(|c| Ok((c, answer(c, &graphs, &mut unread)?))).collect();
    let answers = match answers {
        Ok(answers) => answers,
        Err(why) => {
            eprintln!("{why}");
            return 1;
        }
    };
    for line in &unread {
        eprintln!("delurio cite: note: a flow is not read for steps: {line}");
    }
    let given: Vec<&Given> =
        answers.iter().filter_map(|(_, a)| if let Answer::Clause(g) = a { Some(&**g) } else { None }).collect();
    let reading = &keep(&given, asked.session.as_deref());
    let out = if asked.json {
        let clauses = list(&answers, |(c, a)| json_of(c, a, reading));
        let doc = object([("schema", "delurio-cite/0".into()), ("clauses", clauses)]);
        format!("{}\n", js::stringify_pretty(&doc, 2))
    } else {
        let texts: Vec<String> = answers
            .iter()
            .filter_map(|(c, a)| match a {
                Answer::Clause(g) => Some(clause_text(c, g, reading)),
                Answer::Index(l) => Some(index_text(c, l)),
                Answer::Not(_) => None,
            })
            .collect();
        texts.join("\n")
    };
    // a reader that has closed the pipe wants no more
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(out.as_bytes()).and_then(|()| stdout.flush());
    let mut exit = 0;
    for (citation, answer) in &answers {
        if let Answer::Not(not) = answer {
            eprintln!("delurio cite: {} {}", citation.trim(), not.why);
            exit = 2;
        }
    }
    exit
}
