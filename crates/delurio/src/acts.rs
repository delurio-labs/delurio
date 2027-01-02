//! `delurio acts`: what agents did in a repository, for the person whose machine it is (D:readActs, D:eraseActs). The
//! acts are `delurio_record`'s; the four answers under each piece of evidence are told here from the graphs as they are
//! now, at each reading, and kept nowhere. Reading writes nothing.

pub(crate) mod told;

use std::path::Path;

use delurio_core::cite::argument;
use delurio_core::cite::graphs::{Graphs, Miss};
use delurio_core::config::graph_folders;
use delurio_core::nodepath::resolve1;
use delurio_core::yaml::parsing_once;
use delurio_record::{
    Act, Answer, Answerer, Answers, Checkout, Clause, Erase, Kind, NotKept, Reader, Record, Rests, Time, Verdict,
    session,
};
use serde::Serialize;

use crate::act::{Asked, print};
use told::{Told, day, heading, text_of};

pub const ACTS_USAGE: &str = "  delurio acts [--last <n>] [--json]
    lists what agents did in this repository, in all its worktrees, newest first: 20 of them, or all with --json
  delurio acts show <act> [--json]
    one act: who, for whom, where, its steps, and what it rests on with four answers: is it there, was it read before,
    is it still the same, does the repository do it
  delurio acts on <citation> [--last <n>] [--json]    every act that rests on this part of a graph (SPEC.md §16)
  delurio acts shares [--json]    how many acts have a known step, and how many have evidence that holds
  delurio acts erase --all | --repository | --folder <worktree>
    erases acts with their evidence and their sessions' readings: all, this repository's, or one worktree's
    all take --graphs <folder>...; exit 0 done, 1 it cannot run, 2 no such act, or the citation names no one part";

/// how many acts a list has where nothing else is asked
const LAST: usize = 20;

const SCHEMA: &str = "delurio-acts/0";

/// `delurio-acts/0`: acts, newest first
#[derive(Serialize)]
struct Listed<'a> {
    schema: &'static str,
    /// the worktree that asked
    repository: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    clause: Option<&'a Clause>,
    acts: Vec<Told<'a>>,
    /// the older acts that are left out
    more: usize,
    /// lines of the record that a newer delurio wrote, and broken ones: an act may have more to it
    #[serde(rename = "linesNotRead")]
    lines_not_read: usize,
}

/// The counts of some acts. The verdicts, from `no_evidence` on, add up to `acts`.
#[derive(Clone, Copy, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Shares {
    acts: usize,
    step_known: usize,
    /// a clause it rests on was read by its session before it
    read_before: usize,
    no_evidence: usize,
    /// a change of a graph that rests on a word or on the app
    outside_the_graph: usize,
    holds: usize,
    differs: usize,
    stale: usize,
    not_judged: usize,
    graph_silent: usize,
    not_known: usize,
}

impl Shares {
    fn count(&mut self, act: &Act, answers: &[Answers], verdict: Verdict) {
        self.acts += 1;
        self.step_known += usize::from(act.step_is_known());
        self.read_before += usize::from(answers.iter().any(|a| a.read_before == Answer::Yes));
        *match verdict {
            Verdict::NoEvidence => &mut self.no_evidence,
            Verdict::OutsideTheGraph => &mut self.outside_the_graph,
            Verdict::Holds => &mut self.holds,
            Verdict::Differs => &mut self.differs,
            Verdict::Stale => &mut self.stale,
            Verdict::NotJudged => &mut self.not_judged,
            Verdict::GraphSilent => &mut self.graph_silent,
            Verdict::NotKnown => &mut self.not_known,
        } += 1;
    }
}

#[derive(Serialize)]
struct OfKind {
    kind: Kind,
    #[serde(flatten)]
    shares: Shares,
}

