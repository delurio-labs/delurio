//! The project's file, `delurio.yaml` (SPEC.md §14), held against this crate's binary: the release it pins runs the
//! command, from the cache or a mirror that is a folder (DELURIO_RELEASES), checked against SHA256SUMS and, after
//! 0.29.0, its attestation; one that cannot be had runs nothing; --no-switch runs this one, and says so; an older
//! release is given the settings as flags; `init` writes the file, the schemas and the editor's settings; `check` reads
//! the settings and holds the file to its schema.
//! The pinned releases are shell scripts that print what they were given, so these run on Unix.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use delurio_core::check::{VERSION, sha256_hex};
use delurio_core::release::PLATFORM;

const BIN: &str = env!("CARGO_BIN_EXE_delurio");

/// a folder of its own for a test: a repository (`.git`), with the files given
fn repo(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("project-file").join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("repo/.git")).unwrap();
    for (file, text) in files {
        let path = dir.join("repo").join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

/// a release in a mirror that is a folder: `v<version>/delurio-v<version>-<platform>`, a script that prints its
/// arguments and the pinned run's mark, and exits 7; and SHA256SUMS, with `sums` in place of its checksum where given
fn release(mirror: &Path, version: &str, sums: Option<&str>) -> String {
    let platform = PLATFORM.expect("a platform the releases are built for");
    let asset = format!("delurio-v{version}-{platform}");
    let script =
        format!("#!/bin/sh\necho \"pinned {version}: $*\"\necho \"pinned run: $DELURIO_PINNED_RUN\" >&2\nexit 7\n");
    let dir = mirror.join(format!("v{version}"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(&asset), &script).unwrap();
    let sum = sums.map(str::to_string).unwrap_or_else(|| sha256_hex(script.as_bytes()));
    std::fs::write(dir.join("SHA256SUMS"), format!("{sum}  {asset}\n")).unwrap();
    asset
}

fn delurio(dir: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(dir.join("repo"))
        .env("DELURIO_RELEASES", dir.join("mirror"))
        .env("DELURIO_CACHE", dir.join("cache"))
        .env_remove("DELURIO_PINNED_RUN")
        .output()
        .unwrap()
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

#[test]
fn help_prints_the_command_s_usage_and_runs_nothing() {
    // a pin that cannot be had: a command that got as far as the project's file would exit with its refusal
    let dir = repo("help", &[("delurio.yaml", "delurio: 0.28.9\n"), ("graphs/x/flow.yaml", "")]);
    let commands = [
        "check", "diff", "affected", "claims", "coverage", "openapi", "extract", "page", "init", "replay", "cite",
        "act", "acts", "lsp", "login", "whoami", "logout",
    ];
    for command in commands {
        for args in [vec![command, "--help"], vec![command, "-h"], vec![command, "graphs", "--help"]] {
            let out = delurio(&dir, &args);
            let err = text(&out.stderr);
            assert_eq!(out.status.code(), Some(0), "{args:?}: {err}");
            assert!(err.starts_with("usage:\n  delurio "), "{args:?}: {err}");
            assert!(err.contains(command), "{args:?}: {err}");
            assert!(!err.contains("0.28.9"), "{args:?}: {err}");
            assert_eq!(text(&out.stdout), "", "{args:?}");
        }
    }
    assert!(!dir.join("cache").exists() && !dir.join("repo/.delurio").exists());
    for flag in ["--help", "-h"] {
        let out = delurio(&dir, &[flag]);
        assert_eq!(out.status.code(), Some(0));
        assert!(text(&out.stderr).starts_with("usage:\n"));
    }
}

#[test]
fn the_pinned_release_runs_the_command_and_is_kept() {
    let dir =
        repo("pinned", &[("delurio.yaml", "delurio: 0.28.9\ncheck: { strict: true }\n"), ("graphs/x/flow.yaml", "")]);
    release(&dir.join("mirror"), "0.28.9", None);
    let out = delurio(&dir, &["check", "graphs", "--format", "sarif"]);
    // the same arguments, the release's exit code; a release that reads the file is given no flags of it
    assert_eq!(out.status.code(), Some(7), "{}", text(&out.stderr));
    assert_eq!(text(&out.stdout), "pinned 0.28.9: check graphs --format sarif\n");
    let err = text(&out.stderr);
    assert!(err.contains("delurio: fetching delurio 0.28.9 from "), "{err}");
    assert!(err.contains("pinned run: 0.28.9"), "{err}");
    let kept = dir.join("cache/cli/0.28.9/delurio");
    assert!(kept.is_file());
    // kept: the mirror is not read again
    std::fs::remove_dir_all(dir.join("mirror")).unwrap();
    let again = delurio(&dir, &["check", "graphs"]);
    assert_eq!(again.status.code(), Some(7));
    assert!(!text(&again.stderr).contains("fetching"), "{}", text(&again.stderr));
}

#[test]
fn a_release_that_cannot_be_had_runs_nothing() {
    // a checksum that does not match: nothing kept, nothing run
    let dir = repo("checksum", &[("delurio.yaml", "# pinned\ndelurio: 0.28.8\n")]);
    let asset = release(&dir.join("mirror"), "0.28.8", Some(&"0".repeat(64)));
    let out = delurio(&dir, &["check", "graphs"]);
    assert_eq!(out.status.code(), Some(1));
    let err = text(&out.stderr);
    assert!(
        err.contains(&format!("delurio.yaml:2 pins delurio 0.28.8, which cannot be had: {asset} has the checksum ")),
        "{err}"
    );
    assert!(err.contains("Nothing runs in its place"), "{err}");
    assert!(!err.contains("pinned 0.28.8"), "{err}");
    assert!(!dir.join("cache/cli/0.28.8/delurio").exists());
    // no such release
    let none = repo("none", &[("delurio.yaml", "delurio: 0.28.7\n")]);
    let out = delurio(&none, &["page", "graphs"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("delurio.yaml:1 pins delurio 0.28.7, which cannot be had: "),
        "{}",
        text(&out.stderr)
    );
}

/// The checksum comes from where the binary does: after 0.29.0 it is not enough.
#[test]
fn a_later_release_is_kept_only_with_its_attestation() {
    // attested for the 0.29.0 image, by delurio's own workflow: right, but not of this binary
    let another = include_str!("../../delurio-attest/tests/attested/v0.29.0-image.sigstore.json");
    for (name, attestation, why) in [
        ("none", None, "its attestation.sigstore.json, which every release after 0.29.0 has, cannot be fetched"),
        ("unreadable", Some("{}"), "is not attested as delurio's own release (its attestation cannot be read"),
        ("another", Some(another), "is not attested as delurio's own release ("),
    ] {
        let dir = repo(&format!("attestation-{name}"), &[("delurio.yaml", "delurio: 9.9.9\n")]);
        release(&dir.join("mirror"), "9.9.9", None);
        if let Some(attestation) = attestation {
            std::fs::write(dir.join("mirror/v9.9.9/attestation.sigstore.json"), attestation).unwrap();
        }
        let out = delurio(&dir, &["check", "graphs"]);
        let err = text(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{name}: {err}");
        assert!(err.contains(why) && err.contains("Nothing runs in its place"), "{name}: {err}");
        assert_eq!(text(&out.stdout), "", "{name}");
        assert!(!dir.join("cache/cli").exists(), "{name}");
    }
}

#[test]
fn no_switch_runs_this_release_and_says_so() {
    let dir = repo("no-switch", &[("delurio.yaml", "delurio: 0.28.9\n")]);
    std::fs::create_dir_all(dir.join("repo/graphs")).unwrap();
    let out = delurio(&dir, &["check", "--no-switch", "graphs", "--no-app"]);
    let err = text(&out.stderr);
    assert!(
        err.contains(&format!(
            "delurio {VERSION} runs here (--no-switch), but delurio.yaml:1 pins 0.28.9: its graphs are held to 0.28.9's rules"
        )),
        "{err}"
    );
    assert!(err.contains("delurio check: 0 graphs, 0 errors"), "{err}");
    assert_eq!(out.status.code(), Some(0), "{err}");
}

#[test]
fn an_older_release_is_given_the_settings_as_flags() {
    let dir = repo(
        "older",
        &[(
            "delurio.yaml",
            "delurio: 0.25.0\ngraphs: [specs]\ncheck: { strict: true, app: false }\npage: { locale: tr }\n",
        )],
    );
    release(&dir.join("mirror"), "0.25.0", None);
    let out = delurio(&dir, &["check"]);
    assert_eq!(text(&out.stdout), "pinned 0.25.0: check specs --strict --no-app\n", "{}", text(&out.stderr));
    let out = delurio(&dir, &["page", "--out", "viz"]);
    assert_eq!(text(&out.stdout), "pinned 0.25.0: page specs --out viz --locale tr\n");
    // a flag given wins
    let out = delurio(&dir, &["check", "graphs", "--app", "."]);
    assert_eq!(text(&out.stdout), "pinned 0.25.0: check graphs --app . --strict\n");
    // it has no init
    let out = delurio(&dir, &["init"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(text(&out.stderr).contains("delurio.yaml:1 pins delurio 0.25.0, which has no init (0.27.0 and later)"));
}

#[test]
fn a_file_that_cannot_be_read_stops_every_command() {
    let dir = repo("broken", &[("delurio.yaml", "check:\n  strict: true\ndelurio: ^0.27.0\n")]);
    for command in ["check", "page", "init"] {
        let out = delurio(&dir, &[command, "graphs"]);
        assert_eq!(out.status.code(), Some(1), "{command}");
        assert!(
            text(&out.stderr).starts_with("delurio.yaml:3:1: error: delurio: ^0.27.0 is not one release"),
            "{command}: {}",
            text(&out.stderr)
        );
        assert!(text(&out.stderr).trim_end().ends_with("[load]"));
    }
}

#[test]
fn init_writes_the_file_the_schemas_and_the_editor_s_settings() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/sign-out");
    let dir = repo("init", &[(".gitignore", "node_modules/\n"), ("graphs/delurio-baseline.sarif", "{}")]);
    let graph = dir.join("repo/graphs/sign-out");
    std::fs::create_dir_all(&graph).unwrap();
    for entry in std::fs::read_dir(&root).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file() {
            std::fs::copy(entry.path(), graph.join(entry.file_name())).unwrap();
        }
    }
    let out = delurio(&dir, &["init"]);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let file = std::fs::read_to_string(dir.join("repo/delurio.yaml")).unwrap();
    assert!(file.contains(&format!("\ndelurio: {VERSION}\ngraphs: [graphs]\ncheck:\n  strict: true\n  baseline: graphs/delurio-baseline.sarif\n")), "{file}");
    for schema in ["graph", "flow", "catalog", "config"] {
        assert!(dir.join(format!("repo/.delurio/schemas/{schema}.schema.json")).is_file(), "{schema}");
    }
    assert_eq!(
        std::fs::read_to_string(dir.join("repo/.gitignore")).unwrap(),
        "node_modules/\n# delurio: the pinned release's schemas, for the editor (delurio init)\n.delurio/\n"
    );
    let settings = std::fs::read_to_string(dir.join("repo/.vscode/settings.json")).unwrap();
    assert!(settings.contains("\"./.delurio/schemas/graph.schema.json\": [\n      \"graphs/**/*.yaml\""), "{settings}");
    assert!(settings.contains("\"./.delurio/schemas/config.schema.json\": [\n      \"**/delurio.yaml\""), "{settings}");
    assert!(!settings.contains(VERSION), "the settings name no version: {settings}");

    // again: the pin is kept, nothing else changes
    let again = delurio(&dir, &["init"]);
    assert_eq!(again.status.code(), Some(0));
    assert!(
        text(&again.stdout).contains(&format!("delurio.yaml:3 pins delurio {VERSION}; it is kept as it is")),
        "{}",
        text(&again.stdout)
    );
    assert!(text(&again.stdout).contains(".vscode/settings.json already points the editor at them"));
    assert_eq!(std::fs::read_to_string(dir.join("repo/delurio.yaml")).unwrap(), file);

    // a command keeps the schemas the pinned release's
    std::fs::write(dir.join("repo/.delurio/schemas/.release"), "0.1.0\n").unwrap();
    std::fs::remove_file(dir.join("repo/.delurio/schemas/flow.schema.json")).unwrap();
    // check reads the settings: the graphs folder, --strict, the baseline, the code here
    let out = delurio(&dir, &["check", "--format", "sarif"]);
    let sarif = text(&out.stdout);
    assert!(sarif.contains("\"commandLine\"") || sarif.contains("\"results\""), "{sarif}");
    assert!(dir.join("repo/.delurio/schemas/flow.schema.json").is_file());
    assert_eq!(std::fs::read_to_string(dir.join("repo/.delurio/schemas/.release")).unwrap().trim(), VERSION);
}

#[test]
fn check_holds_the_file_to_its_schema() {
    let dir = repo(
        "config-rule",
        &[("delurio.yaml", &format!("delurio: {VERSION}\ncheck:\n  stirct: true\n  app: false\n"))],
    );
    std::fs::create_dir_all(dir.join("repo/graphs")).unwrap();
    let out = delurio(&dir, &["check"]);
    let said = text(&out.stdout);
    assert!(
        said.contains(
            "delurio.yaml:3:3: error: check: \"stirct\" is not a key here; did you mean \"strict\"? [config]"
        ),
        "{said}{}",
        text(&out.stderr)
    );
    // not strict (the key is not read), so the run passes; under --strict it fails
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    assert_eq!(delurio(&dir, &["check", "--strict"]).status.code(), Some(2));
    // the other commands say it on stderr, and run
    let page = delurio(&dir, &["page", "graphs", "--out", "viz"]);
    assert!(
        text(&page.stderr).contains("delurio.yaml:3:3: error: check: \"stirct\" is not a key here"),
        "{}",
        text(&page.stderr)
    );
}

#[test]
fn a_package_json_that_names_another_release_is_noted_by_check() {
    let dir = repo(
        "package-note",
        &[
            ("delurio.yaml", &format!("delurio: {VERSION}\ncheck: {{ app: false }}\n")),
            ("package.json", r#"{ "dependencies": { "@delurio/cli": "0.20.0" } }"#),
        ],
    );
    std::fs::create_dir_all(dir.join("repo/graphs")).unwrap();
    let out = delurio(&dir, &["check"]);
    assert!(
        text(&out.stderr).contains(&format!(
            "delurio check: note: package.json names @delurio/cli 0.20.0, and delurio.yaml:1 pins {VERSION}: this product's JavaScript API and its graphs' checker are two releases"
        )),
        "{}",
        text(&out.stderr)
    );
}
