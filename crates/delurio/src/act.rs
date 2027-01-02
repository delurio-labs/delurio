//! `delurio act`: an agent's own record of its work (F(act.record)): the act, what it rests on, what it finds of another's,
//! and its end. What is refused says why and exits 2; a record that cannot be written, or a repository without graphs,
//! is said and exits 0, as no agent's work stops for it (D:record-stops-nothing).

mod event;
mod hook;
mod patch;
pub(crate) mod replayed;

use std::io::Write;
use std::path::Path;

use delurio_core::affected::{ChangedFile, inside};
use delurio_core::cite::graphs::Miss;
use delurio_core::config::{graph_folders, under};
use delurio_core::nodepath::resolve1;
use delurio_record::{
    Act, Checkout, Found, Judge, Kind, Link, NewAct, NewEvidence, NotKept, Place, Program, Record, Rests, Time, Who,
    Word, session,
};
use jiff::Timestamp;
use serde::Serialize;

use crate::acts::json;
use crate::acts::told::{Told, citation, heading, place, plain, steps, tied};
use crate::affected::read_change;
use crate::steps::{Piece, Worktree};

pub const ACT_USAGE: &str = "  delurio act change <path>... [--since <commit>]
    keeps that the agent changed these files, as they differ from the last commit (or --since), and tells their steps
  delurio act review <citation>... [--at <path>]...
    keeps that it compared the repository, or these files, with these parts of the graphs (SPEC.md §16)
  delurio act evidence <act> <citation>...
  delurio act evidence <act> --word <text> --by <who> --when <time> [--where <place>] | --app <text>
    keeps what the act rests on: a part of a graph; for a change of a graph, a need, a person's word or the app as it is
  delurio act judge <evidence> agrees|differs|silent    whether the repository does what another session's act rests on
  delurio act end [<act>...]    ends these acts, or all of the session's
  delurio act hook [--command <how the agent runs delurio>]
    keeps the acts itself, from the events of Claude Code or Codex on stdin (README.md); exit 0 always
    who acts: --session <id>, --agent <name>, --parent <session>, --for <person>, --job <text>, --why <text>; all take
    --graphs <folder>... and --json; exit 0 done, or not kept and said so, 1 it cannot run, 2 refused";

/// the part of `act` that an agent program runs, and no agent: nothing it meets is a failure
pub(crate) const HOOK: &str = "hook";

/// the options that say who acts, for whom and why
const WHO: [&str; 6] = ["--session", "--agent", "--parent", "--for", "--job", "--why"];

/// the arguments of a part of `act` or `acts`
#[derive(Debug, Default)]
pub(crate) struct Asked {
    pub words: Vec<String>,
    pub graphs: Vec<String>,
    pub json: bool,
    values: Vec<(String, String)>,
    flags: Vec<String>,
}

