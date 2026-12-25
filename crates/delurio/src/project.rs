//! What a command takes from the project's file, `delurio.yaml` (SPEC.md §14), before it runs: the release to run, and
//! the settings it gives `check` and `page` where no flag says otherwise. Every release from 0.27.0 on reads the file
//! first. Where it pins another release, the command runs that release, with the same arguments, from the user's cache
//! or else from the GitHub release, its binary checked against the release's SHA256SUMS; a release that cannot be had
//! runs nothing, never another. Nothing of the repository runs: only a release's own binary.

use std::path::Path;
use std::process::Command;

use delurio_core::check::{VERSION, sha256_hex};
use delurio_core::config::{self, App, Config, DEFAULT_BASELINE, numbers};
use delurio_core::nodepath::{cwd, join2, relative};
use delurio_core::release::{EXE, READS_FILE_SINCE, binary_in, cache_root, release_dir};

/// the first release that gives a graph's clauses
pub const CITES_SINCE: (u64, u64, u64) = (0, 30, 0);

/// the first release that replays from the command line
pub const REPLAYS_SINCE: (u64, u64, u64) = (0, 29, 0);

/// where the releases are: each release's assets under `v<version>/`. `DELURIO_RELEASES` names a mirror with the same
/// layout, an HTTPS address or a folder: a mirror belongs to a machine or an organisation, not to a project.
pub const RELEASES: &str = "https://github.com/delurio-labs/delurio/releases/download";

/// set for the release a switch runs, so it runs the command rather than switching again
const PINNED_RUN: &str = "DELURIO_PINNED_RUN";

/// the flag that runs the delurio at hand, not the pinned one
pub const NO_SWITCH: &str = "--no-switch";

/// the flags of every command that take a value: a word after one is its value, not a folder
const WITH_VALUE: [&str; 15] = [
    "--baseline",
    "--format",
    "--output",
    "--app",
    "--out",
    "--kit",
    "--locale",
    "--port",
    "--base",
    "--head",
    "--graphs",
    "--repo",
    "--report",
    "--description",
    "--session",
];

/// the words of `args` that are not flags or a flag's value: the folders a command is given
fn positionals(args: &[String]) -> Vec<&String> {
    args.iter()
        .enumerate()
        .filter(|(i, a)| !a.starts_with("--") && !(*i > 0 && WITH_VALUE.contains(&args[i - 1].as_str())))
        .map(|(_, a)| a)
        .collect()
}

fn has(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

fn value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    let i = args.iter().position(|a| a == flag)?;
    args.get(i + 1).map(String::as_str)
}

/// The folder a command's project's file is looked for from: the first folder it is given (`affected`: its --graphs,
/// else its --repo), or else the working directory.
pub fn start_folder(command: &str, args: &[String]) -> String {
    let given = if command == "affected" {
        value(args, "--graphs").or_else(|| value(args, "--repo")).map(str::to_string)
    } else if command == "cite" {
        // its words are citations
        value(args, "--graphs").map(str::to_string)
    } else if command == "replay" {
        // its words are flows, not folders
        None
    } else {
        positionals(args).first().map(|s| s.to_string())
    };
    given.unwrap_or_else(|| ".".to_string())
}

/// a path, absolute, as a flag gives it from the working directory
fn from_here(abs: &str) -> String {
    let rel = relative(&cwd(), abs);
    if rel.is_empty() { ".".to_string() } else { rel }
}

