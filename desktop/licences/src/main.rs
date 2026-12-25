//! `delurio-desktop-licences <page>` writes the page that is installed beside the app: every crate the app is built from
//! on this platform, and the licence texts those crates carry. `install-local` runs it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use anyhow::Context as _;
use serde::Deserialize;

/// The crate the app is.
const APP: &str = "delurio-desktop";

/// What the files that a crate keeps its licence in begin with, in small letters.
const NAMES: [&str; 6] = ["license", "licence", "copying", "copyright", "notice", "unlicense"];

/// The MIT License for the crates that name it and carry no text.
const MIT: &str = include_str!("mit.txt");

/// What `cargo metadata` says, as far as it is read here.
#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    version: String,
    license: Option<String>,
    license_file: Option<PathBuf>,
    repository: Option<String>,
    authors: Vec<String>,
    /// None for a crate taken by path.
    source: Option<String>,
    manifest_path: PathBuf,
}

fn main() -> anyhow::Result<()> {
    let page = env::args_os().nth(1).context("usage: delurio-desktop-licences <page>")?;
    let desktop = desktop()?;
    let repository = desktop.parent().context("the workspace is in the repository")?;
    let own = [fs::read_to_string(repository.join("LICENSE"))?, fs::read_to_string(repository.join("NOTICE"))?];
    let html = write(&crates(desktop)?, &own)?;
    fs::write(&page, html).with_context(|| format!("{} cannot be written", page.display()))
}

/// The workspace's folder.
fn desktop() -> anyhow::Result<&'static Path> {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().context("this crate is in the workspace's folder")
}

fn cargo(desktop: &Path, arguments: &[&str]) -> anyhow::Result<Vec<u8>> {
    let cargo = env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let said = Command::new(cargo).current_dir(desktop).args(arguments).output().context("cargo did not start")?;
    anyhow::ensure!(said.status.success(), "cargo {}: {}", arguments[0], String::from_utf8_lossy(&said.stderr));
    Ok(said.stdout)
}

/// The crates in the app's binary, by name and version. `cargo tree` says which they are, by the features of a build:
/// `cargo metadata`, which knows their licences, counts the features that the tests turn on as well.
fn crates(desktop: &Path) -> anyhow::Result<Vec<Package>> {
    let metadata = cargo(desktop, &["metadata", "--locked", "--format-version=1", "--filter-platform=host-tuple"])?;
    let metadata: Metadata = serde_json::from_slice(&metadata).context("cargo metadata's answer is not known here")?;
    let mut packages: BTreeMap<_, _> = metadata
        .packages
        .into_iter()
        .map(|package| ((package.name.clone(), package.version.clone()), package))
        .collect();

    let tree = ["tree", "--locked", "--package", APP, "--edges=normal", "--prefix=none", "--format={p}"];
    let tree = String::from_utf8(cargo(desktop, &tree)?)?;
    // `gpui v0.3.0 (/its/folder)`, and `(*)` where it was said before
    let crate_of = |line: &str| {
        let mut words = line.split(' ');
        Some((words.next()?.to_owned(), words.next()?.strip_prefix('v')?.to_owned()))
    };
    let names: BTreeSet<_> = tree.lines().filter_map(crate_of).collect();
    let find = |name| packages.remove(&name).with_context(|| format!("cargo metadata has no {} {}", name.0, name.1));
    names.into_iter().map(find).collect()
}

/// The licence texts a crate carries.
fn texts(package: &Package) -> anyhow::Result<BTreeSet<String>> {
    let folder = package.manifest_path.parent().context("a manifest is in a folder")?;
    let mut files: BTreeSet<_> = package.license_file.iter().map(|file| folder.join(file)).collect();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if entry.file_type()?.is_file() && NAMES.iter().any(|begins| name.starts_with(begins)) {
            files.insert(entry.path());
        }
    }
    let read = |file: PathBuf| {
        let text = fs::read(&file).with_context(|| format!("{} cannot be read", file.display()))?;
        Ok(String::from_utf8_lossy(&text).replace("\r\n", "\n").trim().to_owned())
    };
    files.into_iter().map(read).collect()
}