impl Asked {
    /// `valued` are the options that take a value and `flags` those that take none, beside `--graphs` and `--json`
    pub fn of(args: &[String], valued: &[&str], flags: &[&str]) -> Result<Asked, String> {
        let mut out = Asked::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = || args.next().cloned().ok_or_else(|| format!("{arg} is given no value"));
            match arg.as_str() {
                "--graphs" => out.graphs.push(value()?),
                "--json" => out.json = true,
                name if valued.contains(&name) => out.values.push((name.to_string(), value()?)),
                name if flags.contains(&name) => out.flags.push(name.to_string()),
                name if name.starts_with("--") => return Err(format!("{name} is no option of it")),
                word => out.words.push(word.to_string()),
            }
        }
        Ok(out)
    }

    pub fn words_are(&self, count: usize, else_said: &str) -> Result<(), String> {
        if self.words.len() == count { Ok(()) } else { Err(else_said.to_string()) }
    }

    pub fn value(&self, name: &str) -> Option<&str> {
        self.values.iter().rev().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.values.iter().filter(move |(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    pub fn has(&self, flag: &str) -> bool {
        self.flags.iter().any(|f| f == flag)
    }
}

/// writes to stdout: a reader that has closed the pipe wants no more
pub(crate) fn print(text: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(text.as_bytes()).and_then(|()| stdout.flush());
}

/// Said to the person, where anyone listens: one that cannot be written to is no reason to stop.
fn say(text: &str) {
    let _ = writeln!(std::io::stderr(), "{text}");
}

/// why something was not kept, by the domain's name where it has one
#[derive(Debug, Serialize)]
struct Refused {
    code: &'static str,
    said: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    nearest: Vec<String>,
}

impl Refused {
    /// whether it is no fault of what was asked: the exit is then 0
    fn is_no_fault(&self) -> bool {
        matches!(self.code, "RECORD_UNWRITABLE" | "NO_GRAPHS" | "NOTHING_CHANGED")
    }
}

impl From<NotKept> for Refused {
    fn from(why: NotKept) -> Self {
        let code = match &why {
            NotKept::Unwritable { .. } => "RECORD_UNWRITABLE",
            NotKept::NotItsAct(_) => "NOT_ITS_ACT",
            NotKept::WrongSide(_) => "WRONG_SIDE",
            NotKept::ItsOwnChange => "ITS_OWN_CHANGE",
            NotKept::NoSuchAct(_) => "ACT_UNKNOWN",
            NotKept::NoSuchEvidence(_) => "EVIDENCE_UNKNOWN",
            NotKept::HasEnded(_) => "ACT_ENDED",
            NotKept::TooLong { .. } => "TEXT_TOO_LONG",
            _ => "NOT_KEPT",
        };
        Refused { code, said: why.to_string(), nearest: Vec::new() }
    }
}

/// why a run ends before its work is done
enum Stop {
    /// the arguments are wrong
    Usage(String),
    Cannot(String),
    Refused(Refused),
}

impl From<String> for Stop {
    fn from(why: String) -> Self {
        Stop::Usage(why)
    }
}

impl From<NotKept> for Stop {
    fn from(why: NotKept) -> Self {
        Stop::Refused(why.into())
    }
}

/// a citation that names no one part
fn unknown(text: &str, miss: Miss) -> Stop {
    let said = format!("{} {}", text.trim(), miss.said());
    match miss {
        Miss::Unreadable(why) => Stop::Cannot(why),
        Miss::Unknown { nearest, .. } | Miss::Ambiguous { spellings: nearest, .. } => {
            Stop::Refused(Refused { code: "CLAUSE_UNKNOWN", said, nearest })
        }
    }
}

/// what a run did: the acts it began or added to, by their ids, and what of it was refused
#[derive(Default)]
struct Did {
    acts: Vec<String>,
    refused: Vec<Refused>,
    /// an act was begun, and is asked once for what it lacks
    asks: bool,
}

/// `delurio-act/0`
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Answer<'a> {
    schema: &'static str,
    acts: Vec<Told<'a>>,
    /// what is asked of the agent, once an act
    asks: Vec<String>,
    refused: Vec<Refused>,
}

/// `delurio act <args>`: the exit code
pub fn act_main(args: &[String]) -> i32 {
    let is_json = args.iter().any(|a| a == "--json");
    let rest = args.get(1..).unwrap_or_default();
    let done = match args.first().map(String::as_str) {
        Some("change") => change(rest),
        Some("review") => review(rest),
        Some("evidence") => evidence(rest),
        Some("judge") => judge(rest),
        Some("end") => end(rest),
        Some(HOOK) => return hook::hook(rest),
        Some(other) => Err(Stop::Usage(format!("{other} is nothing act does"))),
        None => Err(Stop::Usage("it is not said what to keep".to_string())),
    };
    let did = match done {
        Ok(did) => did,
        Err(Stop::Usage(why)) => {
            eprintln!("delurio act: {why}\nusage:\n{ACT_USAGE}");
            return 1;
        }
        Err(Stop::Cannot(why)) => {
            eprintln!("delurio act: {why}");
            return 1;
        }
        Err(Stop::Refused(refused)) => Did { refused: vec![refused], ..Did::default() },
    };
    tell(did, is_json)
}

fn tell(did: Did, is_json: bool) -> i32 {
    // an act just kept is read again as any reader has it; one that cannot be read was kept all the same
    let reader = Record::of_environment().and_then(|r| r.read()).ok();
    let acts: Vec<&Act> = did.acts.iter().filter_map(|id| reader.as_ref().and_then(|r| r.acts().get(id))).collect();
    let asks: Vec<String> = acts.iter().filter(|_| did.asks).filter_map(|act| asked_of(act, "delurio")).collect();
    for refused in &did.refused {
        eprintln!("delurio act: {}", refused.said);
    }
    let exit = if did.refused.iter().all(Refused::is_no_fault) { 0 } else { 2 };
    if is_json {
        let acts = acts.into_iter().map(|act| Told::of(act, None, false)).collect();
        print(&json(&Answer { schema: "delurio-act/0", acts, asks, refused: did.refused }));
        return exit;
    }
    let mut out: String = acts.iter().map(|act| said(act)).collect();
    out.extend(asks.iter().map(|ask| format!("{ask}\n")));
    print(&out);
    exit
}

/// an act in a few lines, for the agent that did it
fn said(act: &Act) -> String {
    let state = if act.ended.is_some() { "ended" } else { "kept" };
    let mut out = format!("{} {state}: {}", act.id, heading(act.kind));
    match act.places.as_slice() {
        [] => {}
        [one] => out += &format!(" in {}", place(one)),
        [first, rest @ ..] => out += &format!(" in {} and {} more places", place(first), rest.len()),
    }
    out += &format!("\n  {}\n", steps(&act.touches));
    for e in &act.evidence {
        let what = match &e.rests {
            Rests::Clause { clause, .. } => citation(clause),
            Rests::Word { word } => format!("the word of {}", plain(&word.by)),
            Rests::App { .. } => "the app as it is".to_string(),
        };
        let read = match (&e.rests, &e.read_id) {
            (Rests::Clause { .. }, None) => ", not known to be read before",
            _ => "",
        };
        out += &format!("  {} {} {what}{read}\n", e.id, tied(e.link));
    }
    out
}

/// what an act lacks; None for one that has its evidence and its step
fn lacks(act: &Act) -> Option<&'static str> {
    match (act.evidence.is_empty(), act.step_is_known()) {
        (true, true) => Some("has no evidence"),
        (true, false) => Some("has no evidence and no known step"),
        (false, false) => Some("has no known step"),
        (false, true) => None,
    }
}

