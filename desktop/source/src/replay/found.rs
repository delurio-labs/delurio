//! What a replay found, from the reports its program wrote in the folder and from what it said.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;

use delurio_core::binding::report_folder;
use serde::Deserialize;

use super::{Ended, Plan, text_of};

/// How a step of the flow did, the worst of the walks that came to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum StepResult {
    /// No walk came to it.
    NotReached,
    /// It was as the graph has it.
    Matched,
    /// It was not.
    Differs,
}

/// A step that was not as the graph has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Differs {
    /// The step's id in the flow.
    pub step: Option<String>,
    /// The step as the report calls it.
    pub title: String,
    /// What the graph expects.
    pub expected: String,
    /// What the app showed.
    pub seen: String,
}

/// A walk that was not made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotMade {
    /// The walk.
    pub walk: String,
    /// Why not.
    pub why: String,
}

/// What a replay that walked the flow found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// Each step that a walk has, by its id.
    pub steps: BTreeMap<String, StepResult>,
    /// What differed, in the walks' order.
    pub differs: Vec<Differs>,
    /// What was not walked.
    pub not_made: Vec<NotMade>,
    /// The run's page in the panel.
    pub page: Option<String>,
    /// Whether the report reached delurio.
    pub has_arrived: bool,
    /// Whether every picture that was to be sent did.
    pub has_pictures: bool,
}

#[derive(Deserialize)]
struct Report {
    walks: Vec<Walk>,
}

#[derive(Deserialize)]
struct Walk {
    #[serde(default)]
    id: String,
    title: String,
    status: String,
    detail: Option<String>,
    #[serde(default)]
    steps: Vec<Step>,
}

#[derive(Deserialize)]
struct Step {
    state: Option<String>,
    title: String,
    status: String,
    #[serde(default)]
    checks: Vec<Check>,
    url: Option<Check>,
    then: Option<Then>,
}

#[derive(Deserialize)]
struct Check {
    #[serde(default)]
    node: String,
    #[serde(default)]
    expect: String,
    #[serde(default)]
    find: String,
    status: String,
    saw: Option<String>,
}

#[derive(Deserialize)]
struct Then {
    #[serde(default)]
    how: String,
    status: String,
    detail: Option<String>,
}

/// Whether the engine says by this that something was not as the graph has it.
fn is_problem(status: &str) -> bool {
    matches!(status, "mismatch" | "not found" | "error" | "not bound")
}

impl Step {
    fn problems(&self) -> Vec<(String, String)> {
        let checks = self.checks.iter().filter(|check| is_problem(&check.status)).map(|check| {
            let of = if check.find.is_empty() { &check.node } else { &check.find };
            (format!("{of}: {}", check.expect), check.saw.clone().unwrap_or_else(|| check.status.clone()))
        });
        let url = self.url.iter().filter(|url| is_problem(&url.status));
        let url = url.map(|url| (url.expect.clone(), url.saw.clone().unwrap_or_else(|| url.status.clone())));
        let then = self.then.iter().filter(|then| is_problem(&then.status));
        let then = then.map(|then| (then.how.clone(), then.detail.clone().unwrap_or_else(|| then.status.clone())));
        checks.chain(url).chain(then).collect()
    }
}

impl Found {
    /// Adds what one binding's report says.
    fn add(&mut self, report: Report) {
        for walk in report.walks {
            // one to an end that no scenario reaches says nothing of the app; the main story, and one that is asked for, do
            let is_asked_for = walk.id == "main" || walk.id.starts_with("walks-");
            if walk.status == "not bound" && walk.steps.is_empty() && !is_asked_for {
                self.not_made.push(NotMade { walk: walk.title, why: walk.detail.unwrap_or_default() });
                continue;
            }
            let before = self.differs.len();
            for step in walk.steps {
                let problems = step.problems();
                let result = match step.status.as_str() {
                    _ if !problems.is_empty() => StepResult::Differs,
                    "pass" | "passes through" => StepResult::Matched,
                    status if is_problem(status) => StepResult::Differs,
                    _ => StepResult::NotReached,
                };
                if let Some(state) = &step.state {
                    let kept = self.steps.entry(state.clone()).or_insert(result);
                    *kept = result.max(*kept);
                }
                let problem =
                    |(expected, seen)| Differs { step: step.state.clone(), title: step.title.clone(), expected, seen };
                self.differs.extend(problems.into_iter().map(problem));
            }
            if is_problem(&walk.status) && self.differs.len() == before {
                // it went wrong at none of its steps
                self.not_made.push(NotMade { walk: walk.title, why: walk.detail.unwrap_or(walk.status) });
            }
        }
    }
}

