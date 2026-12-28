//! The findings the server shows, by tier (the desktop plan's §5.1; F(lsp.serve) `serving`'s diagnostics), and how
//! they become LSP's.
//!
//! - **T0** is a file's own findings (the check's `schema` findings of it) and its flow folder's load (`load`,
//!   `format-newer`), of the text as it is now: kept for each file and folder T0 has read.
//! - **T1** is a part's check (a unit's, the shared files', or the folder's where it is checked whole) and **T2** the
//!   folder's: each kept by file, placed in the text its check read, with its age.
//!
//! A file shows its T0 findings, and of T1 and T2 the newer check that covers it: its part's T1, or T2, whichever read
//! the later text. That check's findings of the rules T0 gives are left out where T0 has read the file or the folder,
//! as T0's are the same findings of a newer text; a check that gave no findings (CHECK_TOO_LARGE, CHECK_FAILED) says
//! so in one finding and leaves the tier below it shown. A T1 or T2 finding older than the text says its tier and its
//! age in its words (`stale-findings-say-their-age`); every finding says its tier in its `source`, and with no pin,
//! the version that gave it (`unpinned-findings-say-so`). An editor with words of its own for the age, as the desktop
//! has, asks for it apart (`AGES_CAPABILITY`): each finding's `data` then holds when its check read the text
//! (`checkedAt`, in ms of the Unix epoch), and the message says no age. A client with no place for either may ask that
//! such a finding is left out until its check has read the text (`STALE_SETTING`), and that none under a level is
//! published (`LEAST_SETTING`); a check that gave no findings says so all the same.

use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use delurio_check::plan::{Part, Plan};
use delurio_core::check::{Level, VERSION};
use delurio_core::nodepath::resolve;
use delurio_lang::diag::span;
use delurio_lang::workspace::key;
use delurio_lang::{Age, Diagnostic, LineIndex, Place, Snapshot, Tier};

use super::{ENC, range};
use crate::uri::uri_of;

/// the rules whose findings T0 gives of a text: a file's schema, a flow folder's load
const T0_FILE_RULE: &str = "schema";
const T0_FOLDER_RULES: [&str; 2] = ["load", "format-newer"];

/// one check's findings (T1 of a part, or T2), by file
pub(crate) struct Tiered {
    pub tier: Tier,
    /// T1's part; None for T2
    pub part: Option<Part>,
    /// what it read, and when: the snapshot its request was made of
    pub age: Option<Age>,
    pub by_file: HashMap<String, Vec<Diagnostic>>,
    /// a check that gave no findings: why, as one finding on the file it was asked for
    pub failed: Option<Diagnostic>,
}

impl Tiered {
    pub fn part(part: Part) -> Tiered {
        Tiered { tier: Tier::T1, part: Some(part), age: None, by_file: HashMap::new(), failed: None }
    }

    pub fn folder() -> Tiered {
        Tiered { tier: Tier::T2, part: None, age: None, by_file: HashMap::new(), failed: None }
    }

    fn generation(&self) -> u64 {
        self.age.map_or(0, |a| a.generation)
    }
}

/// what an editor was last sent for a file
pub(crate) struct Published {
    /// whether one of its T1 or T2 findings was older than the text then
    pub stale: bool,
    diagnostics: Vec<Value>,
}

pub(crate) struct Findings {
    /// T0: each file's own findings, by file
    pub t0: HashMap<String, Vec<Diagnostic>>,
    /// T0: each flow folder's load, by folder
    pub loads: HashMap<String, Option<Diagnostic>>,
    pub t1: HashMap<Part, Tiered>,
    pub t2: Option<Tiered>,
    /// a folder not served: its one finding (F(lsp.serve) `refusing`)
    pub refusal: Option<Diagnostic>,
    pub published: HashMap<String, Published>,
    /// the working directory of the check children: a broken graph's `graph` is its folder from there
    cwd: String,
    /// whether the editor says the ages itself
    ages_apart: bool,
    /// the least level published
    least: Level,
    /// whether a T1 or T2 finding older than the text is left out
    hide_stale: bool,
}

