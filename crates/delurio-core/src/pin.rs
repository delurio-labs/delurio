//! The version of @delurio/cli a repository pins: the one place it is written (README.md, Install), the
//! `@delurio/cli` of a package.json's dependencies, exact, or the entry of a pnpm catalog that package.json names with
//! `catalog:`. The graph files do not say it, and an editor's settings do not repeat it: `init` points the editor at
//! the schemas the pinned package installs, and every command says when the delurio that runs is not the pinned one.

use crate::js::Value;
use crate::nodepath::{dirname, join2, relative, resolve1};
use crate::yaml;

pub const CLI_PACKAGE: &str = "@delurio/cli";

/// Where a repository pins @delurio/cli, and to what.
#[derive(Debug, Clone, PartialEq)]
pub struct Pin {
    /// the folder of the package.json that names the package: its node_modules holds the pinned one
    pub package_dir: String,
    /// the file the version is read from: that package.json, or the pnpm-workspace.yaml of its catalog
    pub file: String,
    /// what package.json gives for it, as written: `0.26.1`, `catalog:`, `^0.26.0`
    pub spec: String,
    /// the exact version it pins, or None for a range, a catalog without the package, or anything else
    pub version: Option<String>,
}

/// `x.y.z`, with a pre-release or build after it: an exact version, as npm's `--save-exact` writes it
pub fn is_exact(v: &str) -> bool {
    let (core, rest) = match v.find(['-', '+']) {
        Some(i) => (&v[..i], &v[i + 1..]),
        None => (v, ""),
    };
    let rest_ok = (core.len() == v.len() || !rest.is_empty())
        && rest.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'));
    rest_ok && numbers(core).is_some()
}

/// the numbers of `x.y.z` (the rest left out), for comparing versions
pub fn numbers(v: &str) -> Option<(u64, u64, u64)> {
    let core = v.split(['-', '+']).next()?;
    let mut it = core.split('.').map(|p| p.parse::<u64>().ok());
    let n = (it.next()??, it.next()??, it.next()??);
    it.next().is_none().then_some(n)
}

fn read(path: &str) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn is_file(path: &str) -> bool {
    std::path::Path::new(path).is_file()
}

fn exists(path: &str) -> bool {
    std::path::Path::new(path).exists()
}

/// what a package.json gives for @delurio/cli, in its dependencies, devDependencies or optionalDependencies
fn spec_in(package_json: &str) -> Option<String> {
    let v = crate::js::json_parse(&read(package_json)?).ok()?;
    ["devDependencies", "dependencies", "optionalDependencies"]
        .iter()
        .find_map(|k| v.get_object(k)?.get(CLI_PACKAGE)?.as_str().map(str::to_string))
}

/// the nearest pnpm-workspace.yaml at or above `dir`
fn workspace_file(dir: &str) -> Option<String> {
    let mut at = dir.to_string();
    loop {
        let f = join2(&at, "pnpm-workspace.yaml");
        if is_file(&f) {
            return Some(f);
        }
        let up = dirname(&at);
        if up == at {
            return None;
        }
        at = up;
    }
}

/// the version a catalog gives @delurio/cli: `catalog:` and `catalog:default` read `catalog` (or `catalogs.default`),
/// `catalog:<name>` reads `catalogs.<name>`
fn from_catalog(workspace: &str, name: &str) -> Option<String> {
    let v = yaml::parse(&read(workspace)?).ok()?;
    let entry = |c: Option<&Value>| c?.get(CLI_PACKAGE)?.as_str().map(str::to_string);
    if name.is_empty() || name == "default" {
        entry(v.get("catalog")).or_else(|| entry(v.get("catalogs").and_then(|c| c.get("default"))))
    } else {
        entry(v.get("catalogs").and_then(|c| c.get(name)))
    }
}

/// The pin of the repository `start` is in: the nearest package.json at or above it that names @delurio/cli, looked
/// for up to the repository's root (the folder that holds `.git`) or the file system's. None where none names it.
pub fn find_pin(start: &str) -> Option<Pin> {
    let mut at = resolve1(start);
    loop {
        let package_json = join2(&at, "package.json");
        if let Some(spec) = spec_in(&package_json) {
            if let Some(name) = spec.strip_prefix("catalog:") {
                let workspace = workspace_file(&at);
                let version = workspace.as_deref().and_then(|w| from_catalog(w, name.trim())).filter(|v| is_exact(v));
                return Some(Pin { package_dir: at, file: workspace.unwrap_or(package_json), spec, version });
            }
            let version = is_exact(&spec).then(|| spec.clone());
            return Some(Pin { package_dir: at, file: package_json, spec, version });
        }
        let up = dirname(&at);
        if exists(&join2(&at, ".git")) || up == at {
            return None;
        }
        at = up;
    }
}

