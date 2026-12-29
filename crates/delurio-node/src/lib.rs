//! The Node bindings of @delurio/cli (napi-rs): what the package's JavaScript modules (js/*.js) call. Each module of
//! the package has its file here, named as the TypeScript module it stands for; js/internal.js holds how values,
//! callbacks and errors cross (conv.rs is this side of it). The JavaScript side keeps the classes (GraphError,
//! ModelError, KitError, Model) and the shapes the TypeScript modules gave (Sets, Maps, contexts of values).

// an error that keeps a graph from loading is rare and carries its place: it is returned as it is, not boxed
#![allow(clippy::result_large_err)]

mod conv;
mod edges;
mod expr;
mod graph;
mod html;
mod kit;
mod model;
mod nav;
mod needs;
mod spine;
mod story;
mod wireframe;
mod yaml;

use std::io::Write;

use napi_derive::napi;

/// Rust's allocations, on musl, go to mimalloc. musl's own malloc kept the check of a large project from its end: in
/// Alpine, on 8 threads, delurio's own 45 graphs were not checked in 600 s; glibc's malloc took 419 s, and mimalloc
/// takes 369 s, with the same SARIF.
#[cfg(target_env = "musl")]
#[global_allocator]
static ALLOCATOR: mimalloc_safe::MiMalloc = mimalloc_safe::MiMalloc;

/// As the addon is loaded: mimalloc commits an arena's address space as it uses it, and not a whole arena (1 GiB) as it
/// reserves it, which it does by default where the OS overcommits, as Linux does. A process held to its data size
/// (RLIMIT_DATA, as delurio's panel holds a check) is then not charged for arenas it has only reserved: delurio's own
/// graphs took 13.1 GB of that size so (2 GB of it the stacks of the 8 threads; 6.4 GB resident), and more than 16 GB
/// with every arena committed.
#[cfg(target_env = "musl")]
#[napi_derive::module_init]
fn allocator_options() {
    // mimalloc.h's mi_option_arena_eager_commit, the fifth of mi_option_e (libmimalloc-sys2 names no constant for it)
    const ARENA_EAGER_COMMIT: libmimalloc_sys2::mi_option_t = 4;
    // SAFETY: mi_option_set only stores the value; it runs as the library loads, before any thread of the addon's
    unsafe { libmimalloc_sys2::mi_option_set(ARENA_EAGER_COMMIT, 0) };
}

/// the version of the checker the addon was built from
#[napi]
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// `delurio <args>`, the whole command line, in this process: its exit code. What it writes goes to the process's
/// own stdout and stderr, flushed before it returns (nothing of Rust's runs after, to flush them at exit).
#[napi]
pub fn run_cli(args: Vec<String>) -> i32 {
    #[cfg(unix)]
    signals_as_a_program_has_them();
    let code = delurio::run(&args);
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    code
}

/// SIGINT and SIGTERM do what they do in a program of its own, and not what Node set for them. Node's handler restores
/// the terminal and raises the signal again, counting on the kernel to have taken the handler away by then
/// (SA_RESETHAND). tokio's handler, which `delurio replay` sets, calls the one it found: the signal raised came back to
/// it, and to Node's again, without end. The command never ended, and the app it had started stayed up.
#[cfg(unix)]
fn signals_as_a_program_has_them() {
    for signal in [libc::SIGINT, libc::SIGTERM] {
        // SAFETY: SIG_DFL is a valid disposition of both signals, and no code of ours runs in it
        unsafe { libc::signal(signal, libc::SIG_DFL) };
    }
}
