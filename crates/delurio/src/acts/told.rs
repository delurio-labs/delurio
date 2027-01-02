//! An act as it is told: its fields by the domain's names (D:AgentAct, D:ActEvidence), the four answers under its
//! evidence, and both as text.

use delurio_core::cite::{Space, spelled};
use delurio_record::{
    Act, Answer, Answers, Clause, EndedBy, Evidence, Found, GivenBy, Judge, Kind, Link, Place, ReadHow, Rests, Time,
    Touch, Verdict,
};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::Serialize;

/// the answers of a clause as `--json` writes them
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ToldAnswers {
    exists: Answer,
    read_before: Answer,
    #[serde(skip_serializing_if = "Option::is_none")]
    read_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    read_how: Option<ReadHow>,
    same: Answer,
}

impl ToldAnswers {
    fn of(answers: &Answers) -> Self {
        let &Answers { exists, read_before, read_at, read_how, same, .. } = answers;
        Self { exists, read_before, read_at: read_at.map(text_of), read_how, same }
    }
}

fn said(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Holds => "evidence holds",
        Verdict::GraphSilent => "the graph says nothing of it",
        Verdict::NotJudged => "not checked yet",
        Verdict::NotKnown => "not known: its graph cannot be read",
        Verdict::Stale => "evidence is stale",
        Verdict::Differs => "does not do what the graph says",
        Verdict::OutsideTheGraph => "rests on what the graph follows",
        Verdict::NoEvidence => "no evidence",
    }
}

#[derive(Serialize)]
struct ToldWord<'a> {
    text: &'a str,
    by: &'a str,
    at: String,
    #[serde(rename = "where")]
    place: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ToldEvidence<'a> {
    id: &'a str,
    source: &'static str,
    clause: Option<&'a Clause>,
    clause_digest: Option<&'a str>,
    graph_commit: Option<&'a str>,
    word: Option<ToldWord<'a>>,
    app: Option<&'a str>,
    link: Link,
    given_by: GivenBy,
    read_id: Option<&'a str>,
    given_at: String,
    result: &'static str,
    judged_by: Option<Judge>,
    judged_in_session: Option<&'a str>,
    judged_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    answers: Option<ToldAnswers>,
}

/// an act as `--json` writes it, by the domain's names
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Told<'a> {
    id: &'a str,
    agent: &'a str,
    session: &'a str,
    parent_session: Option<&'a str>,
    on_behalf_of: Option<&'a str>,
    job: Option<&'a str>,
    why: Option<&'a str>,
    kind: Kind,
    repository: &'a str,
    worktree_is_there: bool,
    commit: Option<&'a str>,
    places: &'a [Place],
    touches: &'a [Touch],
    started_at: String,
    ended_at: Option<String>,
    ended_by: Option<EndedBy>,
    status: &'static str,
    /// it was left without an end by a session that is over
    session_is_over: bool,
    /// the worktree whose graphs told the answers
    #[serde(skip_serializing_if = "Option::is_none")]
    graphs_of: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    verdict: Option<Verdict>,
    evidence: Vec<ToldEvidence<'a>>,
    #[serde(skip)]
    began: Time,
    #[serde(skip)]
    ended: Option<Time>,
}