/// What a command prints, on stderr, when the delurio that runs is not the one the repository at `start` pins: its
/// graphs are held to the pinned release's rules, in its CI, its editor and the panel. None where they are the same,
/// or no exact pin is found.
pub fn mismatch(start: &str, running: &str) -> Option<String> {
    let pin = find_pin(start)?;
    let pinned = pin.version?;
    (pinned != running).then(|| {
        format!(
            "delurio {running} runs here, but this repository pins {CLI_PACKAGE} {pinned} ({}): its graphs are held to {pinned}'s rules. Run the pinned one (npx delurio, pnpm exec delurio), or move the pin.",
            relative(&resolve1(start), &pin.file)
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(files: &[(&str, &str)]) -> String {
        let root = std::env::temp_dir().join(format!(
            "delurio-pin-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        for (name, text) in files {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        root.to_string_lossy().into_owned()
    }

    #[test]
    fn exact_versions() {
        assert!(is_exact("0.26.1"));
        assert!(is_exact("1.0.0-rc.1"));
        for v in ["^0.26.0", "~0.26.0", "0.26", "latest", "catalog:", "0.26.x", "", "0.26.1 || 0.27.0"] {
            assert!(!is_exact(v), "{v}");
        }
        assert_eq!(numbers("0.26.1"), Some((0, 26, 1)));
        assert_eq!(numbers("1.2.3-rc.1"), Some((1, 2, 3)));
        assert_eq!(numbers("1.2"), None);
    }

    #[test]
    fn an_exact_dependency_is_the_pin() {
        let root = tree(&[
            (".git/HEAD", ""),
            ("package.json", r#"{ "devDependencies": { "@delurio/cli": "0.26.1" } }"#),
            ("graphs/shop/flow.yaml", ""),
        ]);
        let pin = find_pin(&join2(&root, "graphs/shop")).unwrap();
        assert_eq!(pin.version.as_deref(), Some("0.26.1"));
        assert_eq!(pin.package_dir, root);
        assert_eq!(pin.file, join2(&root, "package.json"));
        assert_eq!(mismatch(&root, "0.26.1"), None);
        let said = mismatch(&root, "0.27.0").unwrap();
        assert!(
            said.starts_with("delurio 0.27.0 runs here, but this repository pins @delurio/cli 0.26.1 (package.json): "),
            "{said}"
        );
    }

    #[test]
    fn a_catalog_gives_the_version() {
        let root = tree(&[
            (".git/HEAD", ""),
            (
                "pnpm-workspace.yaml",
                "packages: [apps/*]\ncatalog:\n  '@delurio/cli': '0.24.0'\ncatalogs:\n  tools:\n    '@delurio/cli': 0.25.0\n",
            ),
            ("package.json", r#"{ "devDependencies": { "@delurio/cli": "catalog:" } }"#),
            ("apps/web/package.json", r#"{ "dependencies": { "@delurio/cli": "catalog:tools" } }"#),
        ]);
        let pin = find_pin(&root).unwrap();
        assert_eq!(pin.version.as_deref(), Some("0.24.0"));
        assert_eq!(pin.file, join2(&root, "pnpm-workspace.yaml"));
        let web = find_pin(&join2(&root, "apps/web")).unwrap();
        assert_eq!(web.version.as_deref(), Some("0.25.0"));
        assert_eq!(web.package_dir, join2(&root, "apps/web"));
    }

    #[test]
    fn a_range_or_no_dependency_pins_nothing() {
        let range =
            tree(&[(".git/HEAD", ""), ("package.json", r#"{ "devDependencies": { "@delurio/cli": "^0.26.0" } }"#)]);
        let pin = find_pin(&range).unwrap();
        assert_eq!((pin.spec.as_str(), pin.version), ("^0.26.0", None));
        assert_eq!(mismatch(&range, "0.27.0"), None);
        // the repository's root ends the search: a package.json above it is another repository's
        let outer =
            tree(&[("package.json", r#"{ "devDependencies": { "@delurio/cli": "0.1.0" } }"#), ("inner/.git/HEAD", "")]);
        assert_eq!(find_pin(&join2(&outer, "inner")), None);
        let none = tree(&[(".git/HEAD", ""), ("package.json", r#"{ "devDependencies": { "vitest": "4.0.0" } }"#)]);
        assert_eq!(find_pin(&none), None);
    }
}
