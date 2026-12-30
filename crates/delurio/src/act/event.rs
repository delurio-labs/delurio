//! What an agent program tells its hook: Claude Code (code.claude.com/docs/en/hooks) and Codex
//! (learn.chatgpt.com/docs/hooks). Their words are read here and nowhere else. Neither documents the answer of each of
//! its tools, so what is not there, or is of another form than it was, tells nothing and is no error.

use delurio_core::nodepath::resolve;
use serde_json::Value;

use super::patch::{Piece, line};

/// Codex, by its own name
pub const CODEX: &str = "Codex";

/// what the event says happened
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Told {
    pub session: Option<String>,
    /// the agent program, by its own name
    pub agent: &'static str,
    /// the session is over
    pub is_over: bool,
    pub edits: Vec<Edit>,
    /// text that the agent was given, and the files it may be of
    pub shown: Option<Shown>,
}

/// One file the agent changed.
#[derive(Debug, PartialEq, Eq)]
pub struct Edit {
    /// absolute
    pub path: String,
    /// where it was, for a file that moved
    pub from: Option<String>,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum What {
    Pieces(Vec<Piece>),
    /// the file is new
    Made,
    Gone,
    /// that it changed, and not where
    Somewhere,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Shown {
    pub text: String,
    pub of: Source,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Source {
    /// absolute
    File(String),
    /// a shell command, and the folder it ran in: it names the files, and is kept nowhere
    Command { command: String, folder: String },
}

/// how much of an answer Claude Code gives the agent when it puts the whole of it in a file
const PREVIEW: usize = 2000;

/// None for what is no event of an agent program
pub fn read(text: &str) -> Option<Told> {
    let event: Value = serde_json::from_str(text).ok()?;
    let word = |key: &str| event[key].as_str();
    let name = word("hook_event_name")?;
    let mut told = Told {
        session: word("session_id").map(str::to_string),
        // only Codex numbers its turns
        agent: if event["turn_id"].is_string() { CODEX } else { "Claude Code" },
        is_over: name == "SessionEnd",
        ..Told::default()
    };
    if name != "PostToolUse" {
        return Some(told);
    }
    let folder = word("cwd").unwrap_or(".");
    let (input, answer) = (&event["tool_input"], &event["tool_response"]);
    match word("tool_name")? {
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => told.edits.extend(edited(folder, input, answer)),
        "apply_patch" => told.edits = patched(folder, input["command"].as_str().unwrap_or_default()),
        "Bash" => {
            let command = input["command"].as_str().unwrap_or_default().to_string();
            told.edits = by_shell(folder, &command, &answer["bashEditDiff"]);
            let output = answer.as_str().or_else(|| answer["stdout"].as_str()).or_else(|| answer["output"].as_str());
            let is_cut = answer["persistedOutputPath"].is_string();
            let text = output.map(|o| if is_cut { o.chars().take(PREVIEW).collect() } else { o.to_string() });
            let of = Source::Command { command, folder: folder.to_string() };
            told.shown = text.filter(|t| !t.is_empty()).map(|text| Shown { text, of });
        }
        "Read" => {
            let file = &answer["file"];
            if let (Some(path), Some(text)) = (file["filePath"].as_str(), file["content"].as_str()) {
                let of = Source::File(resolve(&[folder, path]));
                told.shown = Some(Shown { text: text.to_string(), of });
            }
        }
        _ => {}
    }
    Some(told)
}

/// one of Claude Code's own edits
fn edited(folder: &str, input: &Value, answer: &Value) -> Option<Edit> {
    let named = answer["filePath"].as_str().or_else(|| input["file_path"].as_str());
    let path = resolve(&[folder, named.or_else(|| input["notebook_path"].as_str())?]);
    let what = match pieces(&answer["structuredPatch"]) {
        Some(p) if !p.is_empty() => What::Pieces(p),
        _ if answer["type"] == "create" => What::Made,
        // what it was and no difference: the same text was written again
        Some(_) if answer["originalFile"].is_string() => return None,
        _ => What::Somewhere,
    };
    Some(Edit { path, from: None, what })
}

/// the hunks of a structured patch; None where it is none
fn pieces(patch: &Value) -> Option<Vec<Piece>> {
    let piece = |hunk: &Value| {
        let lines = hunk["lines"].as_array()?.iter().filter_map(|l| line(l.as_str()?)).collect();
        Some(Piece { at: hunk["newStart"].as_u64().and_then(|n| usize::try_from(n).ok()), after: None, lines })
    };
    patch.as_array()?.iter().map(piece).collect()
}

/// The git commands that put no commit's files in the worktree. Any other may (`pull`, `checkout`, an alias of one), and
/// the agent did not write what it brings.
#[rustfmt::skip]
const BRINGS_NONE: [&str; 32] = [
    "add", "apply", "blame", "branch", "cat-file", "check-ignore", "commit", "config", "describe", "diff", "fetch",
    "for-each-ref", "format-patch", "grep", "hash-object", "init", "log", "ls-files", "ls-tree", "merge-base", "mv",
    "push", "reflog", "remote", "rev-list", "rev-parse", "rm", "shortlog", "show", "status", "tag", "version",
];

/// Whether a command's changes may be a commit's and not the agent's. Only the word after `git` or `gh` tells: another
/// may be of a message or a file's name.
fn brings_files(command: &str) -> bool {
    let words: Vec<&str> = command.split(|c: char| c.is_whitespace() || "'\"`;|&(){}".contains(c)).collect();
    let is_program = |word: &str, name: &str| word == name || word.ends_with(&format!("/{name}"));
    words.iter().enumerate().any(|(i, word)| {
        let mut after = words[i + 1..].iter().filter(|w| !w.is_empty());
        if is_program(word, "gh") {
            let of = (after.next().copied(), after.next().copied());
            return matches!(of, (Some("pr" | "co"), Some("checkout" | "co")) | (Some("repo"), Some("clone" | "sync")));
        }
        if !is_program(word, "git") {
            return false;
        }
        while let Some(said) = after.next() {
            match *said {
                "-C" | "-c" | "--git-dir" | "--work-tree" | "--namespace" => drop(after.next()),
                option if option.starts_with('-') => {}
                named => return !BRINGS_NONE.contains(&named),
            }
        }
        false
    })
}

/// What a shell command changed, where the program found it out: a best effort of its own.
fn by_shell(folder: &str, command: &str, diff: &Value) -> Vec<Edit> {
    // with other commands at work beside it, it is not known whose change this is
    if diff["shared"] == true || brings_files(command) {
        return Vec::new();
    }
    let named = |list: &str| -> Vec<String> {
        let paths = diff[list].as_array().into_iter().flatten().filter_map(Value::as_str);
        paths.map(|p| resolve(&[folder, p])).collect()
    };
    let (made, gone) = (named("createdFiles"), named("deletedFiles"));
    let mut out: Vec<Edit> = Vec::new();
    for file in diff["files"].as_array().into_iter().flatten() {
        let Some(path) = file["filePath"].as_str().map(|p| resolve(&[folder, p])) else { continue };
        if made.contains(&path) || gone.contains(&path) {
            continue;
        }
        let what = pieces(&file["hunks"]).filter(|p| !p.is_empty()).map_or(What::Somewhere, What::Pieces);
        out.push(Edit { path, from: None, what });
    }
    let whole = |path: String, what: What| Edit { path, from: None, what };
    let changed = named("changedFiles").into_iter().filter(|p| !made.contains(p) && !gone.contains(p));
    let changed: Vec<String> = changed.filter(|p| !out.iter().any(|e| e.path == *p)).collect();
    out.extend(changed.into_iter().map(|p| whole(p, What::Somewhere)));
    out.extend(made.iter().map(|p| whole(p.clone(), What::Made)));
    out.extend(gone.iter().map(|p| whole(p.clone(), What::Gone)));
    out
}

/// The files of a patch in Codex's own form (`*** Begin Patch`).
fn patched(folder: &str, patch: &str) -> Vec<Edit> {
    let mut out: Vec<Edit> = Vec::new();
    for text in patch.lines() {
        if let Some(said) = text.strip_prefix("*** ") {
            let path = |p: &str| resolve(&[folder, p.trim()]);
            let edit = |p: &str, what: What| Edit { path: path(p), from: None, what };
            if let Some(p) = said.strip_prefix("Add File: ") {
                out.push(edit(p, What::Made));
            } else if let Some(p) = said.strip_prefix("Delete File: ") {
                out.push(edit(p, What::Gone));
            } else if let Some(p) = said.strip_prefix("Update File: ") {
                out.push(edit(p, What::Pieces(Vec::new())));
            } else if let (Some(to), Some(last)) = (said.strip_prefix("Move to: "), out.last_mut()) {
                last.from = Some(std::mem::replace(&mut last.path, path(to)));
            }
            continue;
        }
        let Some(Edit { what: What::Pieces(pieces), .. }) = out.last_mut() else { continue };
        if let Some(after) = text.strip_prefix("@@") {
            let after = Some(after.trim().to_string()).filter(|a| !a.is_empty());
            pieces.push(Piece { after, ..Piece::default() });
        } else if let Some(line) = line(text) {
            if pieces.is_empty() {
                pieces.push(Piece::default());
            }
            if let Some(piece) = pieces.last_mut() {
                piece.lines.push(line);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::patch::Side;
    use super::*;

    fn told(tool: &str, input: Value, answer: Value) -> Told {
        let event = json!({
            "hook_event_name": "PostToolUse", "session_id": "s", "cwd": "/shop",
            "tool_name": tool, "tool_input": input, "tool_response": answer,
        });
        read(&event.to_string()).unwrap()
    }

    fn edit(path: &str, what: What) -> Edit {
        Edit { path: path.into(), from: None, what }
    }

    #[test]
    fn an_edit_of_claude_code_is_its_pieces() {
        let hunk = json!({ "oldStart": 1, "oldLines": 1, "newStart": 3, "newLines": 1, "lines": ["-a", "+b"] });
        let answer = json!({ "filePath": "/shop/a.ts", "structuredPatch": [hunk], "originalFile": "a" });
        let t = told("Edit", json!({ "file_path": "/shop/a.ts" }), answer);
        let lines = vec![(Side::Taken, "a".to_string()), (Side::Added, "b".to_string())];
        let piece = Piece { at: Some(3), after: None, lines };
        assert_eq!((t.agent, t.edits), ("Claude Code", vec![edit("/shop/a.ts", What::Pieces(vec![piece]))]));

        let written = |answer: Value| told("Write", json!({ "file_path": "b.ts" }), answer).edits;
        assert_eq!(written(json!({ "type": "create", "structuredPatch": [] })), [edit("/shop/b.ts", What::Made)]);
        // the same text again is no change, and an answer of another form says only that there was one
        assert_eq!(written(json!({ "type": "update", "structuredPatch": [], "originalFile": "x" })), []);
        assert_eq!(written(json!("done")), [edit("/shop/b.ts", What::Somewhere)]);
    }

    #[test]
    fn a_shell_command_changed_what_its_program_found() {
        let diff = json!({
            "files": [{ "filePath": "/shop/a.ts", "hunks": [] }],
            "changedFiles": ["/shop/a.ts", "/shop/b.ts"], "createdFiles": ["/shop/c.ts"], "deletedFiles": ["/shop/d.ts"],
        });
        let by = |command: &str, diff: &Value| {
            told("Bash", json!({ "command": command }), json!({ "stdout": "", "bashEditDiff": diff })).edits
        };
        let all = [
            edit("/shop/a.ts", What::Somewhere),
            edit("/shop/b.ts", What::Somewhere),
            edit("/shop/c.ts", What::Made),
            edit("/shop/d.ts", What::Gone),
        ];
        assert_eq!(by("sed -i s/a/b/ a.ts", &diff), all);
        for brings in ["git -C /shop pull --ff-only", "cd /shop && /usr/bin/git co main", "sh -c 'git merge x'"] {
            assert_eq!(by(brings, &diff), [], "{brings}");
        }
        assert_eq!(by("gh pr checkout 12", &diff), []);
        for own in ["sed -i s/a/b/ a.ts && git -c a.b=c commit -am 'restore the total'", "make widgit pull"] {
            assert_eq!(by(own, &diff), all, "{own}");
        }
        let mut shared = diff.clone();
        shared["shared"] = json!(true);
        assert_eq!(by("sed -i s/a/b/ a.ts", &shared), []);
        assert_eq!(by("ls", &Value::Null), []);
    }

    #[test]
    fn only_what_the_agent_was_given_was_shown() {
        let long = "x".repeat(5000);
        let shown = |answer: Value| told("Bash", json!({ "command": "cat a" }), answer).shown.map(|s| s.text.len());
        assert_eq!(shown(json!({ "stdout": long })), Some(5000));
        assert_eq!(shown(json!({ "stdout": long, "persistedOutputPath": "/t/1" })), Some(PREVIEW));
        assert_eq!(shown(json!({ "stdout": "" })), None);
        let t = told("Read", json!({}), json!({ "type": "text", "file": { "filePath": "/shop/a", "content": "t" } }));
        assert_eq!(t.shown, Some(Shown { text: "t".into(), of: Source::File("/shop/a".into()) }));
    }

    #[test]
    fn a_patch_of_codex_is_read_by_its_files() {
        let patch = "*** Begin Patch\n*** Add File: n.ts\n+one\n*** Delete File: g.ts\n*** Update File: a.ts\n\
                     *** Move to: b.ts\n@@ function pay() {\n one\n-two\n+2\n*** End Patch\n";
        let event = json!({
            "hook_event_name": "PostToolUse", "session_id": "s", "turn_id": "t", "cwd": "/shop",
            "tool_name": "apply_patch", "tool_input": { "command": patch }, "tool_response": "ok",
        });
        let t = read(&event.to_string()).unwrap();
        let lines =
            vec![(Side::Both, "one".to_string()), (Side::Taken, "two".to_string()), (Side::Added, "2".to_string())];
        let piece = Piece { at: None, after: Some("function pay() {".into()), lines };
        let moved =
            Edit { path: "/shop/b.ts".into(), from: Some("/shop/a.ts".into()), what: What::Pieces(vec![piece]) };
        assert_eq!(t.agent, "Codex");
        assert_eq!(t.edits, [edit("/shop/n.ts", What::Made), edit("/shop/g.ts", What::Gone), moved]);
    }

    #[test]
    fn what_is_no_event_tells_nothing() {
        assert_eq!(read("not json"), None);
        assert_eq!(read("{}"), None);
        let over = read(r#"{"hook_event_name":"SessionEnd","session_id":"s","reason":"clear"}"#).unwrap();
        assert!(over.is_over && over.edits.is_empty());
        let other = read(r#"{"hook_event_name":"Stop","session_id":"s"}"#).unwrap();
        assert!(!other.is_over && other.edits.is_empty() && other.shown.is_none());
    }
}