/// The arguments of `command` (without it) with the file's settings, where the arguments say nothing of them: the
/// graphs folders, `check.strict`, `check.baseline` (or delurio.baseline.sarif beside the file, where it exists) and
/// `check.app` for `check`; the first graphs folder, `page.kit` and `page.locale` for `page`; the graphs folders and
/// `check.app` for `extract` and `claims`; the graphs folders for `cite`. A flag given wins, and so do folders given.
/// Other commands are given nothing.
pub fn with_settings(command: &str, args: &[String], config: &Config) -> Vec<String> {
    let mut out: Vec<String> = args.to_vec();
    match command {
        "check" => {
            if positionals(args).is_empty() {
                out.extend(config.graph_folders().iter().map(|g| from_here(g)));
            }
            if config.strict == Some(true) && !has(args, "--strict") {
                out.push("--strict".into());
            }
            if !has(args, "--baseline") {
                let beside = join2(&config.dir, DEFAULT_BASELINE);
                let baseline = match &config.baseline {
                    Some(b) => Some(config.path(b)),
                    None => Path::new(&beside).is_file().then_some(beside),
                };
                if let Some(b) = baseline {
                    out.extend(["--baseline".to_string(), from_here(&b)]);
                }
            }
            if !has(args, "--app") && !has(args, "--no-app") {
                match &config.app {
                    Some(App::None) => out.push("--no-app".into()),
                    Some(App::Folder(f)) => out.extend(["--app".to_string(), from_here(&config.path(f))]),
                    None => out.extend(["--app".to_string(), from_here(&config.dir)]),
                }
            }
        }
        "cite" => {
            if !has(args, "--graphs") {
                out.extend(config.graph_folders().iter().flat_map(|g| ["--graphs".to_string(), from_here(g)]));
            }
        }
        "extract" | "claims" => {
            if positionals(args).is_empty() {
                out.extend(config.graph_folders().iter().map(|g| from_here(g)));
            }
            if !has(args, "--app") {
                // `check.app: false` looks for no code, and these two read nothing else: the file's folder
                let app = match &config.app {
                    Some(App::Folder(f)) => config.path(f),
                    _ => config.dir.clone(),
                };
                out.extend(["--app".to_string(), from_here(&app)]);
            }
        }
        "page" => {
            if positionals(args).is_empty()
                && let Some(first) = config.graph_folders().first()
            {
                out.insert(0, from_here(first));
            }
            if !has(args, "--kit")
                && let Some(kit) = &config.kit
            {
                let kit = if kit == "none" { kit.clone() } else { from_here(&config.path(kit)) };
                out.extend(["--kit".to_string(), kit]);
            }
            if !has(args, "--locale")
                && let Some(locale) = &config.locale
            {
                out.extend(["--locale".to_string(), locale.clone()]);
            }
        }
        _ => {}
    }
    out
}

/// the platform of this build, as the release names its binary (`delurio-v<version>-<platform>`), the npm package's
/// platform packages alike; None where no release carries one
pub const PLATFORM: Option<&str> = if cfg!(all(target_os = "linux", target_arch = "x86_64", target_env = "musl")) {
    Some("linux-x64-musl")
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    Some("linux-x64-gnu")
} else if cfg!(all(target_os = "linux", target_arch = "aarch64", target_env = "musl")) {
    Some("linux-arm64-musl")
} else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
    Some("linux-arm64-gnu")
} else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
    Some("darwin-arm64")
} else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
    Some("win32-x64-msvc")
} else {
    None
};

/// where a release's asset is: an HTTPS address, or a file of a mirror that is a folder
fn asset_at(base: &str, version: &str, asset: &str) -> String {
    format!("{}/v{version}/{asset}", base.trim_end_matches('/'))
}

/// An asset of a release, its bytes: copied from a mirror that is a folder, or fetched over HTTPS with curl (on
/// macOS, Windows and nearly every Linux, and every CI runner); nothing is fetched over plain HTTP.
fn fetch(at: &str) -> Result<Vec<u8>, String> {
    let local =
        at.strip_prefix("file://").map(str::to_string).or_else(|| (!at.contains("://")).then(|| at.to_string()));
    if let Some(path) = local {
        return std::fs::read(&path).map_err(|e| format!("{path}: {e}"));
    }
    if !at.starts_with("https://") {
        return Err(format!("{at} is not an HTTPS address: a release is fetched over HTTPS only"));
    }
    let out = Command::new("curl")
        .args([
            "--proto",
            "=https",
            "--tlsv1.2",
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--retry",
            "2",
            at,
        ])
        .output()
        .map_err(|e| format!("curl, which fetches it, cannot be run ({e})"))?;
    if !out.status.success() {
        let said = String::from_utf8_lossy(&out.stderr);
        return Err(format!("{at}: {}", said.trim().trim_start_matches("curl: ")));
    }
    Ok(out.stdout)
}

/// the checksum SHA256SUMS gives the asset (`<hex>  <name>`, or `<hex> *<name>`)
fn checksum_in(sums: &str, asset: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let (hex, name) = l.trim_end().split_once(' ')?;
        (name.trim_start().trim_start_matches('*') == asset).then(|| hex.to_ascii_lowercase())
    })
}

