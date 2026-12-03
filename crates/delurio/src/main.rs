//! `delurio`: the command line (SPEC.md §10).

/// Rust's allocations, on musl (the static binary, and so the container image), go to mimalloc, as the addon's do on
/// musl: in the image, on 8 threads, `check --strict` of delurio's own 45 graphs peaked at 10.0 GiB resident with
/// musl's own malloc, and peaks at 6.7 GiB with mimalloc, in the same time (about 500 s) and with the same SARIF.
#[cfg(target_env = "musl")]
#[global_allocator]
static ALLOCATOR: mimalloc_safe::MiMalloc = mimalloc_safe::MiMalloc;

fn main() {
    #[cfg(target_env = "musl")]
    allocator_options();
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(delurio::run(&args));
}

/// Before the first allocation: mimalloc commits an arena's address space as it uses it, and not a whole arena (1 GiB)
/// as it reserves it, as the addon has it, so a process held to its data size (RLIMIT_DATA) is not charged for arenas
/// it has only reserved.
#[cfg(target_env = "musl")]
fn allocator_options() {
    // mimalloc.h's mi_option_arena_eager_commit, the fifth of mi_option_e (libmimalloc-sys2 names no constant for it)
    const ARENA_EAGER_COMMIT: libmimalloc_sys2::mi_option_t = 4;
    // SAFETY: mi_option_set only stores the value; it runs before the binary's first allocation and before any thread
    unsafe { libmimalloc_sys2::mi_option_set(ARENA_EAGER_COMMIT, 0) };
}