/// When each report of a plan was written last, before its replay: one from then is not of it.
#[derive(Clone, Debug)]
pub struct Before(BTreeMap<String, Option<SystemTime>>);

impl Plan {
    fn report_of(&self, name: &str) -> PathBuf {
        self.reports_in().join(report_folder(name)).join("replay.json")
    }

    fn written(&self, name: &str) -> Option<SystemTime> {
        fs::metadata(self.report_of(name)).and_then(|file| file.modified()).ok()
    }

    /// The reports as they are before a replay.
    #[must_use]
    pub fn before(&self) -> Before {
        Before(self.reports.iter().map(|name| (name.clone(), self.written(name))).collect())
    }

    /// What the replay found, once its program ended and said that it walked the flow.
    #[must_use]
    pub fn found(&self, before: &Before, ended: &Ended) -> Found {
        let did_not_arrive =
            |what: &str| lines_of(&ended.complained).any(|line| line.starts_with(what) && line.contains(NOT_ARRIVED));
        let mut found = Found {
            page: ended.said.lines().rev().find(|line| is_page(line)).map(str::to_owned),
            has_arrived: !did_not_arrive("the report of ") && !did_not_arrive("the end of the run"),
            has_pictures: !did_not_arrive("a picture of "),
            ..Found::default()
        };
        for name in &self.reports {
            let now = self.written(name);
            let is_new = now.is_some() && now != before.0.get(name).copied().flatten();
            let read = || serde_json::from_str(&text_of(&self.report_of(name)).ok()?).ok();
            match is_new.then(read).flatten() {
                Some(report) => found.add(report),
                // it could not be walked while another one was, or its report could not be written: what was said is left
                None => found.not_made.push(NotMade { walk: name.clone(), why: said_of(name, &ended.said) }),
            }
        }
        found
    }
}

const NOT_ARRIVED: &str = " did not reach the panel";

fn lines_of(complained: &str) -> impl DoubleEndedIterator<Item = &str> {
    complained.lines().filter_map(|line| line.strip_prefix("delurio replay: "))
}

/// Whether a line is the address of a page, and nothing else.
fn is_page(line: &str) -> bool {
    line.strip_prefix("https://").is_some_and(|rest| {
        !rest.starts_with('/') && rest.bytes().all(|byte| byte.is_ascii_graphic()) && !rest.contains(['@', '\\'])
    })
}

/// What was said of a binding's walks under its name.
fn said_of(name: &str, said: &str) -> String {
    let of_it = |line: &&str| line.strip_prefix(name).is_some_and(|rest| rest.starts_with(": "));
    let mut lines = said.lines().skip_while(|line| !of_it(line));
    let first = lines.next().and_then(|line| line.strip_prefix(name)).map(|rest| rest[2..].to_owned());
    let why =
        lines.take_while(|line| line.starts_with(' ')).find_map(|line| line.trim().strip_prefix("the app showed: "));
    why.map(str::to_owned).or(first).unwrap_or_default()
}

impl Ended {
    /// Why the program could not do what it was asked to, in its own words.
    #[must_use]
    pub fn why(&self) -> String {
        let mut own = lines_of(&self.complained).filter(|line| !line.contains(NOT_ARRIVED));
        let why = own.next_back().or_else(|| self.complained.lines().rev().find(|line| !line.trim().is_empty()));
        why.unwrap_or_default().trim().chars().take(1000).collect()
    }

    /// Whether the panel does not let this person replay in the project.
    #[must_use]
    pub fn is_refused(&self) -> bool {
        self.why().starts_with("you may not replay in this project")
    }