impl<'a> Told<'a> {
    pub fn of(act: &'a Act, answered: Option<(Vec<Answers>, String)>, is_left: bool) -> Self {
        let verdict = answered.as_ref().map(|(answers, _)| Verdict::of(act, answers));
        let (answers, graphs_of) = answered.unzip();
        let mut answers = answers.unwrap_or_default().into_iter();
        let evidence = act.evidence.iter().map(|e| {
            let answers = if matches!(e.rests, Rests::Clause { .. }) { answers.next() } else { None };
            told_evidence(e, answers)
        });
        Self {
            id: &act.id,
            agent: &act.who.agent,
            session: &act.who.session,
            parent_session: act.who.parent_session.as_deref(),
            on_behalf_of: act.who.on_behalf_of.as_deref(),
            job: act.who.job.as_deref(),
            why: act.who.why.as_deref(),
            kind: act.kind,
            repository: &act.checkout.folder,
            worktree_is_there: act.checkout.is_there(),
            commit: act.checkout.commit.as_deref(),
            places: &act.places,
            touches: &act.touches,
            started_at: text_of(act.started_at),
            ended_at: act.ended.map(|e| text_of(e.at)),
            ended_by: act.ended.map(|e| e.by),
            status: if act.ended.is_some() { "ended" } else { "working" },
            session_is_over: is_left,
            graphs_of,
            verdict,
            evidence: evidence.collect(),
            began: act.started_at,
            ended: act.ended.map(|e| e.at),
        }
    }
}

fn told_evidence(e: &Evidence, answers: Option<Answers>) -> ToldEvidence<'_> {
    let (mut clause, mut clause_digest, mut graph_commit, mut word, mut app) = (None, None, None, None, None);
    let source = match &e.rests {
        Rests::Clause { clause: c, clause_digest: d, graph_commit: g } => {
            (clause, clause_digest, graph_commit) = (Some(c), Some(d.as_str()), g.as_deref());
            "clause"
        }
        Rests::Word { word: w } => {
            word = Some(ToldWord { text: &w.text, by: &w.by, at: text_of(w.at), place: w.place.as_deref() });
            "word"
        }
        Rests::App { app: a } => {
            app = Some(a.as_str());
            "app"
        }
    };
    let judged = e.judgement.as_ref();
    ToldEvidence {
        id: &e.id,
        source,
        clause,
        clause_digest,
        graph_commit,
        word,
        app,
        link: e.link,
        given_by: e.given_by,
        read_id: e.read_id.as_deref(),
        given_at: text_of(e.given_at),
        result: match judged.map(|j| j.result) {
            Some(Found::Agrees) => "agrees",
            Some(Found::Differs) => "differs",
            Some(Found::GraphSilent) => "graphSilent",
            None => "unknown",
        },
        judged_by: judged.map(|j| j.judged_by),
        judged_in_session: judged.and_then(|j| j.judged_in_session.as_deref()),
        judged_at: judged.map(|j| text_of(j.at)),
        answers: answers.as_ref().map(ToldAnswers::of),
    }
}

fn moment(at: Time) -> Timestamp {
    i64::try_from(at.0).ok().and_then(|ms| Timestamp::from_millisecond(ms).ok()).unwrap_or(Timestamp::UNIX_EPOCH)
}

/// a moment as the JSON has it: RFC 3339, in UTC
pub(crate) fn text_of(at: Time) -> String {
    format!("{:.3}", moment(at))
}

/// a moment in the person's own time zone
fn local(at: Time) -> String {
    moment(at).to_zoned_datetime(TimeZone::system()).strftime("%Y-%m-%d %H:%M").to_string()
}

pub(crate) fn day(at: Time) -> String {
    moment(at).to_zoned_datetime(TimeZone::system()).strftime("%Y-%m-%d").to_string()
}

/// a text of the record on a terminal: what an agent wrote moves no cursor and colours nothing
pub(crate) fn plain(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

pub(crate) fn heading(kind: Kind) -> &'static str {
    match kind {
        Kind::EditsGraph => "edited a graph",
        Kind::ChangesCode => "changed code",
        Kind::Reviews => "compared the repository with the graphs",
        Kind::Tests => "replayed the app",
    }
}

