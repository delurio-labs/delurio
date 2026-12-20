//! K5's measure (the desktop editor's plan, §13): T0's time on each key, typed into a graph file as an editor sends
//! it (an LSP change, a snapshot, T0 on the file, and on a flow.yaml its folder's load), on three kinds of typing:
//!
//! - `top`: three comment lines typed at the file's start, a key at a time, each ended with Return: S0g's typing
//!   (S0G-D.md, `# Türkçe ğ ş ı İ çalışıyor, typing at a steady pace`);
//! - `value`: Turkish and Japanese words typed at the end of a `title:` in the middle of the file;
//! - `key`: a new key and its value typed on a new line there, `note: …`, which leaves the text no YAML until its
//!   colon is typed.
//!
//! Each key's time is what an editor waits for: T0's findings of the file, each placed on its range
//! (`T0::diagnostics`), on a flow.yaml its folder's load placed too, and the file's symbols given to the index
//! (`T0::symbols`, `Index::set`).
//!
//! cargo run --release -p delurio-lang --example k5 -- <file>... [--runs N] [--slow]
//!
//! With `--slow`, each key over 10 ms is named on stderr: its kind, its number, what was typed so far on the line, how
//! T0 read the file, and its wall and CPU times.
//!
//! It prints each kind's p50, p95 and largest time, how many keys took over 10 ms, how many keys T0 read in parts
//! and how many whole, and the first run's (the cold read of the file and its folder). Each time is the wall clock's
//! and, on Unix, the thread's own time on a CPU (`CLOCK_THREAD_CPUTIME_ID`): on a shared machine the first counts the
//! time the thread waited for a CPU, the second only T0's work.

use std::time::Instant;

use delurio_lang::diag::{Age, Tier};
use delurio_lang::index::Index;
use delurio_lang::pos::{Encoding, Position, Range};
use delurio_lang::t0::{Read, T0};
use delurio_lang::workspace::{Change, Workspace};

const TOP: &str = "# Türkçe ğ ş ı İ çalışıyor, typing at a steady pace\n";
const WORDS: &str = " Ağaç ğüşıİ 日本語 çalışıyor";

struct Times {
    micros: Vec<u128>,
    cpu: Vec<u128>,
    parts: usize,
    whole: usize,
}

impl Times {
    fn new() -> Times {
        Times { micros: Vec::new(), cpu: Vec::new(), parts: 0, whole: 0 }
    }
}

/// the q-quantile of the times, in ms
fn at(times: &[u128], q: f64) -> f64 {
    let mut v = times.to_vec();
    v.sort_unstable();
    v.get(((v.len() as f64 - 1.0) * q).round() as usize).map_or(f64::NAN, |&m| m as f64 / 1000.0)
}

/// the thread's time on a CPU so far, in µs; None off Unix
#[cfg(unix)]
fn cpu_now() -> Option<u128> {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: clock_gettime writes the one timespec it is given, which lives through the call
    let r = unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) };
    (r == 0).then(|| ts.tv_sec as u128 * 1_000_000 + ts.tv_nsec as u128 / 1000)
}

#[cfg(not(unix))]
fn cpu_now() -> Option<u128> {
    None
}

/// the keys of a text as an editor sends them: each one character inserted at the caret
fn keys(text: &str) -> Vec<String> {
    text.chars().map(String::from).collect()
}

/// one key typed at `at` (an LSP position), and T0 run on the file and, for a flow.yaml, its folder, its findings
/// placed on their ranges: the time T0 took
#[allow(clippy::too_many_arguments)]
fn key(
    ws: &mut Workspace,
    t0: &mut T0,
    index: &mut Index,
    path: &str,
    dir: &str,
    flow: bool,
    at: Position,
    typed: &str,
) -> (u128, Option<u128>, Read) {
    let change = Change { range: Some(Range::new(at, at)), text: typed.to_string() };
    ws.change(path, &[change], 0, Encoding::Utf16);
    let cpu = cpu_now();
    let started = Instant::now();
    let snap = ws.snapshot();
    let placed = t0.diagnostics(&snap, path);
    if flow && let Some(finding) = t0.load(&snap, dir).finding {
        t0.place(&snap, finding, Tier::T0, Age::of(&snap));
    }
    index.set(path, t0.symbols(&snap, path));
    let wall = started.elapsed().as_micros();
    std::hint::black_box(placed);
    // the file was read just now: asking again reads nothing, and says how it was read
    let read = t0.last_read(path).unwrap_or(Read::Unchanged);
    (wall, cpu.zip(cpu_now()).map(|(a, b)| b - a), read)
}

