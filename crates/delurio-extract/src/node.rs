//! The child that runs the project's code: Node with the reader (`reader.mjs`) on its stdin.
//!
//! What it may do is Node's permission model with nothing allowed but reading the repository: no network, no other
//! program, no write, no native addon, no worker. It is given none of the caller's environment, so no secret of a shell
//! or a CI job is there to read. Node says itself that this holds code that does something unasked, not code that means
//! harm: the modules are the project's own, as trusted as the tests it runs.

use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use delurio_core::js::{Object, Value, json_parse, stringify};
use delurio_core::nodepath::join2;

use crate::config::{Config, modules};

const READER: &str = include_str!("reader.mjs");

/// the first Node whose permission model covers the network, as an Active LTS line
const NODE_SINCE: u32 = 26;

/// how long the modules may take to load and answer: they declare, so a minute is a module that waits for something
const DEADLINE: Duration = Duration::from_secs(120);

/// `node` on the PATH, by its whole path: the child is given no PATH to look on
fn node() -> Result<PathBuf, String> {
    let name = if cfg!(windows) { "node.exe" } else { "node" };
    std::env::var_os("PATH")
        .and_then(|path| std::env::split_paths(&path).map(|dir| dir.join(name)).find(|file| file.is_file()))
        .ok_or_else(|| {
            format!("no node on the PATH: the project's TypeScript is read by its own Node, {NODE_SINCE} or later")
        })
}

/// a command with none of the caller's environment but what Windows itself needs to start a program
fn bare(node: &PathBuf) -> Command {
    let mut command = Command::new(node);
    command.env_clear();
    if let Some(root) = std::env::var_os("SystemRoot").filter(|_| cfg!(windows)) {
        command.env("SystemRoot", root);
    }
    command
}

fn hold_version(node: &PathBuf) -> Result<(), String> {
    let out = bare(node).arg("--version").output().map_err(|e| format!("{} does not run: {e}", node.display()))?;
    let said = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let major = said.trim_start_matches('v').split('.').next().and_then(|n| n.parse::<u32>().ok());
    if major.is_some_and(|n| n >= NODE_SINCE) {
        return Ok(());
    }
    Err(format!(
        "{} is Node {said}, and extract needs {NODE_SINCE} or later: an older one cannot run the modules without the network",
        node.display()
    ))
}

fn object<const N: usize>(entries: [(&str, Value); N]) -> Value {
    let mut o = Object::new();
    for (k, v) in entries {
        o.insert(k, v);
    }
    Value::Object(o)
}

/// what the reader is asked: the root and each part's modules, as whole paths
fn request(config: &Config, root: &str) -> Result<Value, String> {
    let files = |given: &[String]| -> Result<Value, String> {
        let list = modules(root, given)?;
        Ok(Value::Array(list.iter().map(|file| Value::String(join2(root, file))).collect()))
    };
    let mut out = Object::new();
    out.insert("root", Value::String(root.to_string()));
    if let Some(d) = &config.drizzle {
        let casing = d.casing.clone().map_or(Value::Null, Value::String);
        out.insert("drizzle", object([("modules", files(&d.modules)?), ("casing", casing)]));
    }
    if let Some(z) = &config.zod {
        out.insert("zod", object([("modules", files(&z.modules)?)]));
    }
    Ok(Value::Object(out))
}

/// The tables and the schemas the project's modules declare, as the reader writes them.
pub fn declared(config: &Config, root: &str) -> Result<Value, String> {
    // Node allows a read by the path the file really has
    let real = std::fs::canonicalize(root).map_err(|e| format!("{root}: {e}"))?;
    let real = real.to_string_lossy();
    // Windows' own form of a whole path (\\?\C:\...) is none Node takes
    let root = real.strip_prefix(r"\\?\").unwrap_or(&real);
    let request = request(config, root)?;
    let node = node()?;
    hold_version(&node)?;
    let mut child = bare(&node)
        .args(["--no-warnings", "--permission"])
        .arg(format!("--allow-fs-read={root}"))
        .args(["--input-type=module", "-"])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        // carried over by hand: inside the npm package's Node this process's own is closed to its children
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("{} does not run: {e}", node.display()))?;
    let program = format!("const request = {};\n{READER}", stringify(&request));
    let answer = talk(&mut child, program)?;
    let answer = json_parse(&answer).map_err(|_| "Node ended before the modules were read".to_string())?;
    match answer.get_str("error") {
        Some(why) => Err(why.to_string()),
        None => Ok(answer),
    }
}

/// gives the child its program and reads its answer whole; a child past the deadline is ended
fn talk(child: &mut Child, program: String) -> Result<String, String> {
    let mut stdin = child.stdin.take().expect("the child's stdin is piped");
    let mut stdout = child.stdout.take().expect("the child's stdout is piped");
    // a child that ends before it has read its program closes the pipe: its answer, or that it has none, says so
    let give = std::thread::spawn(move || drop(stdin.write_all(program.as_bytes())));
    let take = std::thread::spawn(move || {
        let mut answer = String::new();
        stdout.read_to_string(&mut answer).map(|_| answer)
    });
    let mut said = child.stderr.take().expect("the child's stderr is piped");
    let tell = std::thread::spawn(move || drop(std::io::copy(&mut said, &mut std::io::stderr())));
    let started = Instant::now();
    while !take.is_finished() {
        if started.elapsed() > DEADLINE {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("the modules did not load within {} s", DEADLINE.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let _ = give.join();
    let _ = tell.join();
    let _ = child.wait();
    match take.join() {
        Ok(Ok(answer)) => Ok(answer),
        Ok(Err(e)) => Err(format!("Node's answer cannot be read: {e}")),
        Err(_) => Err("Node's answer cannot be read".to_string()),
    }
}
