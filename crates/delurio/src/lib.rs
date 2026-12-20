//! delurio: the open checker and page of delurio-graph/0 (SPEC.md). Reads graph files and nothing else: no account, no
//! model, and no network but to fetch, once, the release a project's file pins (project.rs). The port of cli.ts: `run`
//! is the whole command line, for the binary and the npm package's bin.

pub mod affected;
pub mod lsp;
pub mod project;

use affected::affected_main;
use delurio_core::check::check_main;
use delurio_core::coverage::coverage_main;
use delurio_core::diff::diff_main;
use delurio_core::init::{init_main, keep_schemas};
use delurio_core::openapi_export::openapi_main;
use delurio_core::pin::package_note;
use delurio_page::command::{page_main, usage};
use project::{Before, NO_SWITCH, before, with_settings};

/// the hidden command an editor's check child runs (`delurio_check::child::Program::this`)
const CHILD_CHECK: &str = "__check";

/// the language server (lsp.rs): it reads the project's file itself, and serves a folder pinned to this release or to
/// none; it runs no other release, and fetches none (F(lsp.serve) `refusing`)
const LSP: &str = "lsp";

const COMMANDS: [&str; 7] = ["check", "diff", "affected", "coverage", "openapi", "page", "init"];

/// `delurio <args>`: the exit code. A command first reads the project's file, `delurio.yaml` (SPEC.md §14): where it
/// pins another release, that release runs the command; where it pins this one, the command runs here, `check` and
/// `page` with its settings where no flag gives them, and `.delurio/schemas/` is kept this release's.
pub fn run(args: &[String]) -> i32 {
    // the check an editor runs in a child (delurio-check): its request on stdin, never the project's file, as the editor
    // that starts it has read that already
    if args.first().map(String::as_str) == Some(CHILD_CHECK) {
        return delurio_check::request::child_main();
    }
    if args.first().map(String::as_str) == Some(LSP) {
        return lsp::lsp_main(&args[1..], lsp::check_program(args));
    }
    let Some(command) = args.first().map(String::as_str).filter(|c| COMMANDS.contains(c)) else {
        eprintln!("{}\n{}", usage(), lsp::LSP_USAGE);
        return if args.is_empty() || args.iter().any(|a| a == "--help") { 0 } else { 1 };
    };
    let no_switch = args.iter().any(|a| a == NO_SWITCH);
    let rest: Vec<String> = args[1..].iter().filter(|a| *a != NO_SWITCH).cloned().collect();
    let rest = match before(command, &rest, no_switch) {
        Before::Broken => return 1,
        Before::Ran(code) => return code,
        Before::NoFile => rest,
        Before::Here(config) => {
            if config.version == delurio_core::check::VERSION
                && command != "init"
                && let Err(why) = keep_schemas(&config.dir)
            {
                eprintln!("delurio: note: {why}");
            }
            if command == "check"
                && let Some(note) = package_note(&config)
            {
                eprintln!("delurio check: note: {note}");
            }
            if command != "check" {
                for line in config.problem_lines(".") {
                    eprintln!("{line}");
                }
            }
            with_settings(command, &rest, &config)
        }
    };
    match command {
        "check" => check_main(&rest),
        "diff" => diff_main(&rest),
        "affected" => affected_main(&rest),
        "coverage" => coverage_main(&rest),
        "openapi" => openapi_main(&rest),
        "page" => page_main(&rest),
        _ => init_main(&rest, no_switch),
    }
}
