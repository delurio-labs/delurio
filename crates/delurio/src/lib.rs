//! delurio: the open checker and page of delurio-graph/0 (SPEC.md). Reads graph files and nothing else: no account, no
//! model, and no network but to fetch, once, the release a project's file pins (project.rs). Only `login`, `whoami`,
//! `logout` and `replay` (delurio-replay) meet delurio's own service. The port of cli.ts: `run` is the whole command
//! line, for the binary and the npm package's bin. Only `extract` (delurio-extract) runs a project's code.

pub mod act;
pub mod acts;
pub mod affected;
pub mod cite;
pub mod claims;
pub mod project;
pub mod steps;

use act::replayed::TestActs;
use act::{ACT_USAGE, HOOK, act_main};
use acts::{ACTS_USAGE, acts_main};
use affected::affected_main;
use cite::{CITE_USAGE, cite_main};
use claims::{CLAIMS_USAGE, claims_main};
use delurio_core::affected::AFFECTED_USAGE;
use delurio_core::check::{CHECK_USAGE, check_main};
use delurio_core::coverage::{COVERAGE_USAGE, coverage_main};
use delurio_core::diff::{DIFF_USAGE, diff_main};
use delurio_core::init::{INIT_USAGE, init_main, keep_schemas};
use delurio_core::openapi_export::{OPENAPI_USAGE, openapi_main};
use delurio_core::pin::package_note;
use delurio_extract::{EXTRACT_USAGE, extract_main};
use delurio_page::command::{PAGE_USAGE, page_main, usage};
use delurio_replay::{LOGIN_USAGE, REPLAY_USAGE, login_main, replay_main};
use project::{Before, NO_SWITCH, before, not_run, with_settings};

/// the hidden command an editor's check child runs (`delurio_check::child::Program::this`)
const CHILD_CHECK: &str = "__check";

/// the language server (delurio-lsp): it reads the project's file itself, and serves a folder pinned to this release or to
/// none; it runs no other release, and fetches none (F(lsp.serve) `refusing`)
const LSP: &str = "lsp";

/// the sign-in of this machine, whatever project it is run in: they read no project's file, and no release it pins may
/// stand between a person and their sign-in
const SIGN_IN: [&str; 3] = ["login", "whoami", "logout"];

const COMMANDS: [&str; 13] = [
    "check", "diff", "affected", "claims", "coverage", "openapi", "extract", "page", "init", "replay", "cite", "act",
    "acts",
];

/// whether the arguments ask for help and not for a run
fn asks_help(args: &[String]) -> bool {
    args.iter().any(|a| a == "--help" || a == "-h")
}

/// the usage of one command, `None` for a name that is no command
fn usage_of(command: &str) -> Option<&'static str> {
    Some(match command {
        "check" => CHECK_USAGE,
        "diff" => DIFF_USAGE,
        "affected" => AFFECTED_USAGE,
        "claims" => CLAIMS_USAGE,
        "coverage" => COVERAGE_USAGE,
        "openapi" => OPENAPI_USAGE,
        "extract" => EXTRACT_USAGE,
        "page" => PAGE_USAGE,
        "init" => INIT_USAGE,
        "replay" => REPLAY_USAGE,
        "cite" => CITE_USAGE,
        "act" => ACT_USAGE,
        "acts" => ACTS_USAGE,
        LSP => delurio_lsp::LSP_USAGE,
        c if SIGN_IN.contains(&c) => LOGIN_USAGE,
        _ => return None,
    })
}

/// `delurio <args>`: the exit code. A command first reads the project's file, `delurio.yaml` (SPEC.md §14): where it
/// pins another release, that release runs the command; where it pins this one, the command runs here, `check` and
/// `page` with its settings where no flag gives them, and `.delurio/schemas/` is kept this release's.
pub fn run(args: &[String]) -> i32 {
    // an agent program takes a failure of its hook for its agent's to mend: what keeps it from running is said, no more
    if matches!(args, [command, hook, ..] if command == "act" && hook == HOOK) {
        let _ = std::panic::catch_unwind(|| ran(args));
        return 0;
    }
    ran(args)
}

fn ran(args: &[String]) -> i32 {
    // the check an editor runs in a child (delurio-check): its request on stdin, never the project's file, as the editor
    // that starts it has read that already
    if args.first().map(String::as_str) == Some(CHILD_CHECK) {
        return delurio_check::request::child_main();
    }
    // help is answered before anything is read, fetched or run: the project's file and the release it pins too
    if let Some(usage) = args.first().and_then(|c| usage_of(c)).filter(|_| asks_help(&args[1..])) {
        eprintln!("usage:\n{usage}");
        return 0;
    }
    if args.first().map(String::as_str) == Some(LSP) {
        return delurio_lsp::lsp_main(&args[1..], delurio_lsp::check_program(args));
    }
    if let Some(command) = args.first().map(String::as_str).filter(|c| SIGN_IN.contains(c)) {
        return login_main(command, &args[1..]);
    }
    let Some(command) = args.first().map(String::as_str).filter(|c| COMMANDS.contains(c)) else {
        eprintln!(
            "{}\n{CITE_USAGE}\n{ACT_USAGE}\n{ACTS_USAGE}\n{}\n{CLAIMS_USAGE}\n{EXTRACT_USAGE}\n{LOGIN_USAGE}\n{REPLAY_USAGE}",
            usage(),
            delurio_lsp::LSP_USAGE
        );
        return if args.is_empty() || asks_help(args) { 0 } else { 1 };
    };
    let no_switch = args.iter().any(|a| a == NO_SWITCH);
    let rest: Vec<String> = args[1..].iter().filter(|a| *a != NO_SWITCH).cloned().collect();
    let mut file = None;
    let rest = match before(command, &rest, no_switch) {
        Before::Broken => return not_run(command),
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
            let rest = with_settings(command, &rest, &config);
            file = Some(config);
            rest
        }
    };
    match command {
        "check" => check_main(&rest),
        "diff" => diff_main(&rest),
        "affected" => affected_main(&rest),
        "claims" => claims_main(&rest),
        "coverage" => coverage_main(&rest),
        "openapi" => openapi_main(&rest),
        "extract" => extract_main(&rest),
        "page" => page_main(&rest),
        "cite" => cite_main(&rest),
        "act" => act_main(&rest),
        "acts" => acts_main(&rest),
        "replay" => replay_main(&rest, file.as_deref(), &TestActs::default()),
        _ => init_main(&rest, no_switch),
    }
}
