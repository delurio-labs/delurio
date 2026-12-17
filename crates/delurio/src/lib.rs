//! delurio: the open checker and page of delurio-graph/0 (SPEC.md). Reads graph files and nothing else: no network, no
//! account, no model. The port of cli.ts: `run` is the whole command line, for the binary and the npm package's bin.

pub mod affected;

use affected::affected_main;
use delurio_core::check::VERSION;
use delurio_core::check::check_main;
use delurio_core::coverage::coverage_main;
use delurio_core::diff::diff_main;
use delurio_core::init::init_main;
use delurio_core::openapi_export::openapi_main;
use delurio_page::command::{page_main, usage};

/// `delurio <args>`: the exit code. A command first says, on stderr, when the delurio that runs is not the one the
/// repository pins (delurio_core::pin): its graphs are held to the pinned release's rules everywhere else.
pub fn run(args: &[String]) -> i32 {
    let command = args.first().map(String::as_str);
    if matches!(command, Some("check" | "diff" | "affected" | "coverage" | "openapi" | "page"))
        && let Some(note) = delurio_core::pin::mismatch(".", VERSION)
    {
        eprintln!("{note}");
    }
    match command {
        Some("check") => check_main(&args[1..]),
        Some("diff") => diff_main(&args[1..]),
        Some("affected") => affected_main(&args[1..]),
        Some("coverage") => coverage_main(&args[1..]),
        Some("openapi") => openapi_main(&args[1..]),
        Some("page") => page_main(&args[1..]),
        Some("init") => init_main(&args[1..]),
        _ => {
            eprintln!("{}", usage());
            if args.is_empty() || args.iter().any(|a| a == "--help") { 0 } else { 1 }
        }
    }
}