/// The pinned release's binary in the user's cache, fetched into it once where it is not there: the binary of this
/// platform, checked against the release's SHA256SUMS before it is kept. The reason where it cannot be had.
pub fn pinned_binary(version: &str) -> Result<String, String> {
    let cache = cache_root().ok_or("there is no cache folder for it (set DELURIO_CACHE)")?;
    let dir = release_dir(&cache, version);
    let binary = binary_in(&dir);
    if Path::new(&binary).is_file() {
        return Ok(binary);
    }
    let platform = PLATFORM.ok_or("no release is built for this platform")?;
    let base = std::env::var("DELURIO_RELEASES").ok().filter(|b| !b.is_empty()).unwrap_or(RELEASES.to_string());
    let asset = format!("delurio-v{version}-{platform}{EXE}");
    let at = asset_at(&base, version, &asset);
    eprintln!("delurio: fetching delurio {version} from {at}, once: it is kept in {dir}");
    let sums = fetch(&asset_at(&base, version, "SHA256SUMS"))?;
    let want = checksum_in(&String::from_utf8_lossy(&sums), &asset)
        .ok_or_else(|| format!("its SHA256SUMS names no {asset}: the release has no binary for this platform"))?;
    let bytes = fetch(&at)?;
    let got = sha256_hex(&bytes);
    if got != want {
        return Err(format!("{asset} has the checksum {got}, and its SHA256SUMS says {want}: it is not kept"));
    }
    std::fs::create_dir_all(&dir).map_err(|e| format!("{dir}: {e}"))?;
    // written beside, then renamed: a run at the same time sees the whole binary or none
    let part = join2(&dir, &format!(".delurio-{}{EXE}", std::process::id()));
    std::fs::write(&part, &bytes).map_err(|e| format!("{part}: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&part, std::fs::Permissions::from_mode(0o755)).map_err(|e| format!("{part}: {e}"))?;
    }
    std::fs::rename(&part, &binary).map_err(|e| format!("{binary}: {e}"))?;
    Ok(binary)
}

/// What runs a command in a repository whose file pins `config.version`, where this release is not it: that release,
/// with the arguments (`command` first), and its exit code; an older release than 0.27.0 is given the file's settings
/// as flags. A release that cannot be had runs nothing: exit 1 (`replay`, whose 1 is a step that does not match: 2), and
/// why.
pub fn run_pinned(config: &Config, command: &str, rest: &[String]) -> i32 {
    let version = &config.version;
    let place = config.pin_place(".");
    let binary = match pinned_binary(version) {
        Ok(b) => b,
        Err(why) => {
            eprintln!(
                "{place} pins delurio {version}, which cannot be had: {why}. Nothing runs in its place: fetch it where it can be (it is then kept in the user's cache), or move the pin ({VERSION} runs here; {NO_SWITCH} runs it, not held to the pin)."
            );
            return not_run(command);
        }
    };
    let reads_file = numbers(version).is_some_and(|n| n >= READS_FILE_SINCE);
    let mut args: Vec<String> = vec![command.to_string()];
    args.extend(if reads_file { rest.to_vec() } else { with_settings(command, rest, config) });
    let mut run = Command::new(&binary);
    run.args(&args)
        .env(PINNED_RUN, version)
        .stdin(this_process(std::io::stdin()))
        .stdout(this_process(std::io::stdout()))
        .stderr(this_process(std::io::stderr()));
    // a replay is interrupted, or cancelled by its CI, by a signal to this process: the release takes its place, so that
    // the signal reaches the one that takes down what it started
    #[cfg(unix)]
    if command == "replay" {
        use std::os::unix::process::CommandExt;
        let e = run.exec();
        eprintln!("{place} pins delurio {version}, and {binary} cannot be run: {e}");
        return not_run(command);
    }
    match run.status() {
        Ok(status) => exit_code(status),
        Err(e) => {
            eprintln!("{place} pins delurio {version}, and {binary} cannot be run: {e}");
            not_run(command)
        }
    }
}

/// One of this process's standard streams, for the pinned release: a copy of it, which the child is given as its own
/// fd 0, 1 or 2. Inherited as they are, they would be closed in the child where they are close-on-exec, as Node leaves
/// them for the npm package's addon: the release would run with no stdin, stdout or stderr.
#[cfg(unix)]
fn this_process(stream: impl std::os::fd::AsFd) -> std::process::Stdio {
    stream.as_fd().try_clone_to_owned().map_or_else(|_| std::process::Stdio::inherit(), std::process::Stdio::from)
}

#[cfg(windows)]
fn this_process(stream: impl std::os::windows::io::AsHandle) -> std::process::Stdio {
    stream.as_handle().try_clone_to_owned().map_or_else(|_| std::process::Stdio::inherit(), std::process::Stdio::from)
}

/// the exit code of a command that did not run at all
pub fn not_run(command: &str) -> i32 {
    if command == "replay" { 2 } else { 1 }
}

fn exit_code(status: std::process::ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return 128 + signal;
        }
    }
    status.code().unwrap_or(1)
}