/// `delurio-acts-shares/0`
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AllShares<'a> {
    schema: &'static str,
    repository: &'a str,
    /// when the first and the last of the acts began
    from: Option<String>,
    to: Option<String>,
    #[serde(flatten)]
    shares: Shares,
    kinds: Vec<OfKind>,
    lines_not_read: usize,
}

/// `delurio acts <args>`: the exit code
pub fn acts_main(args: &[String]) -> i32 {
    let (what, rest) = match args.first().map(String::as_str) {
        Some(word) if !word.starts_with("--") => (word, &args[1..]),
        _ => ("", args),
    };
    let done = match what {
        "" => list(rest),
        "show" => show(rest),
        "on" => on(rest),
        "shares" => shares(rest),
        "erase" => erase(rest),
        other => Err(Stop::Usage(format!("{other} is nothing acts does"))),
    };
    match done {
        Ok(()) => 0,
        Err(Stop::Usage(why)) => {
            eprintln!("delurio acts: {why}\nusage:\n{ACTS_USAGE}");
            1
        }
        Err(Stop::Cannot(why)) => {
            eprintln!("delurio acts: {why}");
            1
        }
        Err(Stop::NoSuch(why)) => {
            eprintln!("delurio acts: {why}");
            2
        }
    }
}

enum Stop {
    /// the arguments are wrong
    Usage(String),
    Cannot(String),
    /// what is asked for is not there
    NoSuch(String),
}

impl From<String> for Stop {
    fn from(why: String) -> Self {
        Stop::Usage(why)
    }
}

/// what every reading needs: the repository asked about, its graphs' folders, and the record
struct Asking {
    here: Checkout,
    folders: Vec<String>,
    record: Record,
    reader: Reader,
}

fn asking(asked: &Asked) -> Result<Asking, Stop> {
    let here = Checkout::of(Path::new("."));
    let folders = if asked.graphs.is_empty() {
        graph_folders(&here.folder)
    } else {
        asked.graphs.iter().map(|g| resolve1(g)).collect()
    };
    let no_folder = |e: std::io::Error| Stop::Cannot(format!("the record cannot be read: {e}"));
    let record = Record::of_environment().map_err(no_folder)?;
    // that it cannot be read is never said as if no agent had worked here (D:readActs.RECORD_UNREADABLE)
    let unreadable = |e| Stop::Cannot(format!("the record {} cannot be read: {e}", record.file().display()));
    let reader = record.read().map_err(unreadable)?;
    Ok(Asking { here, folders, record, reader })
}

impl Asking {
    fn answerer(&self) -> Answerer<'_> {
        Answerer::new(&self.here.folder, &self.folders, &self.record.readings())
    }

    /// says on stderr that lines of the record were left out, and how many
    fn lines_not_read(&self) -> usize {
        let (newer, broken) = (self.reader.acts().newer(), self.reader.acts().broken());
        if newer > 0 {
            eprintln!(
                "delurio acts: note: {newer} lines of the record are a newer delurio's: an act may have more to it"
            );
        }
        if broken > 0 {
            eprintln!("delurio acts: note: {broken} lines of the record are broken and left out");
        }
        newer + broken
    }

    fn told<'a>(&self, act: &'a Act, answerer: &mut Answerer<'_>) -> Told<'a> {
        let (answers, from) = answerer.answers(act);
        Told::of(act, Some((answers, from)), self.reader.acts().is_left(act, Time::now()))
    }

    fn print(&self, acts: Vec<&Act>, clause: Option<&Clause>, asked: &Asked, none: &str) -> Result<(), Stop> {
        let last = match asked.value("--last") {
            Some(n) => n.parse().map_err(|_| format!("--last {n} is no number"))?,
            None if asked.json => usize::MAX,
            None => LAST,
        };
        let more = acts.len().saturating_sub(last);
        let mut answerer = self.answerer();
        let told: Vec<Told<'_>> = acts.into_iter().take(last).map(|act| self.told(act, &mut answerer)).collect();
        let lines_not_read = self.lines_not_read();
        if asked.json {
            let repository = self.here.folder.as_str();
            print(&json(&Listed { schema: SCHEMA, repository, clause, acts: told, more, lines_not_read }));
            return Ok(());
        }
        if told.is_empty() && more == 0 {
            print(&format!("{none}\n"));
            return Ok(());
        }
        let mut out: Vec<String> = told.iter().map(told::short).collect();
        if more > 0 {
            out.push(format!("{more} older: --last {}\n", last.saturating_add(more)));
        }
        print(&out.join("\n"));
        Ok(())
    }
}

