//! What a check child is asked, and what it does with it (`delurio __check`). The request is one JSON document on the
//! child's stdin: which check, the settings `delurio check` takes from its flags, and for a part's check (T1) the
//! editor's buffers that check reads, laid by the child over the disk; the folder's (T2) reads the saved files. Nothing is written to a temporary tree: the child reads the folder in place,
//! so a finding's file is the folder's own, and the project's file, the pin and the application's code read as they do
//! for `delurio check`. The child prints what `delurio check --format sarif` prints, and exits with its code.

use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use delurio_core::check::{check_main, check_part_main, mark_baseline, sarif_text};
use delurio_core::sources::{self, Overlay, Sources};
use delurio_core::units::check_shared;

use crate::plan::{Part, Plan, Reads};

/// the request's format: a child that reads another says so and checks nothing
pub const VERSION: u32 = 1;

/// the editor's unsaved buffers, by absolute path: a text, or None for a file deleted in the editor
pub type Buffers = BTreeMap<String, Option<Arc<str>>>;

/// which check a child runs
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Run {
    /// `delurio check <folder>`: the whole folder's (T2, and T1 where it is checked whole)
    Check { folder: String },
    /// a unit's check (T1), as `Check` but for its citations, which name graphs a unit does not read (SPEC.md §16)
    Unit { folder: String },
    /// the check of the files of no unit (`units::check_shared`): T1 of a shared file
    Shared { root: String, units: Vec<String> },
}

/// the editor's text of one file
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Buffer {
    /// absolute
    pub path: String,
    /// None: deleted in the editor, though the disk still holds it
    pub text: Option<String>,
}

/// what a check child is asked
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// `VERSION`
    pub version: u32,
    pub run: Run,
    /// `--app <folder>`; None is `--no-app`
    pub app: Option<String>,
    /// `--strict`: the exit code is 2 when an error is found
    pub strict: bool,
    /// `--baseline <file>`
    pub baseline: Option<String>,
    /// the editor's buffers the check reads, laid over the disk
    pub buffers: Vec<Buffer>,
}

/// the settings `delurio check` takes from its flags or the project's file
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    /// `--app <folder>`; None is `--no-app`
    pub app: Option<String>,
    pub strict: bool,
    pub baseline: Option<String>,
}

impl Request {
    /// T1: the check of `part` on the unsaved text, given the buffers its reads hold (`plan::Reads::holds`): the
    /// unit's reads with the editor's text over them (F(lsp.serve) `checkingUnit`; its need
    /// `unit-findings-equal-the-check`)
    pub fn part(plan: &Plan, part: &Part, reads: &Reads, buffers: &Buffers, settings: &Settings) -> Request {
        let run = match part {
            Part::Unit(unit) => Run::Unit { folder: unit.clone() },
            Part::Shared => Run::Shared { root: plan.root.clone(), units: plan.units.to_vec() },
            Part::Whole => Run::Check { folder: plan.root.clone() },
        };
        Request::of(run, buffers.iter().filter(|(path, _)| reads.holds(path)), settings)
    }

    /// T2: the whole folder's check on its saved files, given no buffer: what `delurio check` finds, no more and no
    /// fewer (F(lsp.serve) `checkingFolder`)
    pub fn folder(plan: &Plan, settings: &Settings) -> Request {
        Request::of(Run::Check { folder: plan.root.clone() }, std::iter::empty(), settings)
    }

    fn of<'b>(
        run: Run,
        buffers: impl Iterator<Item = (&'b String, &'b Option<Arc<str>>)>,
        settings: &Settings,
    ) -> Request {
        Request {
            version: VERSION,
            run,
            app: settings.app.clone(),
            strict: settings.strict,
            baseline: settings.baseline.clone(),
            buffers: buffers
                .map(|(path, text)| Buffer { path: path.clone(), text: text.as_deref().map(str::to_string) })
                .collect(),
        }
    }

    /// the request as its child reads it
    pub fn to_json(&self) -> Vec<u8> {
        // a request is strings and lists of them: serde_json writes every one
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// the folder as the child reads it: the disk, with the buffers over it
    pub fn sources(&self) -> Arc<dyn Sources> {
        let mut over = Overlay::on_disk();
        for b in &self.buffers {
            match &b.text {
                Some(text) => over.put(&b.path, text.as_str()),
                None => over.delete(&b.path),
            }
        }
        Arc::new(over)
    }

    /// `delurio check`'s arguments for `folder`
    pub fn check_args(&self, folder: &str) -> Vec<String> {
        let mut args = vec![folder.to_string(), "--format".to_string(), "sarif".to_string()];
        if self.strict {
            args.push("--strict".to_string());
        }
        match &self.app {
            Some(app) => args.extend(["--app".to_string(), app.clone()]),
            None => args.push("--no-app".to_string()),
        }
        if let Some(baseline) = &self.baseline {
            args.extend(["--baseline".to_string(), baseline.clone()]);
        }
        args
    }
}

/// `delurio __check`: the request on stdin, the check's SARIF on stdout, its exit code. The CLI's main thread runs it,
/// as it runs `delurio check`, so a unit's check is the same run with the same stack. A request it cannot read is said
/// on stderr, with exit 1 and nothing on stdout.
pub fn child_main() -> i32 {
    let mut input = Vec::new();
    if let Err(e) = io::stdin().lock().read_to_end(&mut input) {
        eprintln!("delurio __check: the request cannot be read: {e}");
        return 1;
    }
    // its version first, so a request of another says so rather than what it lacks
    let read = serde_json::from_slice::<serde_json::Value>(&input).map_err(|e| e.to_string()).and_then(|value| {
        match value.get("version").and_then(serde_json::Value::as_u64) {
            Some(v) if v == u64::from(VERSION) => serde_json::from_value::<Request>(value).map_err(|e| e.to_string()),
            v => {
                Err(format!("of version {}; this one reads {VERSION}", v.map_or("none".to_string(), |v| v.to_string())))
            }
        }
    });
    drop(input);
    let request = match read {
        Ok(r) => r,
        Err(why) => {
            eprintln!("delurio __check: the request is not one: {why}");
            return 1;
        }
    };
    let sources = request.sources();
    match &request.run {
        Run::Check { folder } => {
            let args = request.check_args(folder);
            sources::reading(sources, || check_main(&args))
        }
        Run::Unit { folder } => {
            let args = request.check_args(folder);
            sources::reading(sources, || check_part_main(&args))
        }
        Run::Shared { root, units } => {
            let mut report = check_shared(root, units, request.app.as_deref(), &sources);
            if let Some(baseline) = &request.baseline
                && let Err(message) = sources::reading(sources.clone(), || mark_baseline(&mut report, baseline))
            {
                eprintln!("error: {message}");
                return 1;
            }
            let mut stdout = io::stdout().lock();
            let _ = stdout.write_all(sarif_text(&report, request.strict).as_bytes());
            let _ = stdout.flush();
            report.exit_code(request.strict)
        }
    }
}