/// a clause as a citation names it (SPEC.md §16); a flow's part of a kind that a bare name is looked for in last is
/// written with its key
pub(crate) fn citation(c: &Clause) -> String {
    let (space, key) = match c.kind.as_str() {
        "step" | "event" | "guard" | "assertion" => (Space::Flow, ""),
        "variable" => (Space::Flow, "context/"),
        "effect" => (Space::Flow, "effects/"),
        "node" => (Space::Flow, "nodes/"),
        "need" => (Space::Flow, "needs/"),
        "action" | "refusal" | "policy" | "entity" | "field" | "lifecycle" | "invariant" => (Space::Domain, ""),
        _ => (Space::Nav, ""),
    };
    // a project has one domain as a rule, and often several navigation graphs with a page of one name
    let graph = (space != Space::Domain).then_some(c.graph.as_str());
    plain(&spelled(space, graph, Some(&format!("{key}{}", c.name))))
}

/// the steps an act is about, and the graphs of which no step is known
pub(crate) fn steps(touches: &[Touch]) -> String {
    let known: Vec<String> = touches
        .iter()
        .filter_map(|t| Some(plain(&spelled(Space::Flow, Some(&t.flow), Some(t.step.as_deref()?)))))
        .collect();
    let graphs: Vec<String> = touches.iter().filter(|t| t.step.is_none()).map(|t| plain(&t.flow)).collect();
    match (known.is_empty(), graphs.is_empty()) {
        (true, true) => "step unknown, and no graph is known".to_string(),
        (true, false) => format!("step unknown, in {}", graphs.join(", ")),
        (false, true) => format!("steps: {}", known.join(", ")),
        (false, false) => format!("steps: {}; step unknown in {}", known.join(", "), graphs.join(", ")),
    }
}

pub(crate) fn place(p: &Place) -> String {
    let lines = match (p.from_line, p.to_line) {
        (Some(from), Some(to)) if from != to => format!(":{from}-{to}"),
        (Some(from), _) => format!(":{from}"),
        _ => String::new(),
    };
    let name = p.name.as_ref().map(|n| format!(" ({n})")).unwrap_or_default();
    plain(&format!("{}{lines}{name}", p.path))
}

/// the lines that a list and one act alone begin with
fn head(told: &Told<'_>) -> String {
    let mut out = format!("{}: {}, {}", told.id, heading(told.kind), local(told.began));
    out += &match told.ended {
        Some(_) if told.ended_by == Some(EndedBy::Delurio) => " (its session went without ending it)\n".to_string(),
        Some(at) => format!(" to {}\n", local(at)),
        None if told.session_is_over => " (not ended, and its session is over)\n".to_string(),
        None => " (at work)\n".to_string(),
    };
    // as declared, and no proof of who (D:on-behalf-is-declared)
    let whom =
        told.on_behalf_of.map_or_else(|| "it did not say for whom".to_string(), |w| format!("for {w}, as it said"));
    out += &format!("  {}, {}\n", plain(told.agent), plain(&whom));
    out + &told.job.map(|job| format!("  job: {}\n", plain(job))).unwrap_or_default()
}

/// how many places a list names of one act
const PLACES: usize = 3;

/// an act in a list
pub(crate) fn short(told: &Told<'_>) -> String {
    let mut out = head(told);
    for p in told.places.iter().take(PLACES) {
        out += &format!("  {}\n", place(p));
    }
    if told.places.len() > PLACES {
        out += &format!("  and {} more places\n", told.places.len() - PLACES);
    }
    out += &format!("  {}\n", steps(told.touches));
    out + &told.verdict.map(|v| format!("  {}\n", said(v))).unwrap_or_default()
}

/// everything of one act
pub(crate) fn whole(told: &Told<'_>) -> String {
    let mut out = head(told);
    out += &told.why.map(|why| format!("  why: {}\n", plain(why))).unwrap_or_default();
    out += &format!("  session {}", plain(told.session));
    out += &told.parent_session.map(|p| format!(", started by {}", plain(p))).unwrap_or_default();
    let gone = if told.worktree_is_there { "" } else { " (no longer there)" };
    out += &format!("\n  in {}{gone}", plain(told.repository));
    out += &told.commit.map(|c| format!(", at {}", c.chars().take(8).collect::<String>())).unwrap_or_default();
    out.push('\n');
    for p in told.places {
        out += &format!("  {}\n", place(p));
    }
    out += &format!("  {}\n", steps(told.touches));
    if told.evidence.is_empty() {
        out += "\nno evidence: nothing says what it rests on\n";
    }
    for e in &told.evidence {
        out.push('\n');
        out += &evidence(e);
    }
    if let Some(from) = told.graphs_of.as_ref().filter(|_| !told.worktree_is_there) {
        out += &format!("\nits worktree is gone: the answers are of the graphs in {}\n", plain(from));
    }
    out
}