pub(crate) fn json(value: &impl Serialize) -> String {
    // these are structs of texts and numbers, which always serialize
    serde_json::to_string_pretty(value).unwrap_or_default() + "\n"
}

fn list(args: &[String]) -> Result<(), Stop> {
    let asked = Asked::of(args, &["--last"], &[])?;
    asked.words_are(0, "acts takes no word but show, on, shares and erase")?;
    let asking = asking(&asked)?;
    let acts = asking.reader.acts().of(&asking.here).collect();
    parsing_once(|| asking.print(acts, None, &asked, "no agent's work is recorded for this repository"))
}

fn show(args: &[String]) -> Result<(), Stop> {
    let asked = Asked::of(args, &[], &[])?;
    asked.words_are(1, "show takes one act, by its id")?;
    let asking = asking(&asked)?;
    let id = &asked.words[0];
    let act = asking.reader.acts().get(id).ok_or_else(|| Stop::NoSuch(format!("the record has no act {id}")))?;
    // an act of another repository has its graphs there
    let elsewhere = (asked.graphs.is_empty() && !act.checkout.is_of(&asking.here))
        .then(|| (act.checkout.folder.as_str(), graph_folders(&act.checkout.folder)));
    let mut answerer = match &elsewhere {
        Some((there, folders)) => Answerer::new(there, folders, &asking.record.readings()),
        None => asking.answerer(),
    };
    let told = parsing_once(|| asking.told(act, &mut answerer));
    let lines_not_read = asking.lines_not_read();
    if asked.json {
        let repository = asking.here.folder.as_str();
        print(&json(&Listed { schema: SCHEMA, repository, clause: None, acts: vec![told], more: 0, lines_not_read }));
    } else {
        print(&told::whole(&told));
    }
    Ok(())
}

fn on(args: &[String]) -> Result<(), Stop> {
    let asked = Asked::of(args, &["--last"], &[])?;
    asked.words_are(1, "on takes one citation, as one argument")?;
    let asking = asking(&asked)?;
    let text = &asked.words[0];
    let cited = argument(text).ok_or_else(|| Stop::NoSuch(format!("{text} is no citation (SPEC.md §16)")))?;
    let found = Graphs::under(&asking.folders, false).find(&cited).map_err(|miss| match miss {
        Miss::Unreadable(why) => Stop::Cannot(why),
        miss => Stop::NoSuch(format!("{text} {}", miss.said())),
    })?;
    let Some(named) = found.filter(|named| !named.hit.kind.is_index()) else {
        return Err(Stop::NoSuch(format!("{text} names no one part of a graph")));
    };
    let clause = crate::steps::clause_of(&named);
    let rests =
        |act: &&Act| act.evidence.iter().any(|e| matches!(&e.rests, Rests::Clause { clause: c, .. } if *c == clause));
    let acts = asking.reader.acts().of(&asking.here).filter(rests).collect();
    parsing_once(|| asking.print(acts, Some(&clause), &asked, "no recorded act rests on it"))
}

