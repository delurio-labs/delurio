//! The version of @delurio/cli a package.json names, which is not the pin (SPEC.md §14): the project's file,
//! `delurio.yaml`, is. A product that uses delurio's JavaScript API still names the npm package, exact or through a pnpm
//! catalog (`catalog:`, `catalog:<name>`); where that version is not the one the file pins, `check` says so in a note,
//! since the product's API and its graphs' checker are then two releases.

use crate::config::{Config, is_release};
use crate::js::Value;
use crate::nodepath::{dirname, join2, relative, resolve1};
use crate::sources;
use crate::yaml;

pub const CLI_PACKAGE: &str = "@delurio/cli";

/// Where a package.json names @delurio/cli, and the version it gives.
#[derive(Debug, Clone, PartialEq)]
pub struct Pin {
    /// the folder of the package.json that names the package
    pub package_dir: String,
    /// the file the version is read from: that package.json, or the pnpm-workspace.yaml of its catalog
    pub file: String,
    /// what package.json gives for it, as written: `0.26.1`, `catalog:`, `^0.26.0`
    pub spec: String,
    /// the exact version it gives, or None for a range, a catalog without the package, or anything else
    pub version: Option<String>,
}

fn read(path: &str) -> Option<String> {
    sources::read_to_string(path).ok()
}

fn is_file(path: &str) -> bool {
    sources::is_file(path)
}

fn exists(path: &str) -> bool {
    sources::exists(path)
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

/// The nearest package.json at or above `start` that names @delurio/cli, looked for up to the repository's root (the
/// folder that holds `.git`) or the file system's. None where none names it.
pub fn find_pin(start: &str) -> Option<Pin> {
    yaml::with_stack(|| find_pin_here(start))
}

fn find_pin_here(start: &str) -> Option<Pin> {
    let mut at = resolve1(start);
    loop {
        let package_json = join2(&at, "package.json");
        if let Some(spec) = spec_in(&package_json) {
            if let Some(name) = spec.strip_prefix("catalog:") {
                let workspace = workspace_file(&at);
                let version = workspace.as_deref().and_then(|w| from_catalog(w, name.trim())).filter(|v| is_release(v));
                return Some(Pin { package_dir: at, file: workspace.unwrap_or(package_json), spec, version });
            }
            let version = is_release(&spec).then(|| spec.clone());
            return Some(Pin { package_dir: at, file: package_json, spec, version });
        }
        let up = dirname(&at);
        if exists(&join2(&at, ".git")) || up == at {
            return None;
        }
        at = up;
    }
}

/// What `check` notes where a package.json at or above the project's file names @delurio/cli exactly, and not the
/// release the file pins. None where none names it, it gives a range, or it is the same.
pub fn package_note(config: &Config) -> Option<String> {
    let found = find_pin(&config.dir)?;
    let named = found.version?;
    (named != config.version).then(|| {
        format!(
            "{} names {CLI_PACKAGE} {named}, and {} pins {}: this product's JavaScript API and its graphs' checker are two releases. The file is the pin; the package is for the API alone.",
            relative(&resolve1("."), &found.file),
            config.pin_place("."),
            config.version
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
    fn an_exact_dependency_or_a_catalog_entry() {
        let root = tree(&[
            (".git/HEAD", ""),
            ("package.json", r#"{ "devDependencies": { "@delurio/cli": "0.26.1" } }"#),
            ("graphs/shop/flow.yaml", ""),
        ]);
        let pin = find_pin(&join2(&root, "graphs/shop")).unwrap();
        assert_eq!(pin.version.as_deref(), Some("0.26.1"));
        assert_eq!(pin.file, join2(&root, "package.json"));

        let catalog = tree(&[
            (".git/HEAD", ""),
            (
                "pnpm-workspace.yaml",
                "packages: [apps/*]\ncatalog:\n  '@delurio/cli': '0.24.0'\ncatalogs:\n  tools:\n    '@delurio/cli': 0.25.0\n",
            ),
            ("package.json", r#"{ "devDependencies": { "@delurio/cli": "catalog:" } }"#),
            ("apps/web/package.json", r#"{ "dependencies": { "@delurio/cli": "catalog:tools" } }"#),
        ]);
        let pin = find_pin(&catalog).unwrap();
        assert_eq!(pin.version.as_deref(), Some("0.24.0"));
        assert_eq!(pin.file, join2(&catalog, "pnpm-workspace.yaml"));
        assert_eq!(find_pin(&join2(&catalog, "apps/web")).unwrap().version.as_deref(), Some("0.25.0"));
    }

    #[test]
    fn a_range_or_no_dependency_names_no_version() {
        let range =
            tree(&[(".git/HEAD", ""), ("package.json", r#"{ "devDependencies": { "@delurio/cli": "^0.26.0" } }"#)]);
        let pin = find_pin(&range).unwrap();
        assert_eq!((pin.spec.as_str(), pin.version), ("^0.26.0", None));
        // the repository's root ends the search: a package.json above it is another repository's
        let outer =
            tree(&[("package.json", r#"{ "devDependencies": { "@delurio/cli": "0.1.0" } }"#), ("inner/.git/HEAD", "")]);
        assert_eq!(find_pin(&join2(&outer, "inner")), None);
        let none = tree(&[(".git/HEAD", ""), ("package.json", r#"{ "devDependencies": { "vitest": "4.0.0" } }"#)]);
        assert_eq!(find_pin(&none), None);
    }

    #[test]
    fn files_that_nest_deep_name_no_version() {
        let workspace = format!("catalog: {}{}\n", "[".repeat(100_000), "]".repeat(100_000));
        let package = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
        let root = tree(&[
            (".git/HEAD", ""),
            ("pnpm-workspace.yaml", &workspace),
            ("package.json", r#"{ "dependencies": { "@delurio/cli": "catalog:" } }"#),
            ("web/package.json", &package),
        ]);
        let on_little =
            std::thread::Builder::new().stack_size(512 * 1024).spawn(move || find_pin(&join2(&root, "web")));
        let pin = on_little.unwrap().join().unwrap().unwrap();
        assert_eq!((pin.spec.as_str(), pin.version), ("catalog:", None));
    }

    #[test]
    fn a_package_json_that_names_another_release_is_noted() {
        let root = tree(&[
            (".git/HEAD", ""),
            ("delurio.yaml", "delurio: 0.27.0\n"),
            ("package.json", r#"{ "dependencies": { "@delurio/cli": "0.26.1" } }"#),
        ]);
        let config = crate::config::read(&join2(&root, "delurio.yaml")).unwrap();
        let said = package_note(&config).unwrap();
        assert!(said.contains("names @delurio/cli 0.26.1, and "), "{said}");
        assert!(
            said.contains(
                "delurio.yaml:1 pins 0.27.0: this product's JavaScript API and its graphs' checker are two releases"
            ),
            "{said}"
        );
        let same = tree(&[
            (".git/HEAD", ""),
            ("delurio.yaml", "delurio: 0.27.0\n"),
            ("package.json", r#"{ "dependencies": { "@delurio/cli": "0.27.0" } }"#),
        ]);
        assert_eq!(package_note(&crate::config::read(&join2(&same, "delurio.yaml")).unwrap()), None);
    }
}
