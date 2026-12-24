//! delurio (dev): `delurio lsp` in Zed (F(lsp.serve)), from the release the folder's repository pins. A dev extension:
//! it is installed from this folder (README.md) and never published.
//!
//! Zed runs an extension in a sandbox that reads no file outside its own folder: neither the user's cache of releases
//! nor a `delurio.yaml` above the folder that is open. So the choice is made by a script run with Zed's own Node
//! (`host.js`), on the very files the VS Code extension chooses with (`editors/vscode/server.js` and `schemas.js`):
//! the two editors start the same delurio for a folder, and give its files the same schemas.
//!
//! Zed asks an extension for nothing in a folder the person has not trusted, so all of this runs after the trust.

use std::path::Path;

use serde::Deserialize;
use zed_extension_api::process::Command as Process;
use zed_extension_api::settings::LspSettings;
use zed_extension_api::{self as zed, Command, LanguageServerId, Result, Worktree, serde_json};

/// the folder of the scripts, in the extension's own
const HOST: &str = "host";
/// the scripts, as they are written there. The `package.json` says they are CommonJS, whatever a folder above says.
const SCRIPTS: [(&str, &str); 4] = [
    ("host.js", include_str!("../host.js")),
    ("server.js", include_str!("../../vscode/server.js")),
    ("schemas.js", include_str!("../../vscode/schemas.js")),
    ("package.json", "{ \"type\": \"commonjs\" }\n"),
];

/// what `host.js choose` answers
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Chosen {
    /// what Zed starts for the folder
    Start { command: String, args: Vec<String> },
    /// why nothing can be, in words for the person
    Missing(String),
}

struct Delurio {
    /// the extension's own folder, absolute, once the scripts are in it; or why they are not
    home: Result<String>,
}

impl Delurio {
    /// what `host.js` answers to `words`, run with Zed's Node in the environment of the folder's shell
    fn ask(&self, worktree: &Worktree, words: &[&str]) -> Result<Vec<u8>> {
        let home = self.home.as_ref().map_err(Clone::clone)?;
        let output = Process::new(zed::node_binary_path()?)
            .arg(format!("{home}/{HOST}/host.js"))
            .args(words.iter().copied())
            .envs(worktree.shell_env())
            .output()?;
        let said = String::from_utf8_lossy(&output.stderr);
        if output.status != Some(0) {
            return Err(format!("host.js {} failed: {}", words[0], said.trim()));
        }
        if !said.trim().is_empty() {
            eprintln!("delurio: {}", said.trim()); // in Zed's own output, `zed --foreground`
        }
        Ok(output.stdout)
    }
}

impl zed::Extension for Delurio {
    fn new() -> Self {
        Delurio { home: write_scripts() }
    }

    fn language_server_command(&mut self, _: &LanguageServerId, worktree: &Worktree) -> Result<Command> {
        let said = self.ask(worktree, &["choose", &worktree.root_path()])?;
        match serde_json::from_slice(&said).map_err(|e| format!("host.js choose: {e}"))? {
            Chosen::Start { command, args } => Ok(Command { command, args, env: worktree.shell_env() }),
            Chosen::Missing(why) => Err(why),
        }
    }

    /// The schemas of the delurio that serves the folder, for Zed's own YAML and JSON servers. Zed asks this for every
    /// language server it starts.
    fn language_server_additional_workspace_configuration(
        &mut self,
        id: &LanguageServerId,
        target: &LanguageServerId,
        worktree: &Worktree,
    ) -> Result<Option<serde_json::Value>> {
        if !matches!(target.as_ref(), "yaml-language-server" | "json-language-server") {
            return Ok(None);
        }
        // a build of the CLI the person's settings name serves the folder in place of the pinned release
        let binary = LspSettings::for_worktree(id.as_ref(), worktree)?.binary;
        let path = binary.and_then(|b| b.path).unwrap_or_default();
        let home = self.home.clone()?;
        let said = self.ask(worktree, &["settings", target.as_ref(), &worktree.root_path(), &home, &path])?;
        serde_json::from_slice(&said).map_err(|e| format!("host.js settings: {e}"))
    }
}

/// writes the scripts into the extension's own folder; that folder, absolute
fn write_scripts() -> Result<String> {
    let home = std::env::current_dir().map_err(|e| format!("the extension's folder is not known: {e}"))?;
    let host = Path::new(HOST);
    std::fs::create_dir_all(host).map_err(|e| format!("{HOST} cannot be made in {}: {e}", home.display()))?;
    for (name, text) in SCRIPTS {
        std::fs::write(host.join(name), text)
            .map_err(|e| format!("{HOST}/{name} cannot be written in {}: {e}", home.display()))?;
    }
    Ok(home.to_string_lossy().into_owned())
}

zed::register_extension!(Delurio);