pub(crate) fn tied(link: Link) -> &'static str {
    match link {
        Link::TookFrom => "rests on",
        Link::ComparedWith => "compared with",
        Link::TestedAgainst => "tested against",
    }
}

/// `1 act`, `2 acts`
pub(crate) fn acts(n: usize) -> String {
    format!("{n} act{}", if n == 1 { "" } else { "s" })
}

fn evidence(e: &ToldEvidence<'_>) -> String {
    let mut out = format!("{} {} ", e.id, tied(e.link));
    if let Some(w) = &e.word {
        out += &format!("the word of {}, {}", plain(w.by), w.at);
        out += &w.place.map(|p| format!(", {}", plain(p))).unwrap_or_default();
        out.push('\n');
        out.extend(w.text.lines().map(|l| format!("  {}\n", plain(l))));
    }
    if let Some(app) = e.app {
        out += &format!("the app as it is\n  {}\n", plain(app));
    }
    if let Some(clause) = e.clause {
        let by = if e.given_by == GivenBy::Citation { ", which the code cites" } else { "" };
        out += &format!("{}{by}\n", citation(clause));
    }
    if let Some(a) = &e.answers {
        out += match a.exists {
            Answer::Yes => "  is it there: yes\n",
            Answer::No => "  is it there: no, it is no longer in the graph\n",
            Answer::Unknown => "  is it there: not known, its graph cannot be read\n",
        };
        out += &match (a.read_before, &a.read_how) {
            (Answer::Yes, Some(ReadHow::FileRead)) => "  read before: yes, in its file\n".to_string(),
            (Answer::Yes, _) => "  read before: yes\n".to_string(),
            _ => "  read before: not known, nothing shows it\n".to_string(),
        };
        out += match a.same {
            Answer::Yes => "  still the same: yes\n",
            Answer::No => "  still the same: no, it changed after this\n",
            Answer::Unknown => "  still the same: not known\n",
        };
    }
    if e.clause.is_some() || e.judged_by.is_some() {
        let by = match e.judged_by {
            Some(Judge::Check) => ", by delurio check",
            Some(Judge::Replay) => ", by a replay",
            Some(Judge::Agent) => ", by an agent",
            None => "",
        };
        out += &match e.result {
            "agrees" => format!("  does the repository do it: yes{by}\n"),
            "differs" => format!("  does the repository do it: no{by}\n"),
            "graphSilent" => format!("  does the repository do it: the graph says nothing of it{by}\n"),
            _ => "  does the repository do it: not known, nobody has checked yet\n".to_string(),
        };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clause_is_written_so_that_cite_finds_it() {
        let of = |graph: &str, kind: &str, name: &str| {
            citation(&Clause { graph: graph.into(), kind: kind.into(), name: name.into() })
        };
        assert_eq!(of("shop.pay", "guard", "mayPay"), "F(shop.pay) `mayPay`");
        assert_eq!(of("shop.pay", "need", "pay-once"), "F(shop.pay) `needs/pay-once`");
        assert_eq!(of("shop.api", "refusal", "pay.NO_CARD"), "D:pay.NO_CARD");
        assert_eq!(of("shop.web", "page", "cart"), "N:shop.web/cart");
    }

    #[test]
    fn times_and_texts() {
        assert_eq!(text_of(Time(1_798_627_551_123)), "2026-12-30T10:45:51.123Z");
        assert_eq!(plain("a\u{1b}[2Jb\nc"), "a [2Jb c");
    }
}