    /// Whether what it says is that nobody is signed in.
    #[must_use]
    pub fn is_nobody(&self) -> bool {
        self.complained.contains("nobody is signed in")
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::path::Path;

    use super::super::tests::shop;
    use super::*;

    const BINDING: &str = "kind: binding\nflow: shop.pay\napps: { web: 'http://localhost:5173' }\n";
    const REPORT: &str = r#"{"schema":"delurio-replay/0","flow":"shop.pay","walks":[
        {"id":"main","title":"The main story","status":"mismatch","steps":[
            {"n":1,"state":"idle","title":"Choose a card","status":"pass","checks":[],"then":{"event":"PAY","how":"press Pay","status":"pass"}},
            {"n":2,"state":"paying","title":"Take the payment","status":"mismatch","checks":[
                {"node":"pay","expect":"a button named Pay","find":"","status":"not found","saw":"no button of that name"},
                {"node":"back","expect":"a link","find":"","status":"pass"}]},
            {"n":3,"state":"done","title":"Paid","status":"not reached","checks":[]}]},
        {"id":"exit-2","title":"Ends with: Paid","status":"pass","steps":[
            {"n":1,"state":"idle","title":"Choose a card","status":"passes through"},
            {"n":2,"state":"paying","title":"Take the payment","status":"pass"}]},
        {"id":"exit-1","title":"The card is refused","status":"not bound","detail":"no scenario reaches it","steps":[]}]}"#;

    fn write(at: &Path, name: &str, text: &str) -> std::io::Result<()> {
        let folder = at.join(".delurio/replay").join(name);
        fs::create_dir_all(&folder)?;
        fs::write(folder.join("replay.json"), text)
    }

    #[test]
    fn a_report_is_told_by_its_steps() -> Result<(), Box<dyn std::error::Error>> {
        let (dir, place) = shop(BINDING)?;
        let plan = Plan::read(&place, "graphs/pay/flow.yaml")?;
        let before = plan.before();
        write(dir.path(), "shop.pay", REPORT)?;
        let said = "shop.pay: does not match (3 walks, 5 steps)\nhttps://app.delur.io/w/a/p/b/replays/c\nthe app does not match the graphs\n";
        let found = plan.found(&before, &Ended { code: Some(1), said: said.into(), complained: String::new() });
        let steps = [("done", StepResult::NotReached), ("idle", StepResult::Matched), ("paying", StepResult::Differs)];
        assert_eq!(found.steps, steps.map(|(step, result)| (step.to_owned(), result)).into());
        let differs = Differs {
            step: Some("paying".into()),
            title: "Take the payment".into(),
            expected: "pay: a button named Pay".into(),
            seen: "no button of that name".into(),
        };
        assert_eq!(found.differs, [differs]);
        let not_made = NotMade { walk: "The card is refused".into(), why: "no scenario reaches it".into() };
        assert_eq!(found.not_made, [not_made]);
        assert_eq!(found.page.as_deref(), Some("https://app.delur.io/w/a/p/b/replays/c"));
        assert!(found.has_arrived && found.has_pictures);
        Ok(())
    }

    #[test]
    fn a_report_from_before_is_not_of_this_replay() -> Result<(), Box<dyn std::error::Error>> {
        let (dir, place) = shop(BINDING)?;
        let plan = Plan::read(&place, "graphs/pay/flow.yaml")?;
        write(dir.path(), "shop.pay", REPORT)?;
        let said = "shop.pay: could not run (0 walks, 0 steps)\n  main\n    the app showed: the sign-in did not work\n";
        let ended = Ended { code: Some(1), said: said.into(), complained: String::new() };
        let found = plan.found(&plan.before(), &ended);
        assert!(found.steps.is_empty());
        assert_eq!(found.not_made, [NotMade { walk: "shop.pay".into(), why: "the sign-in did not work".into() }]);
        Ok(())
    }

    #[test]
    fn what_did_not_arrive_is_known() -> Result<(), Box<dyn std::error::Error>> {
        let (_dir, place) = shop(BINDING)?;
        let plan = Plan::read(&place, "graphs/pay/flow.yaml")?;
        let of = |complained: &str| {
            let found = plan.found(&plan.before(), &Ended { complained: complained.into(), ..Ended::default() });
            (found.has_arrived, found.has_pictures)
        };
        assert_eq!(of(""), (true, true));
        assert_eq!(of("delurio replay: the report of shop.pay did not reach the panel: offline\n"), (false, true));
        assert_eq!(of("delurio replay: the end of the run did not reach the panel: offline\n"), (false, true));
        assert_eq!(of("delurio replay: a picture of shop.pay did not reach the panel: offline\n"), (true, false));
        Ok(())
    }

    #[test]
    fn only_a_page_is_opened() {
        assert!(is_page("https://app.delur.io/w/a/p/b"));
        for line in
            ["http://app.delur.io/", "https:///x", "https://a b", "https://a@b/", "file:///etc", "https://ş.example"]
        {
            assert!(!is_page(line), "{line}");
        }
    }

    #[test]
    fn why_it_did_not_run_is_its_own_last_word() {
        let of = |complained: &str| Ended { complained: complained.into(), ..Ended::default() };
        let refused =
            of("fetching delurio's engine\ndelurio replay: you may not replay in this project: ask an owner\n");
        assert!(refused.is_refused());
        assert_eq!(of("delurio replay: no Chromium\n").why(), "no Chromium");
        assert_eq!(of("thread panicked\n\n").why(), "thread panicked");
        assert!(of("delurio whoami: nobody is signed in: run delurio login\n").is_nobody());
    }
}