impl Findings {
    /// none yet, published as these are: under a new pin the client's own choices hold
    pub fn emptied(&self) -> Findings {
        Findings::new(self.cwd.clone(), self.ages_apart, self.least, self.hide_stale)
    }

    pub fn new(cwd: String, ages_apart: bool, least: Level, hide_stale: bool) -> Findings {
        Findings {
            t0: HashMap::new(),
            loads: HashMap::new(),
            t1: HashMap::new(),
            t2: None,
            refusal: None,
            published: HashMap::new(),
            cwd,
            ages_apart,
            least,
            hide_stale,
        }
    }

    /// a check's findings, in place of its last ones; a folder's check that gave none keeps the last ones shown
    pub fn put(&mut self, mut tiered: Tiered) {
        match tiered.part.clone() {
            Some(part) => {
                self.t1.insert(part, tiered);
            }
            None => {
                if tiered.failed.is_some()
                    && let Some(last) = self.t2.take()
                {
                    (tiered.by_file, tiered.age) = (last.by_file, last.age);
                }
                self.t2 = Some(tiered);
            }
        }
    }

    /// every file a finding is on
    pub fn files(&self) -> BTreeSet<String> {
        let mut out: BTreeSet<String> = self.t0.keys().cloned().collect();
        out.extend(self.loads.values().flatten().map(|d| d.path().to_string()));
        for t in self.t1.values().chain(&self.t2) {
            out.extend(t.by_file.keys().cloned());
            out.extend(t.failed.iter().map(|d| d.path().to_string()));
        }
        out.extend(self.refusal.iter().map(|d| d.path().to_string()));
        out
    }

    /// the findings a file shows (the module's rules); `plan` gives a file's part
    pub fn shown<'a>(&'a self, path: &str, plan: Option<&Plan>) -> Vec<&'a Diagnostic> {
        if let Some(refusal) = &self.refusal {
            return if refusal.path() == path { vec![refusal] } else { Vec::new() };
        }
        let mut out: Vec<&Diagnostic> = Vec::new();
        out.extend(self.t0.get(path).into_iter().flatten());
        out.extend(self.loads.values().flatten().filter(|d| d.path() == path));
        let t1 = plan.and_then(|p| p.part_of(path)).and_then(|part| self.t1.get(&part));
        let t2 = self.t2.as_ref();
        let ran = |t: Option<&'a Tiered>| t.filter(|t| t.failed.is_none() || !t.by_file.is_empty());
        let newer = match (ran(t1), ran(t2)) {
            (Some(a), Some(b)) => Some(if a.generation() > b.generation() { a } else { b }),
            (a, b) => a.or(b),
        };
        if let Some(t) = newer {
            out.extend(t.by_file.get(path).into_iter().flatten().filter(|d| !self.given_by_t0(d)));
        }
        for t in [t1, t2].into_iter().flatten() {
            out.extend(t.failed.iter().filter(|d| d.path() == path));
        }
        out
    }

    /// whether T0 gives a check's finding of a newer text: a file's schema finding where T0 read the file, a load
    /// where T0 loaded the folder
    fn given_by_t0(&self, d: &Diagnostic) -> bool {
        let rule = d.finding.rule.as_str();
        (rule == T0_FILE_RULE && self.t0.contains_key(d.path()))
            || (T0_FOLDER_RULES.contains(&rule)
                && self.loads.contains_key(&key(&resolve(&[&self.cwd, &d.finding.graph]))))
    }

    /// LSP's diagnostics of a file, in the snapshot's text, and whether one of them is older than it; `label` is what
    /// every finding says of its version where the folder has no pin
    pub fn lsp(&self, path: &str, plan: Option<&Plan>, snap: &Snapshot, label: Option<&str>) -> (Vec<Value>, bool) {
        let mut stale_any = false;
        let mut out = Vec::new();
        for d in self.shown(path, plan) {
            let refusal = self.refusal.as_ref().is_some_and(|r| std::ptr::eq(r, d));
            let stale = d.tier != Tier::T0 && !refusal && d.stale(snap);
            stale_any |= stale;
            // what the server says of itself is said whatever is left out
            let of_server = refusal || d.finding.rule.starts_with("CHECK_");
            if !of_server && ((stale && self.hide_stale) || severity(d.finding.level) > severity(self.least)) {
                continue;
            }
            let mut said = lsp_diagnostic(d, snap, stale && !self.ages_apart, if refusal { None } else { Some(label) });
            said["data"]["stale"] = json!(stale);
            if self.ages_apart {
                said["data"]["checkedAt"] = json!(epoch_ms(d.age.at));
            }
            out.push(said);
        }
        (out, stale_any)
    }

    /// whether `diagnostics` differ from what the editor was last sent for the file; they are then what it is sent
    pub fn changed(&mut self, path: &str, diagnostics: &[Value], stale: bool) -> bool {
        match self.published.get_mut(path) {
            Some(last) if last.diagnostics == diagnostics => {
                last.stale = stale;
                false
            }
            None if diagnostics.is_empty() => false,
            _ => {
                if diagnostics.is_empty() {
                    self.published.remove(path);
                } else {
                    self.published.insert(path.to_string(), Published { stale, diagnostics: diagnostics.to_vec() });
                }
                true
            }
        }
    }
}