/// What an act lacks, asked for with the command that gives it. Nothing waits for the answer.
fn asked_of(act: &Act, delurio: &str) -> Option<String> {
    let lacks = lacks(act)?;
    let give = format!("{delurio} act evidence {}", act.id);
    Some(if act.kind == Kind::EditsGraph {
        format!(
            "{} {lacks}. A change of a graph follows a person's word, a need or the app as it is: {give} --word \"<their words>\" --by <who> --when <time>, or {give} \"F(<flow>) needs/<need>\", or {give} --app \"<what it does today>\"",
            act.id
        )
    } else {
        format!(
            "{} {lacks}. Name the part of a graph it rests on: {give} \"F(<flow>) <name>\" (or D:<name>, N:<name>)",
            act.id
        )
    })
}

/// the agent programs delurio knows: the variable each names its session in, its name, and that of its process
const PROGRAMS: [(&str, &str, &str); 2] =
    [("CLAUDE_CODE_SESSION_ID", "Claude Code", "claude"), ("CODEX_THREAD_ID", "Codex", "codex")];

/// Who acts: what the command and the environment say, and nothing else (D:on-behalf-is-declared).
fn who(asked: &Asked) -> Result<Who, Stop> {
    let given = |variable: &str| std::env::var(variable).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    // the program that names its session so
    let own = PROGRAMS.iter().find_map(|(variable, name, process)| Some((given(variable)?, *name, *process)));
    let session = session_of(asked)?;
    // a session of another name may be of another program, which goes on when this one is gone
    let program = own.as_ref().filter(|(id, ..)| *id == session).and_then(|(.., process)| Program::above(&[process]));
    who_is(asked, session, own.map(|(_, name, _)| name), program)
}

fn who_is(asked: &Asked, session: String, agent: Option<&str>, program: Option<Program>) -> Result<Who, Stop> {
    let named = |s: &str| Some(s.trim().to_string()).filter(|s| !s.is_empty());
    let from = |option: &str, variable: &str| {
        asked.value(option).and_then(named).or_else(|| named(&std::env::var(variable).ok()?))
    };
    let agent = from("--agent", "DELURIO_AGENT").or_else(|| agent.map(str::to_string));
    Ok(Who {
        agent: agent.ok_or_else(|| "no agent: name the program with --agent, or in DELURIO_AGENT".to_string())?,
        session,
        parent_session: from("--parent", "DELURIO_PARENT_SESSION"),
        on_behalf_of: from("--for", "DELURIO_FOR"),
        job: from("--job", "DELURIO_JOB"),
        why: asked.value("--why").and_then(named),
        program,
    })
}