fn shares(args: &[String]) -> Result<(), Stop> {
    let asked = Asked::of(args, &[], &[])?;
    asked.words_are(0, "shares takes no word")?;
    let asking = asking(&asked)?;
    let mut all = Shares::default();
    let mut kinds: Vec<OfKind> = [Kind::EditsGraph, Kind::ChangesCode, Kind::Reviews, Kind::Tests]
        .map(|kind| OfKind { kind, shares: Shares::default() })
        .into();
    let mut began: Vec<Time> = Vec::new();
    parsing_once(|| {
        let mut answerer = asking.answerer();
        for act in asking.reader.acts().of(&asking.here) {
            let (answers, _) = answerer.answers(act);
            let verdict = Verdict::of(act, &answers);
            all.count(act, &answers, verdict);
            for of in kinds.iter_mut().filter(|of| of.kind == act.kind) {
                of.shares.count(act, &answers, verdict);
            }
            began.push(act.started_at);
        }
    });
    kinds.retain(|of| of.shares.acts > 0);
    let (from, to) = (began.iter().min().copied(), began.iter().max().copied());
    let lines_not_read = asking.lines_not_read();
    if asked.json {
        print(&json(&AllShares {
            schema: "delurio-acts-shares/0",
            repository: &asking.here.folder,
            from: from.map(text_of),
            to: to.map(text_of),
            shares: all,
            kinds,
            lines_not_read,
        }));
        return Ok(());
    }
    let (Some(from), Some(to)) = (from, to) else {
        print("no agent's work is recorded for this repository\n");
        return Ok(());
    };
    let mut out = format!("{}, {} to {}\n", told::acts(all.acts), day(from), day(to));
    out += &shares_text(&all, "");
    for of in &kinds {
        out += &format!("\n{}: {}\n", heading(of.kind), told::acts(of.shares.acts));
        out += &shares_text(&of.shares, "  ");
    }
    print(&out);
    Ok(())
}

fn shares_text(s: &Shares, lead: &str) -> String {
    let line = |what: &str, n: usize| {
        format!("{lead}{what}: {n} of {} ({}%)\n", s.acts, (100 * n + s.acts / 2) / s.acts.max(1))
    };
    let mut out = line("step known", s.step_known) + &line("evidence holds", s.holds);
    out += &line("a clause read before the act", s.read_before);
    for (what, n) in [
        ("rests on a word or the app", s.outside_the_graph),
        ("no evidence", s.no_evidence),
        ("not checked yet", s.not_judged),
        ("does not do what the graph says", s.differs),
        ("evidence is stale", s.stale),
        ("the graph says nothing of it", s.graph_silent),
        ("not known: a graph cannot be read", s.not_known),
    ] {
        if n > 0 {
            out += &line(what, n);
        }
    }
    out
}

fn erase(args: &[String]) -> Result<(), Stop> {
    let asked = Asked::of(args, &["--folder"], &["--all", "--repository"])?;
    asked.words_are(0, "erase takes no word: a worktree is named with --folder")?;
    // the person erases, and an agent's record of itself is not its own to take away (D:acts-only-added-to)
    if session(None).is_some() {
        return Err(Stop::Cannot(
            "only the person whose machine it is erases acts, and this runs in an agent's session: run it in a terminal of your own"
                .to_string(),
        ));
    }
    let which = match (asked.has("--all"), asked.has("--repository"), asked.value("--folder")) {
        (true, false, None) => Erase::All,
        (false, true, None) => Erase::Repository(Checkout::of(Path::new("."))),
        // a folder inside a worktree stands for it; one that is gone is named as it was
        (false, false, Some(folder)) if Path::new(folder).is_dir() => {
            Erase::Folder(Checkout::of(Path::new(folder)).folder.into())
        }
        (false, false, Some(folder)) => Erase::Folder(folder.into()),
        _ => return Err(Stop::Usage("say which acts, by one of --all, --repository and --folder".to_string())),
    };
    let record = Record::of_environment().map_err(|e| Stop::Cannot(e.to_string()))?;
    let erased = record.erase(&which).map_err(|e: NotKept| Stop::Cannot(e.to_string()))?;
    print(&format!("{} erased\n", told::acts(erased)));
    Ok(())
}