/// What the project's file says to do before a command runs here.
pub enum Before {
    /// no file: the command runs with its flags and its defaults
    NoFile,
    /// the file cannot be read: exit 1, said on stderr
    Broken,
    /// it pins another release, which ran: its exit code
    Ran(i32),
    /// it pins this release, or `--no-switch` keeps this one: the command runs here with the file's settings
    Here(Box<Config>),
}

/// Reads the project's file for a command, and runs the pinned release where it is not this one.
pub fn before(command: &str, rest: &[String], no_switch: bool) -> Before {
    let Some(file) = config::find(&start_folder(command, rest)) else { return Before::NoFile };
    let config = match config::read(&file) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{}", e.line("."));
            return Before::Broken;
        }
    };
    if config.version == VERSION {
        return Before::Here(Box::new(config));
    }
    let version = &config.version;
    if no_switch {
        eprintln!(
            "delurio {VERSION} runs here ({NO_SWITCH}), but {} pins {version}: its graphs are held to {version}'s rules",
            config.pin_place(".")
        );
        return Before::Here(Box::new(config));
    }
    if std::env::var_os(PINNED_RUN).is_some() {
        // a switch ran this release for that pin, and it is not the pinned one: its cache holds another binary
        eprintln!(
            "delurio {VERSION} was run for {}, which pins {version}: the binary kept for {version} is not it. Remove it from the cache, and run again.",
            config.pin_place(".")
        );
        return Before::Ran(not_run(command));
    }
    if command == "replay" && numbers(version).is_some_and(|n| n < REPLAYS_SINCE) {
        eprintln!(
            "{} pins delurio {version}, which has no replay (0.29.0 and later): move the pin to {VERSION} or later, then run delurio replay again.",
            config.pin_place(".")
        );
        return Before::Ran(not_run(command));
    }
    if command == "cite" && numbers(version).is_some_and(|n| n < CITES_SINCE) {
        eprintln!(
            "{} pins delurio {version}, which has no cite (0.30.0 and later): move the pin to a release that has it, or read its graphs with this one, delurio {VERSION}, by {NO_SWITCH}.",
            config.pin_place(".")
        );
        return Before::Ran(1);
    }
    if command == "init" && numbers(version).is_some_and(|n| n < READS_FILE_SINCE) {
        eprintln!(
            "{} pins delurio {version}, which has no init (0.27.0 and later): move the pin to {VERSION} or later, then run delurio init again.",
            config.pin_place(".")
        );
        return Before::Ran(1);
    }
    Before::Ran(run_pinned(&config, command, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(xs: &[&str]) -> Vec<String> {
        xs.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn the_folder_a_command_is_given() {
        assert_eq!(start_folder("check", &strings(&["--baseline", "b.sarif", "specs", "graphs"])), "specs");
        assert_eq!(start_folder("check", &strings(&["--strict"])), ".");
        assert_eq!(start_folder("page", &strings(&["--kit", "k", "--out", "o", "graphs/shop"])), "graphs/shop");
        assert_eq!(start_folder("affected", &strings(&["--base", "main", "--graphs", "specs"])), "specs");
        assert_eq!(start_folder("affected", &strings(&["--base", "main"])), ".");
        assert_eq!(start_folder("cite", &strings(&["D:policies", "--session", "s"])), ".");
        assert_eq!(start_folder("cite", &strings(&["D:policies", "--graphs", "specs"])), "specs");
        assert_eq!(start_folder("replay", &strings(&["shop.pay", "--project", "p"])), ".");
    }

    fn config(dir: &str, text: &str) -> Config {
        std::fs::create_dir_all(dir).unwrap();
        let file = join2(dir, "delurio.yaml");
        std::fs::write(&file, text).unwrap();
        config::read(&file).unwrap()
    }

    fn temp(name: &str) -> String {
        let t = std::env::temp_dir().join(format!("delurio-project-{name}-{}", std::process::id()));
        t.to_string_lossy().into_owned()
    }

    #[test]
    fn the_file_s_settings_where_no_flag_gives_them() {
        let dir = temp("settings");
        let c = config(
            &dir,
            "delurio: 0.27.0\ngraphs: [specs, apps/web/test]\ncheck: { strict: true, baseline: specs/base.sarif, app: false }\npage: { kit: kits/acme, locale: tr }\n",
        );
        let here = |p: &str| from_here(&join2(&dir, p));
        let checked = with_settings("check", &[], &c);
        assert_eq!(
            checked,
            [
                here("specs"),
                here("apps/web/test"),
                "--strict".into(),
                "--baseline".into(),
                here("specs/base.sarif"),
                "--no-app".into()
            ]
        );
        // a flag given wins, and so do folders given
        let given = strings(&["graphs", "--baseline", "old.sarif", "--app", "src"]);
        assert_eq!(with_settings("check", &given, &c), [given.clone(), strings(&["--strict"])].concat());
        assert_eq!(
            with_settings("check", &strings(&["--no-app", "--strict"]), &c)[..2],
            strings(&["--no-app", "--strict"])
        );
        // page: the first folder, the kit from the file's folder, the locale
        assert_eq!(
            with_settings("page", &strings(&["--out", "viz"]), &c),
            [
                here("specs"),
                "--out".into(),
                "viz".into(),
                "--kit".into(),
                here("kits/acme"),
                "--locale".into(),
                "tr".into()
            ]
        );
        assert_eq!(
            with_settings("page", &strings(&["specs/shop", "--kit", "none"]), &c),
            strings(&["specs/shop", "--kit", "none", "--locale", "tr"])
        );
        // cite: the graphs folders, each by its flag, as its words are citations
        assert_eq!(
            with_settings("cite", &strings(&["D:policies"]), &c),
            ["D:policies".into(), "--graphs".into(), here("specs"), "--graphs".into(), here("apps/web/test")]
        );
        assert_eq!(
            with_settings("cite", &strings(&["D:policies", "--graphs", "g"]), &c),
            strings(&["D:policies", "--graphs", "g"])
        );
        // the other commands are given nothing
        assert_eq!(with_settings("diff", &strings(&["a", "b"]), &c), strings(&["a", "b"]));
    }

    #[test]
    fn without_the_keys_the_defaults() {
        let dir = temp("defaults");
        let c = config(&dir, "delurio: 0.27.0\n");
        let here = |p: &str| from_here(&join2(&dir, p));
        // graphs, no --strict, no baseline where there is none, the code in the file's folder
        assert_eq!(with_settings("check", &[], &c), [here("graphs"), "--app".into(), from_here(&dir)]);
        std::fs::write(join2(&dir, "delurio.baseline.sarif"), "{}").unwrap();
        assert_eq!(
            with_settings("check", &[], &c),
            [here("graphs"), "--baseline".into(), here("delurio.baseline.sarif"), "--app".into(), from_here(&dir)]
        );
    }

    #[test]
    fn checksums_as_sha256sum_writes_them() {
        let sums = "AB12  delurio-v0.27.0-linux-x64-gnu\ncd34 *delurio-v0.27.0-win32-x64-msvc.exe\n";
        assert_eq!(checksum_in(sums, "delurio-v0.27.0-linux-x64-gnu").as_deref(), Some("ab12"));
        assert_eq!(checksum_in(sums, "delurio-v0.27.0-win32-x64-msvc.exe").as_deref(), Some("cd34"));
        assert_eq!(checksum_in(sums, "delurio-v0.27.0-darwin-arm64"), None);
    }

    #[test]
    fn releases_are_fetched_over_https_only() {
        assert!(fetch("http://example.com/v0.27.0/SHA256SUMS").unwrap_err().contains("HTTPS only"));
        assert_eq!(
            asset_at("https://mirror.example/delurio/", "0.27.0", "SHA256SUMS"),
            "https://mirror.example/delurio/v0.27.0/SHA256SUMS"
        );
    }
}
