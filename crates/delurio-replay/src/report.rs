//! What a replay found, on this machine: its lines on stdout, and each flow's replay.md, replay.json, coverage.json and
//! pictures in a folder of its own.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use sha2::{Digest, Sha256};

use crate::home::{FlowResult, Outcome};

/// the only files a result writes, whatever names it gives
const REPORTS: [&str; 3] = ["replay.md", "replay.json", "coverage.json"];

/// A text of the engine's or the app's as a terminal may show it: one line, with no control character in it.
pub fn plain(text: &str) -> String {
    text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// The lines a flow's result says.
pub fn lines(flow: &str, r: &FlowResult) -> String {
    let word = match r.outcome {
        Outcome::Matched => "matched",
        Outcome::Mismatch => "does not match",
        Outcome::CouldNotRun => "could not run",
    };
    let plural = |n: u32, one: &str| format!("{n} {one}{}", if n == 1 { "" } else { "s" });
    let mut out = format!("{flow}: {word} ({}, {})\n", plural(r.walks, "walk"), plural(r.steps, "step"));
    for p in &r.problems {
        let _ = writeln!(out, "  {} > {}", plain(&p.walk), plain(&p.step));
        for (what, text) in [("the graph expects", &p.expected), ("the app showed", &p.showed)] {
            if !text.is_empty() {
                let _ = writeln!(out, "    {what}: {}", plain(text));
            }
        }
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
        let name = Sha256::digest(&bytes).iter().fold(String::new(), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        });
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
    fn what_the_app_showed_cannot_write_to_the_terminal() {
        let said = lines("shop.pay", &result());
        assert!(said.starts_with("shop.pay: does not match (1 walk, 4 steps)\n"), "{said}");
        assert!(!said.contains('\u{1b}') && said.contains("the app showed: two lines"), "{said}");
    }
}