fn write(crates: &[Package], own: &[String]) -> anyhow::Result<String> {
    let (mut rows, mut carried) = (String::new(), BTreeMap::<String, Vec<String>>::new());
    for package in crates {
        let name = format!("{} {}", package.name, package.version);
        let licence = package.license.as_deref().unwrap_or("in its own words, below");
        let mut texts = texts(package)?;
        // the repository's own crates are under its licence, at the top
        let is_own = package.source.is_none() && package.name.starts_with("delurio");
        let mut note = String::new();
        if texts.is_empty() && !is_own {
            // Apache-2.0's text is at the top too
            if licence.contains("MIT") {
                texts.insert(MIT.trim().to_owned());
            } else {
                anyhow::ensure!(
                    licence.contains("Apache-2.0"),
                    "{name} carries no licence text, and is under {licence}"
                );
            }
            note = format!(
                "; no text of its own, by {}",
                if package.authors.is_empty() {
                    format!("the {} authors", package.name)
                } else {
                    package.authors.join(", ")
                }
            );
        }
        let source = match (&package.source, &package.repository) {
            (Some(_), _) => format!("https://crates.io/crates/{}/{}", package.name, package.version),
            (None, Some(repository)) => repository.clone(),
            (None, None) => String::new(),
        };
        writeln!(
            rows,
            "<li><a href=\"{}\">{}</a>: {}{}</li>",
            escaped(&source),
            escaped(&name),
            escaped(licence),
            escaped(&note)
        )?;
        for text in texts {
            carried.entry(text).or_default().push(name.clone());
        }
    }
    let (mut top, mut texts) = (String::new(), String::new());
    for text in own {
        writeln!(top, "<pre>{}</pre>", escaped(text.trim()))?;
    }
    for (text, of) in &carried {
        write!(texts, "<h3>{}</h3>\n<pre>{}</pre>\n", escaped(&of.join(", ")), escaped(text))?;
    }
    Ok(format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width">
<title>delurio desktop: licences</title>
<style>
:root {{ color-scheme: light dark; font: 1rem/1.5 system-ui, sans-serif }}
body {{ max-width: 80ch; margin: 2rem auto; padding: 0 1rem }}
h3 {{ font-size: 1rem }}
pre {{ white-space: pre-wrap; overflow-wrap: anywhere; font-size: .8rem }}
</style>
</head>
<body>
<main>
<h1>delurio desktop: licences</h1>
<p>The app is under the Apache License 2.0. It is built from {count} Rust crates, each under its own licence, and Rust's
standard library, under MIT or Apache-2.0.</p>
<h2>delurio</h2>
{top}<h2>The crates</h2>
<ul>
{rows}</ul>
<h2>Their texts</h2>
{texts}</main>
</body>
</html>
"#,
        count = crates.len()
    ))
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_has_every_crate_of_the_app_and_no_test_s() -> anyhow::Result<()> {
        let crates = crates(desktop()?)?;
        let has = |name: &str| crates.iter().any(|package| package.name == name);
        assert!(has(APP) && has("gpui") && has("gpui-kit-assets") && has("delurio-core"));
        assert!(!has("insta") && !has("proptest") && !has("delurio-desktop-licences"));

        let page = write(&crates, &["Apache <License>".to_owned()])?;
        for package in &crates {
            assert!(page.contains(&format!(">{} {}</a>", package.name, package.version)), "{}", package.name);
        }
        // the icons' own, which the crate's licence does not say
        assert!(page.contains("Lucide"));
        assert!(page.contains("Apache &lt;License&gt;"));
        Ok(())
    }

    #[test]
    fn a_crate_with_no_text_under_a_licence_not_known_here_is_refused() -> anyhow::Result<()> {
        let folder = env::temp_dir().join(format!("delurio-licences-{}", std::process::id()));
        fs::create_dir_all(&folder)?;
        let mut package = Package {
            name: "a".to_owned(),
            version: "1.0.0".to_owned(),
            license: Some("ISC".to_owned()),
            license_file: None,
            repository: None,
            authors: Vec::new(),
            source: Some("registry".to_owned()),
            manifest_path: folder.join("Cargo.toml"),
        };
        let refused = write(std::slice::from_ref(&package), &[]);
        package.license = Some("MIT/Apache-2.0".to_owned());
        let written = write(std::slice::from_ref(&package), &[]);
        fs::remove_dir_all(folder)?;
        assert!(refused.is_err());
        assert!(written?.contains("Permission is hereby granted"));
        Ok(())
    }
}