fn session_of(asked: &Asked) -> Result<String, Stop> {
    let none = || "no session: name it with --session, or in DELURIO_SESSION".to_string();
    Ok(session(asked.value("--session")).ok_or_else(none)?)
}

/// The record, where each run also ends the acts that sessions now gone have left.
fn record() -> Result<Record, Stop> {
    let unwritable = |e: std::io::Error| Refused {
        code: "RECORD_UNWRITABLE",
        said: format!("the record could not be written: {e}"),
        nearest: Vec::new(),
    };
    let record = Record::of_environment().map_err(|e| Stop::Refused(unwritable(e)))?;
    // no reason to lose what this run keeps
    let _ = record.end_abandoned();
    Ok(record)
}

/// the worktree this folder is in, with its graphs
fn worktree(asked: &Asked, folder: &Path) -> Result<(Checkout, Worktree), Stop> {
    let checkout = Checkout::of(folder);
    let given: Vec<String> = asked.graphs.iter().map(|g| resolve1(g)).collect();
    let mut folders = if given.is_empty() { graph_folders(&checkout.folder) } else { given };
    folders.retain(|f| Path::new(f).is_dir() && !under(&checkout.folder, f).starts_with(".."));
    let none = || {
        let said = "nothing is kept: there are no graphs here".to_string();
        Stop::Refused(Refused { code: "NO_GRAPHS", said, nearest: Vec::new() })
    };
    let tree = Worktree::open(&checkout.folder, &folders).ok_or_else(none)?;
    Ok((checkout, tree))
}

/// paths as they are given, from the worktree's folder
fn paths<'p>(root: &str, given: impl IntoIterator<Item = &'p str>) -> Result<Vec<String>, Stop> {
    let of = |path: &str| {
        let own = under(root, &resolve1(path));
        if own.starts_with("..") { Err(Stop::Cannot(format!("{path} is outside {root}"))) } else { Ok(own) }
    };
    given.into_iter().map(of).collect()
}

fn change(args: &[String]) -> Result<Did, Stop> {
    let asked = Asked::of(args, &[&WHO[..], &["--since"]].concat(), &[])?;
    if asked.words.is_empty() {
        return Err(Stop::Usage("no file is given: name those the agent changed".to_string()));
    }
    let who = who(&asked)?;
    let (checkout, tree) = worktree(&asked, Path::new("."))?;
    let given = paths(&checkout.folder, asked.words.iter().map(String::as_str))?;
    let since = asked.value("--since").unwrap_or("HEAD");
    let read = read_change(&checkout.folder, since, None);
    let (Some(changed), Some(before)) = (read.files, read.base) else {
        return Err(Stop::Cannot(read.why.unwrap_or_else(|| format!("git cannot compare with {since}"))));
    };
    let is_given = |file: &ChangedFile| {
        let mut names = std::iter::once(&file.path).chain(&file.from);
        names.any(|path| given.iter().any(|g| g.is_empty() || g == path || inside(g, path)))
    };
    let changed: Vec<ChangedFile> = changed.into_iter().filter(is_given).collect();
    let pieces = tree.pieces(&changed, &before);
    if pieces.is_empty() {
        let said = format!("nothing is kept: {} is as it was in {since}", asked.words.join(", "));
        return Err(Stop::Refused(Refused { code: "NOTHING_CHANGED", said, nearest: Vec::new() }));
    }
    let mut did = Did { asks: true, ..Did::default() };
    for kept in keep(&record()?, &who, &checkout, &pieces) {
        match kept {
            Ok(act) => did.acts.push(act.id),
            Err(why) => did.refused.push(why.into()),
        }
    }
    Ok(did)
}