/// a level as LSP counts it: the graver, the lower
fn severity(level: Level) -> u8 {
    match level {
        Level::Error => 1,
        Level::Warning => 2,
        Level::Note => 3,
    }
}

/// a finding as LSP's diagnostic: on its range in the snapshot's text, its rule as its code, its tier (and, with no
/// pin, the version) as its source, its age in its words where they are to say it; `tiered` None for the pin's
/// finding, which is of no tier
fn lsp_diagnostic(d: &Diagnostic, snap: &Snapshot, say_age: bool, tiered: Option<Option<&str>>) -> Value {
    let f = &d.finding;
    let tier = d.tier.as_str();
    let source = match tiered {
        None => "delurio".to_string(),
        Some(None) => format!("delurio {tier}"),
        Some(Some(label)) => format!("delurio {label} {tier}"),
    };
    let mut message = f.message.clone();
    if say_age {
        message.push_str(&format!(" ({tier}, checked {} ago: the text changed since)", ago(d.age)));
    }
    let mut out = json!({
        "range": range(d.range_in(snap, ENC)),
        "severity": severity(f.level),
        "code": f.rule,
        "source": source,
        "message": message,
        "data": { "tier": tier, "generation": d.age.generation, "stale": false, "version": VERSION },
    });
    if !f.notes.is_empty() {
        let related: Vec<Value> = f
            .notes
            .iter()
            .map(|n| {
                let path = key(&n.file);
                let text = snap.text(&path).unwrap_or_default();
                let lines = LineIndex::new(&text);
                let bytes = span(&text, &lines, Place::new(n.line, n.column), None);
                json!({ "location": { "uri": uri_of(&path), "range": range(lines.range(&text, bytes, ENC)) }, "message": n.message })
            })
            .collect();
        out["relatedInformation"] = Value::Array(related);
    }
    out
}

/// an instant in ms of the Unix epoch: the same number each time it is asked, or a finding sent twice would not be the
/// same one
fn epoch_ms(at: Instant) -> u64 {
    static START: LazyLock<(Instant, SystemTime)> = LazyLock::new(|| (Instant::now(), SystemTime::now()));
    let (instant, system) = *START;
    let then = match at.checked_duration_since(instant) {
        Some(after) => system + after,
        None => system - instant.duration_since(at),
    };
    then.duration_since(UNIX_EPOCH).ok().and_then(|d| u64::try_from(d.as_millis()).ok()).unwrap_or_default()
}

/// how long ago a check read its text, in the largest whole unit
fn ago(age: Age) -> String {
    let s = age.at.elapsed().as_secs();
    match s {
        0..60 => format!("{s} s"),
        60..3600 => format!("{} min", s / 60),
        _ => format!("{} h", s / 3600),
    }
}
