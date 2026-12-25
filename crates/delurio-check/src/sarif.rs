//! A check child's SARIF read back into the check's findings, so an editor places them on ranges as it places its own
//! (delurio-lang's `Diagnostic`, the plan's §4.3): the child prints what `delurio check --format sarif` prints, and
//! that is all an editor gets from it, as it is all a pinned version released before `delurio lsp` gives (§5.3,
//! `pinBeforeLsp`).
//!
//! SARIF holds of each finding its rule, level and words, its file, line and column, the graph and element it is about,
//! and its baseline state: read back, they are the check's own (`tests/sarif.rs` holds it on every finding of the
//! examples and of a broken folder). The graph and the element are written as one name, `<graph>/<element>`, and each
//! may hold a `/` (a broken graph's is its folder, a schema finding's element a pointer): they are split where the
//! finding's own fingerprint, `rule|graph|element` hashed, says (at the first `/` where none does, as another
//! release's SARIF may print them otherwise). A note's words are kept but not its place, so a note read back is placed
//! at its finding's place.

use delurio_core::check::{BaselineState, CheckResult, Level, Note, sha256_hex};
use delurio_core::nodepath::resolve;
use serde_json::Value;

/// what a check child found, read from its SARIF
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// the findings, in the check's order; each file absolute
    pub results: Vec<CheckResult>,
    /// the check's exit code (`invocations[0].exitCode`)
    pub exit: i32,
    /// what the check said once rather than as a finding each (`toolExecutionNotifications`)
    pub said: Vec<String>,
    /// the version of the checker that wrote it (`tool.driver.version`)
    pub version: String,
}

/// the findings of `sarif`, whose files are relative to `cwd` (the working directory of the child that wrote it, an
/// editor's own: a child is started where its editor runs); Err with what is not as `delurio check` writes it
pub fn read(sarif: &str, cwd: &str) -> Result<Found, String> {
    let doc: Value = serde_json::from_str(sarif).map_err(|e| format!("the check's SARIF is no JSON: {e}"))?;
    let run = doc
        .get("runs")
        .and_then(Value::as_array)
        .and_then(|runs| runs.first())
        .ok_or("the check's SARIF has no run")?;
    let version = run.pointer("/tool/driver/version").and_then(Value::as_str).unwrap_or_default().to_string();
    let invocation = run.pointer("/invocations/0");
    let exit = invocation
        .and_then(|i| i.get("exitCode"))
        .and_then(Value::as_i64)
        .ok_or("the check's SARIF has no exit code")?;
    let said = invocation
        .and_then(|i| i.get("toolExecutionNotifications"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|n| n.pointer("/message/text").and_then(Value::as_str).map(str::to_string))
        .collect();
    // a citation in the application's code is under its folder, which is said from the one the child ran in
    let app = run.pointer("/originalUriBaseIds/APPROOT/uri").and_then(Value::as_str).unwrap_or(".").to_string();
    let results = run
        .get("results")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(i, r)| {
            result(r, cwd, &app).ok_or_else(|| format!("the check's SARIF result {i} is not one delurio writes"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let exit = i32::try_from(exit).map_err(|_| "the check's exit code is out of range".to_string())?;
    Ok(Found { results, exit, said, version })
}

fn result(r: &Value, cwd: &str, app: &str) -> Option<CheckResult> {
    let text = |at: &str| r.pointer(at).and_then(Value::as_str);
    let number = |at: &str| r.pointer(at).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok());
    let level = match text("/level")? {
        "error" => Level::Error,
        "warning" => Level::Warning,
        "note" => Level::Note,
        _ => return None,
    };
    let at = "/locations/0/physicalLocation";
    let base = if text(&format!("{at}/artifactLocation/uriBaseId")) == Some("APPROOT") { app } else { "." };
    let file = resolve(&[cwd, base, text(&format!("{at}/artifactLocation/uri"))?]);
    let (line, column) = (number(&format!("{at}/region/startLine"))?, number(&format!("{at}/region/startColumn"))?);
    let rule = text("/ruleId")?;
    let named = text("/locations/0/logicalLocations/0/fullyQualifiedName")?;
    let print = text("/fingerprints/delurio~1v1");
    let (graph, element) = named
        .match_indices('/')
        .map(|(at, _)| (&named[..at], &named[at + 1..]))
        .find(|(graph, element)| print == Some(&fingerprint(rule, graph, element)))
        .or_else(|| named.split_once('/'))?;
    let notes = r
        .pointer("/codeFlows/0/threadFlows/0/locations")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|l| l.pointer("/location/message/text").and_then(Value::as_str))
        .map(|message| Note { file: file.clone(), line, column, message: message.to_string() })
        .collect();
    let baseline_state = match text("/baselineState") {
        None => None,
        Some("new") => Some(BaselineState::New),
        Some("unchanged") => Some(BaselineState::Unchanged),
        Some(_) => return None,
    };
    Some(CheckResult {
        rule: rule.to_string(),
        level,
        file,
        line,
        column,
        message: text("/message/text")?.to_string(),
        graph: graph.to_string(),
        element: element.to_string(),
        notes,
        baseline_state,
    })
}

/// what the check prints as a finding's `delurio/v1` fingerprint: the first 32 hex digits of the SHA-256 of
/// `rule|graph|element` (check.rs `fingerprint`)
fn fingerprint(rule: &str, graph: &str, element: &str) -> String {
    let mut hex = sha256_hex(format!("{rule}|{graph}|{element}").as_bytes());
    hex.truncate(32);
    hex
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_not_delurios_sarif_is_said() {
        assert!(read("{", "/w").unwrap_err().contains("no JSON"));
        assert!(read("{\"runs\":[]}", "/w").unwrap_err().contains("no run"));
        assert!(read("{\"runs\":[{\"results\":[]}]}", "/w").unwrap_err().contains("no exit code"));
        let odd = r#"{"runs":[{"invocations":[{"exitCode":0}],"results":[{"level":"loud"}]}]}"#;
        assert_eq!(read(odd, "/w").unwrap_err(), "the check's SARIF result 0 is not one delurio writes");
    }

    #[test]
    fn a_file_is_made_absolute_from_the_childs_folder() {
        let sarif = r#"{"runs":[{"tool":{"driver":{"version":"0.27.0"}},"invocations":[{"exitCode":2,
            "toolExecutionNotifications":[{"level":"note","message":{"text":"no app"}}]}],
            "results":[{"ruleId":"x","level":"error","message":{"text":"ğ ş 日本語"},
            "locations":[{"physicalLocation":{"artifactLocation":{"uri":"../g/düzenle/flow.yaml"},
            "region":{"startLine":3,"startColumn":7}},"logicalLocations":[{"fullyQualifiedName":"a.b/states/x/on"}]}]}]}]}"#;
        let found = read(sarif, "/w/app").unwrap();
        assert_eq!(
            (found.exit, found.version.as_str(), found.said.as_slice()),
            (2, "0.27.0", &["no app".to_string()][..])
        );
        let r = &found.results[0];
        assert_eq!((r.file.as_str(), r.line, r.column), ("/w/g/düzenle/flow.yaml", 3, 7));
        assert_eq!((r.graph.as_str(), r.element.as_str(), r.message.as_str()), ("a.b", "states/x/on", "ğ ş 日本語"));
    }
}