/// Keeps the pieces of a change: a graph's edit and a change of code rest on different things, so they are an act each.
fn keep(record: &Record, who: &Who, checkout: &Checkout, pieces: &[Piece]) -> Vec<Result<Act, NotKept>> {
    let mut out = Vec::new();
    for kind in [Kind::EditsGraph, Kind::ChangesCode] {
        let (mut places, mut touches, mut citations) = (Vec::new(), Vec::new(), Vec::<NewEvidence>::new());
        for piece in pieces.iter().filter(|p| p.kind == kind) {
            places.push(piece.place.clone());
            touches.extend(piece.touches.iter().cloned());
            for cited in &piece.citations {
                if !citations.contains(cited) {
                    citations.push(cited.clone());
                }
            }
        }
        if !places.is_empty() {
            let (who, checkout) = (who.clone(), checkout.clone());
            out.push(record.act(NewAct { who, kind, checkout, places, touches, citations }));
        }
    }
    out
}

fn review(args: &[String]) -> Result<Did, Stop> {
    let asked = Asked::of(args, &[&WHO[..], &["--at"]].concat(), &[])?;
    if asked.words.is_empty() {
        return Err(Stop::Usage("no citation is given: name the parts of the graphs it compared".to_string()));
    }
    let who = who(&asked)?;
    let (checkout, tree) = worktree(&asked, Path::new("."))?;
    let place = |path: String| Place { path, from_line: None, to_line: None, name: None };
    let places = paths(&checkout.folder, asked.all("--at"))?.into_iter().map(place).collect();
    let (touches, evidence) = tree.compared(&asked.words).map_err(|(text, miss)| unknown(&text, miss))?;
    let record = record()?;
    let session = who.session.clone();
    let new = NewAct { who, kind: Kind::Reviews, checkout, places, touches, citations: Vec::new() };
    let act = record.act(new)?.id;
    let mut did = Did { acts: vec![act.clone()], asks: true, ..Did::default() };
    // the agent names these itself: they are no citations that delurio read
    for new in evidence {
        if let Err(why) = record.give(&act, &session, new, Vec::new()) {
            did.refused.push(why.into());
        }
    }
    Ok(did)
}

fn evidence(args: &[String]) -> Result<Did, Stop> {
    let options = [&WHO[..1], &["--word", "--by", "--when", "--where", "--app"]].concat();
    let asked = Asked::of(args, &options, &[])?;
    let Some((act, citations)) = asked.words.split_first() else {
        return Err(Stop::Usage("no act is given".to_string()));
    };
    let session = session_of(&asked)?;
    let outside = outside(&asked)?;
    if citations.is_empty() != outside.is_some() {
        return Err(Stop::Usage("give one kind of evidence: citations, --word or --app".to_string()));
    }
    let record = record()?;
    let mut did = Did { acts: vec![act.clone()], ..Did::default() };
    let mut give = |new: NewEvidence, steps: Vec<(String, String)>| {
        if let Err(why) = record.give(act, &session, new, steps) {
            did.refused.push(why.into());
        }
    };
    if let Some(rests) = outside {
        give(NewEvidence { rests, link: Link::TookFrom }, Vec::new());
        return Ok(did);
    }
    let reader = record.read().ok();
    let kept = reader.as_ref().and_then(|r| r.acts().get(act));
    // how an act is tied to a clause follows from what it is
    let link = match kept.map(|act| act.kind) {
        Some(Kind::Reviews) => Link::ComparedWith,
        Some(Kind::Tests) => Link::TestedAgainst,
        _ => Link::TookFrom,
    };
    // the graphs of the worktree the act was done in, wherever the agent stands now
    let own = kept.filter(|act| asked.graphs.is_empty() && act.checkout.is_there());
    let (_, tree) = worktree(&asked, own.map_or(Path::new("."), |act| Path::new(&act.checkout.folder)))?;
    let mut unknowns = Vec::new();
    for text in citations {
        match tree.evidence(text, link).map_err(|miss| unknown(text, miss)) {
            Ok((new, steps)) => give(new, steps),
            Err(Stop::Refused(why)) => unknowns.push(why),
            Err(stop) => return Err(stop),
        }
    }
    did.refused.extend(unknowns);
    Ok(did)
}