/// the caret after a key: on its line, or at the next line's start after a Return
fn after(at: Position, typed: &str) -> Position {
    if typed == "\n" {
        Position::new(at.line + 1, 0)
    } else {
        Position::new(at.line, at.character + typed.encode_utf16().count() as u32)
    }
}

fn run(path: &str, kind: &str, times: &mut Times, slow: bool) {
    let text = std::fs::read_to_string(path).expect("the file");
    let dir = std::path::Path::new(path).parent().expect("a folder").to_string_lossy().into_owned();
    let flow = path.ends_with("flow.yaml");
    let mut ws = Workspace::on_disk(&dir);
    ws.open(path, text.as_str(), 0);
    let mut t0 = T0::new();
    let mut index = Index::new();
    // the cold read, not counted with the keys
    let snap = ws.snapshot();
    let started = Instant::now();
    t0.file(&snap, path);
    if flow {
        t0.load(&snap, &dir);
    }
    index.set(path, t0.symbols(&snap, path));
    let cold = started.elapsed().as_micros();
    // the line of a title in the middle of the file
    let lines: Vec<&str> = text.split('\n').collect();
    let middle = (lines.len() / 2..lines.len())
        .chain(0..lines.len() / 2)
        .find(|&i| lines[i].trim_start().starts_with("title:"))
        .unwrap_or(lines.len() / 2);
    let end_of = |i: usize| Position::new(i as u32, lines[i].encode_utf16().count() as u32);
    let (mut at, typed): (Position, String) = match kind {
        "top" => (Position::new(0, 0), TOP.repeat(3)),
        "value" => (end_of(middle), WORDS.repeat(3)),
        _ => {
            let indent = lines[middle].len() - lines[middle].trim_start().len();
            (end_of(middle), format!("\n{}note: Türkçe ğ ş ı İ 日本語 çalışıyor", " ".repeat(indent)))
        }
    };
    let mut so_far = String::new();
    for (n, k) in keys(&typed).into_iter().enumerate() {
        let (micros, cpu, read) = key(&mut ws, &mut t0, &mut index, path, &dir, flow, at, &k);
        so_far.push_str(&k);
        if slow && micros > 10_000 {
            let line = so_far.rsplit('\n').next().unwrap_or("");
            let cpu = cpu.map_or(f64::NAN, |c| c as f64 / 1000.0);
            eprintln!(
                "    slow: {kind} key {n} {line:?} read {read:?}: wall {:.1} ms, CPU {cpu:.1} ms",
                micros as f64 / 1000.0
            );
        }
        times.micros.push(micros);
        times.cpu.extend(cpu);
        match read {
            Read::Parts { .. } | Read::Unchanged => times.parts += 1,
            _ => times.whole += 1,
        }
        at = after(at, &k);
    }
    eprintln!("    {kind}: cold {:.1} ms, line {} of {}", cold as f64 / 1000.0, middle + 1, lines.len());
}

fn main() {
    let (mut files, mut runs, mut slow) = (Vec::new(), 5, false);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--runs" {
            runs = args.next().and_then(|n| n.parse().ok()).unwrap_or(runs);
        } else if a == "--slow" {
            slow = true;
        } else {
            files.push(a);
        }
    }
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    println!("load average at the start: {}", load.split_whitespace().take(3).collect::<Vec<_>>().join(" "));
    for path in &files {
        let size = std::fs::metadata(path).map_or(0, |m| m.len());
        println!("{path} ({} KB)", size / 1024);
        for kind in ["top", "value", "key"] {
            let mut times = Times::new();
            for _ in 0..runs {
                run(path, kind, &mut times, slow);
            }
            let over = times.micros.iter().filter(|&&m| m > 10_000).count();
            println!(
                "  {kind:5}  {} keys: wall p50 {:.2} ms, p95 {:.2} ms, max {:.2} ms, {over} over 10 ms; CPU p50 {:.2} ms, p95 {:.2} ms, max {:.2} ms; read in parts {}, whole {}",
                times.micros.len(),
                at(&times.micros, 0.5),
                at(&times.micros, 0.95),
                at(&times.micros, 1.0),
                at(&times.cpu, 0.5),
                at(&times.cpu, 0.95),
                at(&times.cpu, 1.0),
                times.parts,
                times.whole
            );
        }
    }
    let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
    println!("load average at the end: {}", load.split_whitespace().take(3).collect::<Vec<_>>().join(" "));
}
