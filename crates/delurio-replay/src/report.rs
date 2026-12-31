//! What a replay found, on this machine: its lines on stdout, and each flow's replay.md, replay.json, coverage.json and
//! pictures in a folder of its own.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;

use crate::gallery::{plural, sha256};
use crate::home::{FlowResult, Outcome};

/// the only files a result writes, whatever names it gives
const REPORTS: [&str; 3] = ["replay.md", "replay.json", "coverage.json"];

/// A text of the engine's or the app's as a terminal may show it: one line, with no control character in it.
pub fn plain(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// The folder a flow's reports go in: the letters a name may hold on every system.
pub fn folder_name(name: &str) -> String {
    let safe: String =
        name.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
    let safe = safe.trim_matches(['.', '_']).to_string();
    if safe.is_empty() { "flow".into() } else { safe }
}

/// The lines a flow's result says.
pub fn lines(flow: &str, r: &FlowResult) -> String {
    let (word, counted) = match (r.outcome, &r.gallery) {
        (Outcome::Matched, Some(g)) => ("is as it should be", g.counted()),
        (Outcome::Mismatch, Some(g)) => ("is not as it should be", g.counted()),
        (outcome, _) => {
            let word = match outcome {
                Outcome::Matched => "matched",
                Outcome::Mismatch => "does not match",
                Outcome::CouldNotRun => "could not run",
            };
            (word, format!("{}, {}", plural(r.walks as usize, "walk"), plural(r.steps as usize, "step")))
        }
    };
    let mut out = format!("{flow}: {word} ({counted})\n");
    for p in &r.problems {
        // a gallery's are of a state, and of no walk
        let walk = if p.walk.is_empty() { String::new() } else { format!("{} > ", plain(&p.walk)) };
        let _ = writeln!(out, "  {walk}{}", plain(&p.step));
        for (what, text) in [("the graph expects", &p.expected), ("the app showed", &p.showed)] {
            if !text.is_empty() {
                let _ = writeln!(out, "    {what}: {}", plain(text));
            }
        }
    }
    for n in &r.not_walked {
        let why = if n.why.is_empty() { String::new() } else { format!(": {}", plain(&n.why)) };
        let _ = writeln!(out, "  not walked: {}{why}", plain(&n.walk));
    }
    out
}

/// Writes a flow's reports and pictures into its folder of `out`, in place of the last replay's.
///
/// # Errors
/// When the folder or a file cannot be written.
pub fn write(out: &Path, folder: &str, r: &FlowResult) -> std::io::Result<PathBuf> {
    let at = out.join(folder);
    std::fs::create_dir_all(&at)?;
    for name in REPORTS {
        let file = at.join(name);
        match r.reports.get(name) {
            Some(text) => std::fs::write(&file, text)?,
            None if file.exists() => std::fs::remove_file(&file)?,
            None => {}
        }
    }
    for picture in &r.pictures {
        let extension = match picture.kind.as_str() {
            "image/png" => "png",
            "image/jpeg" => "jpg",
            _ => continue,
        };
        // it is named by what it holds, so its name is made here and never taken from the engine
        let Ok(bytes) = BASE64.decode(&picture.data) else { continue };
        let name = sha256(&bytes);
        if name == picture.sha256 {
            std::fs::write(at.join(format!("{name}.{extension}")), bytes)?;
        }
    }
    Ok(at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    fn result() -> FlowResult {
        serde_json::from_value(serde_json::json!({
            "binding": "b", "outcome": "mismatch", "walks": 1, "steps": 4,
            "problems": [{ "walk": "main", "step": "Pay\u{1b}[2J", "expected": "a button", "showed": "two\nlines" }],
            "reports": { "replay.md": "# r", "../../evil": "x", "replay.json": "{}" },
            "pictures": [
                { "sha256": "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824", "type": "image/png", "data": "aGVsbG8=" },
                { "sha256": "../../evil", "type": "image/png", "data": "aGVsbG8=" }
            ]
        }))
        .unwrap()
    }

    #[test]
    fn a_result_writes_only_its_own_files() {
        let f = Folder::with(&[("out/x/coverage.json", "the last replay's")]);
        let at = write(&f.path("out"), "x", &result()).unwrap();
        let mut names: Vec<String> =
            std::fs::read_dir(at).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!(names.len(), 3, "{names:?}");
        assert!(names[0].ends_with(".png") && names[1..] == ["replay.json", "replay.md"], "{names:?}");
        assert_eq!(std::fs::read_dir(f.path("")).unwrap().count(), 1);
    }

    #[test]
    fn a_walk_that_was_not_made_is_said_with_why() {
        let r: FlowResult = serde_json::from_value(serde_json::json!({
            "binding": "b", "outcome": "matched", "walks": 2, "steps": 5,
            "notWalked": [{ "walk": "Ends with: The code is wrong", "why": "wrongCode is skipped:\u{1b} no code is wrong here" }]
        }))
        .unwrap();
        assert_eq!(
            lines("shop.pay", &r),
            "shop.pay: matched (2 walks, 5 steps)\n  \
             not walked: Ends with: The code is wrong: wrongCode is skipped:  no code is wrong here\n"
        );
    }

    #[test]
    fn what_the_app_showed_cannot_write_to_the_terminal() {
        let said = lines("shop.pay", &result());
        assert!(said.starts_with("shop.pay: does not match (1 walk, 4 steps)\n"), "{said}");
        assert!(!said.contains('\u{1b}') && said.contains("the app showed: two lines"), "{said}");
    }
}