/// what a change of a graph follows outside the graphs, where the arguments give it
fn outside(asked: &Asked) -> Result<Option<Rests>, Stop> {
    let given = |name: &str| asked.value(name).map(str::to_string);
    let of_word = ["--by", "--when", "--where"].into_iter().find(|name| asked.value(name).is_some());
    match (given("--word"), given("--app")) {
        (Some(_), Some(_)) => Err(Stop::Usage("give one kind of evidence: --word or --app".to_string())),
        (None, app) => match of_word {
            Some(name) => Err(Stop::Usage(format!("{name} is of a word: give --word too"))),
            None => Ok(app.map(|app| Rests::App { app })),
        },
        (Some(text), None) => {
            let by = given("--by").ok_or_else(|| "a word is somebody's: say whose with --by".to_string())?;
            let when = given("--when").ok_or_else(|| "say when it was said, with --when".to_string())?;
            let at: Timestamp = when
                .parse()
                .map_err(|_| format!("--when {when} is no time with its zone, such as 2026-12-30T09:00+09:00"))?;
            let at = Time(u64::try_from(at.as_millisecond()).map_err(|_| format!("--when {when} is before 1970"))?);
            Ok(Some(Rests::Word { word: Word { text, by, at, place: given("--where") } }))
        }
    }
}

fn judge(args: &[String]) -> Result<Did, Stop> {
    let asked = Asked::of(args, &WHO[..1], &[])?;
    let [evidence, result] = asked.words.as_slice() else {
        return Err(Stop::Usage("judge takes a piece of evidence, by its id, and what was found".to_string()));
    };
    let found = match result.as_str() {
        "agrees" => Found::Agrees,
        "differs" => Found::Differs,
        "silent" => Found::GraphSilent,
        other => return Err(Stop::Usage(format!("{other} is not agrees, differs or silent"))),
    };
    let session = session_of(&asked)?;
    // `delurio check` and a replay write their own: whoever runs this is an agent
    record()?.judge(evidence, found, Judge::Agent, Some(&session))?;
    let act = evidence.split('.').next().unwrap_or_default().to_string();
    Ok(Did { acts: vec![act], ..Did::default() })
}

fn end(args: &[String]) -> Result<Did, Stop> {
    let asked = Asked::of(args, &WHO[..1], &[])?;
    let session = session_of(&asked)?;
    let record = record()?;
    if asked.words.is_empty() {
        return Ok(Did { acts: record.end_session(&session)?, ..Did::default() });
    }
    let mut did = Did::default();
    for act in asked.words {
        match record.end(&act, &session) {
            Ok(()) => did.acts.push(act),
            Err(why) => did.refused.push(why.into()),
        }
    }
    Ok(did)
}

#[cfg(test)]
mod tests {
    use delurio_record::Touch;

    use super::*;

    fn asked(args: &[&str]) -> Asked {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        Asked::of(&args, &["--word", "--by", "--when", "--where", "--app"], &[]).unwrap()
    }

    #[test]
    fn a_word_is_somebody_s_and_has_its_time() {
        let word = ["--word", "--no, twice", "--by", "Ada", "--when", "2026-12-30T09:00+09:00"];
        let Ok(Some(Rests::Word { word: said })) = outside(&asked(&word)) else { panic!("no word") };
        assert_eq!((said.text.as_str(), said.by.as_str(), said.at), ("--no, twice", "Ada", Time(1_798_588_800_000)));
        for wrong in [&word[..2], &word[..4], &["--word", "x", "--by", "Ada", "--when", "2026-12-30"], &["--by", "Ada"]]
        {
            assert!(matches!(outside(&asked(wrong)), Err(Stop::Usage(_))), "{wrong:?}");
        }
        assert!(matches!(outside(&asked(&["--app", "It shows the total"])), Ok(Some(Rests::App { .. }))));
        assert!(matches!(outside(&asked(&["a1"])), Ok(None)));
    }

    #[test]
    fn a_touch_without_a_step_is_told_as_unknown() {
        let touch = |step: Option<&str>| Touch {
            flow: "shop.pay".into(),
            step: step.map(Into::into),
            how: if step.is_some() { delurio_record::How::Citation } else { delurio_record::How::Affected },
        };
        assert_eq!(steps(&[touch(None)]), "step unknown, in shop.pay");
        assert_eq!(steps(&[touch(Some("cart"))]), "steps: F(shop.pay) `cart`");
        assert_eq!(steps(&[]), "step unknown, and no graph is known");
    }
}
