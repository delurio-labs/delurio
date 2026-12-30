//! A gallery on this machine (F(cli.replay) `replaying`, with `--gallery`): the baselines a capture is held to are files
//! of this checkout, found here by the binding's own word (SPEC.md §7, `gallery.baseline`), and its pictures are kept
//! here alone (D:cli-gallery-held-to-the-checkout). The engine names a binding, a state, a theme and a width; every path
//! is made here from them, and none that leaves the checkout, through a link too, is read or written.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Component, Path, PathBuf};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::binding::{Binding, BindingError, normal};
use crate::report::plain;

/// the most one picture weighs, as the engine takes a capture
const MAX_PICTURE: u64 = 4 * 1024 * 1024;
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
/// the files of a gallery's report, beside its captures
const REPORTS: [&str; 3] = ["index.html", "gallery.md", "gallery.json"];

fn err<T>(said: impl Into<String>) -> Result<T, BindingError> {
    Err(BindingError(said.into()))
}

/// The sha256 of some bytes, in lowercase hex.
pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().fold(String::new(), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// a state's name, as a graph gives it, an exit's with its cause after a dot (`invalid_token.dpop_bound`): it names a
/// folder, so a dot is never first or last, nor beside another
fn is_state(name: &str) -> bool {
    let is_word = |word: &str| {
        word.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && word.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    };
    let (state, cause) = name.split_once('.').map_or((name, None), |(state, cause)| (state, Some(cause)));
    name.len() <= 100 && is_word(state) && cause.is_none_or(is_word)
}

/// a theme's name, as a binding gives it: it names a file
fn is_theme(name: &str) -> bool {
    name.len() <= 32
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Whether a file is a capture's by its name, `<theme>-<width>.png`.
fn is_capture(file: &str) -> bool {
    let named = file.strip_suffix(".png").and_then(|n| n.rsplit_once('-'));
    named.is_some_and(|(theme, width)| {
        is_theme(theme)
            && !width.starts_with('0')
            && width.bytes().all(|b| b.is_ascii_digit())
            && width.parse::<u32>().is_ok_and(|w| w <= 10_000)
    })
}

/// Which capture of a flow: its state, theme and width.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Shot {
    state: String,
    theme: String,
    width: u32,
}

impl Shot {
    /// its file in a folder of captures, `<state>/<theme>-<width>.png`, its names held to what names a file here
    fn file(&self, picture: Kind) -> Result<PathBuf, BindingError> {
        if !is_state(&self.state) || !is_theme(&self.theme) || !(1..=10_000).contains(&self.width) {
            return err("the engine named no capture of a gallery");
        }
        let end = match picture {
            Kind::Capture => "png",
            Kind::Thumb => "thumb.png",
            Kind::Diff => "diff.png",
        };
        Ok(Path::new(&self.state).join(format!("{}-{}.{end}", self.theme, self.width)))
    }
}

/// What a picture of a gallery shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// the state itself
    Capture,
    /// the same, small
    Thumb,
    /// what changed since its baseline
    Diff,
}

/// A picture as the engine hands it over.
#[derive(Debug, Deserialize)]
pub struct Handed {
    binding: String,
    #[serde(flatten)]
    shot: Shot,
    sha256: String,
    picture: Kind,
    data: String,
}

/// A picture that came whole, to be written.
#[derive(Debug, Clone)]
pub struct Taken {
    /// the binding it was captured through, as its path was sent
    pub binding: String,
    shot: Shot,
    kind: Kind,
    bytes: Vec<u8>,
}

/// What the engine asks before it compares a capture.
#[derive(Debug, Deserialize)]
pub struct AskedBaseline {
    binding: String,
    #[serde(flatten)]
    shot: Shot,
    sha256: String,
}

/// A capture's path where it may be read and written: `path` with every link on its way followed, inside `root`.
/// `root` is itself with no link in it. What does not exist yet is taken as written.
fn inside(root: &Path, path: &Path) -> Result<PathBuf, BindingError> {
    let path = normal(path);
    let shown = path.strip_prefix(root).unwrap_or(&path).display();
    let outside = || BindingError(format!("{shown} leads outside {}: it is neither read nor written", root.display()));
    let rest = path.strip_prefix(root).map_err(|_| outside())?;
    let mut at = root.to_path_buf();
    let mut parts = rest.components();
    while let Some(part) = parts.next() {
        if !matches!(part, Component::Normal(_)) {
            return Err(outside());
        }
        let next = at.join(part);
        match next.symlink_metadata() {
            Ok(m) if m.is_symlink() => {
                let real = next.canonicalize().map_err(|e| BindingError(format!("{shown} cannot be followed: {e}")))?;
                if !real.starts_with(root) {
                    return Err(outside());
                }
                at = real;
            }
            Ok(_) => at = next,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                at = next;
                // one part at a time: joining what is left when nothing is would end the path with a separator
                at.extend(parts.by_ref());
            }
            Err(e) => return err(format!("{shown}: {e}")),
        }
    }
    Ok(at)
}

/// a picture's bytes, or None where there is no such file
fn picture_at(path: &Path, shown: &str) -> Result<Option<Vec<u8>>, BindingError> {
    let of = |e: std::io::Error| BindingError(format!("{shown} cannot be read: {e}"));
    let about = match path.metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        about => about.map_err(of)?,
    };
    if !about.is_file() {
        return err(format!("{shown} is not a file"));
    }
    if about.len() > MAX_PICTURE {
        return err(format!("{shown} is larger than a capture may be (4 MiB)"));
    }
    std::fs::read(path).map(Some).map_err(of)
}

/// Writes a whole file in the old one's place: it is never half written, and a link there is replaced, not followed.
fn put(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let folder = path.parent().unwrap_or(Path::new("/"));
    std::fs::create_dir_all(folder)?;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let next = folder.join(format!(".{name}.{}", std::process::id()));
    let _ = std::fs::remove_file(&next);
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&next)
        .and_then(|mut file| file.write_all(bytes))
        .and_then(|()| std::fs::rename(&next, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&next);
    }
    written
}

/// The files `goes` takes, by their state and name, out of a folder of captures: found, none removed. Only what is named
/// as a capture's is ever offered, so a file someone else put there stays.
fn found(folder: &Path, goes: impl Fn(&str, &str) -> bool) -> std::io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let states = match std::fs::read_dir(folder) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
        states => states?,
    };
    for state in states {
        let state = state?;
        let name = state.file_name().to_string_lossy().into_owned();
        // a link to a folder is not entered: what it leads to is not the gallery's
        if !state.file_type()?.is_dir() || !is_state(&name) {
            continue;
        }
        for file in std::fs::read_dir(state.path())? {
            let file = file?;
            if !file.file_type()?.is_dir() && goes(&name, &file.file_name().to_string_lossy()) {
                out.push(file.path());
            }
        }
    }
    out.sort();
    Ok(out)
}

fn take_away(files: &[PathBuf]) -> std::io::Result<()> {
    for file in files {
        std::fs::remove_file(file)?;
        if let Some(folder) = file.parent() {
            // only when it holds nothing else
            let _ = std::fs::remove_dir(folder);
        }
    }
    Ok(())
}

/// Where the baselines of each binding of a gallery are, in this checkout.
#[derive(Debug, Clone)]
pub struct Baselines {
    root: PathBuf,
    folders: HashMap<String, PathBuf>,
}

impl Baselines {
    /// The folders of these bindings, by the path each was sent under. `root` is the checkout's, with no link in it.
    ///
    /// # Errors
    /// When one is outside the checkout, or two flows have the same.
    pub fn of(root: &Path, bindings: &HashMap<String, Binding>) -> Result<Self, BindingError> {
        let mut folders = HashMap::new();
        let mut taken: BTreeMap<PathBuf, &str> = BTreeMap::new();
        for (name, binding) in bindings {
            let written = binding.baselines();
            let at = inside(root, &written).map_err(|e| BindingError(format!("{name}: gallery.baseline: {}", e.0)))?;
            if let Some(other) = taken.insert(at, &binding.flow) {
                return err(format!(
                    "{other} and {} keep their baselines in one folder, {}: give each its own gallery.baseline",
                    binding.flow,
                    written.strip_prefix(root).unwrap_or(&written).display()
                ));
            }
            // the links on its way are followed again each time it is read or written
            folders.insert(name.clone(), written);
        }
        Ok(Self { root: root.to_path_buf(), folders })
    }

    fn folder(&self, binding: &str) -> Result<&PathBuf, BindingError> {
        self.folders.get(binding).ok_or_else(|| BindingError(format!("{binding} is no binding of this gallery")))
    }

    fn shown(&self, path: &Path) -> String {
        path.strip_prefix(&self.root).unwrap_or(path).to_string_lossy().replace('\\', "/")
    }

    /// A capture's baseline: that it is the same, its bytes, or that there is none.
    ///
    /// # Errors
    /// When it is outside the checkout, or is no picture that can be read.
    pub fn answer(&self, asked: &AskedBaseline) -> Result<serde_json::Value, BindingError> {
        let path = self.folder(&asked.binding)?.join(asked.shot.file(Kind::Capture)?);
        let bytes = picture_at(&inside(&self.root, &path)?, &self.shown(&path))?;
        Ok(match bytes {
            None => serde_json::json!({ "baseline": "none" }),
            Some(b) if sha256(&b) == asked.sha256 => serde_json::json!({ "baseline": "same" }),
            Some(b) => serde_json::json!({ "baseline": "other", "data": BASE64.encode(b) }),
        })
    }

    /// A picture the engine handed over, once its names and its bytes are what it says.
    ///
    /// # Errors
    /// When they are not.
    pub fn take(&self, handed: Handed) -> Result<Taken, BindingError> {
        self.folder(&handed.binding)?;
        handed.shot.file(handed.picture)?;
        let bytes = BASE64.decode(&handed.data).unwrap_or_default();
        if !bytes.starts_with(PNG) || bytes.len() as u64 > MAX_PICTURE || sha256(&bytes) != handed.sha256 {
            return err("a picture of the gallery did not come whole");
        }
        Ok(Taken { binding: handed.binding, shot: handed.shot, kind: handed.picture, bytes })
    }

    /// Makes the captures of a gallery that was walked whole the baselines, and takes away those of states, themes and
    /// widths it no longer has; a state that was not captured keeps its own. Everything is read and held before the first
    /// file is touched.
    ///
    /// # Errors
    /// When a capture is not here as the engine gave it, a path leads out of the checkout, or a file cannot be written.
    pub fn update(
        &self,
        out: &Out,
        names: &BTreeMap<String, String>,
        galleries: &BTreeMap<String, Gallery>,
    ) -> Result<Updated, BindingError> {
        let mut writes: Vec<(PathBuf, String, Vec<u8>)> = Vec::new();
        let mut gone = Vec::new();
        for (binding, gallery) in galleries {
            let folder = self.folder(binding)?;
            for (shot, sum) in gallery.captured() {
                let file = shot.file(Kind::Capture)?;
                let kept = out.at(&names[binding], &Path::new("captures").join(&file))?;
                let shown = kept.display().to_string();
                let bytes = picture_at(&kept, &shown)?.filter(|b| sha256(b) == sum);
                let bytes = bytes.ok_or_else(|| BindingError(format!("{shown} is not the capture that was taken")))?;
                let written = folder.join(file);
                let path = inside(&self.root, &written)?;
                let shown = self.shown(&written);
                if picture_at(&path, &shown)?.as_ref() != Some(&bytes) {
                    writes.push((path, shown, bytes));
                }
            }
            let (states, files) = gallery.has()?;
            let at = inside(&self.root, folder)?;
            let stale = found(&at, |state, file| is_capture(file) && !(states.contains(state) && files.contains(file)));
            gone.extend(stale.map_err(|e| BindingError(format!("{}: {e}", self.shown(folder))))?);
        }
        for (path, shown, bytes) in &writes {
            put(path, bytes).map_err(|e| BindingError(format!("{shown} could not be written: {e}")))?;
        }
        take_away(&gone).map_err(|e| BindingError(format!("an old baseline could not be taken away: {e}")))?;
        Ok(Updated {
            wrote: writes.into_iter().map(|w| w.1).collect(),
            took: gone.iter().map(|g| self.shown(g)).collect(),
        })
    }
}

/// The baselines an update changed, by their paths in the checkout.
#[derive(Debug, PartialEq, Eq)]
pub struct Updated {
    wrote: Vec<String>,
    took: Vec<String>,
}

impl Updated {
    /// The lines that say so.
    pub fn lines(&self) -> String {
        if self.wrote.is_empty() && self.took.is_empty() {
            return "the baselines were already these captures\n".into();
        }
        let mut out = String::new();
        for (what, files) in [("wrote", &self.wrote), ("took away", &self.took)] {
            if !files.is_empty() {
                let _ = writeln!(out, "{what} {}:", plural(files.len(), "baseline"));
                files.iter().for_each(|f| {
                    let _ = writeln!(out, "  {}", plain(f));
                });
            }
        }
        out
    }
}

/// Where a gallery's files go, `<base>/<flow>/`, and the folder none of them may leave.
#[derive(Debug, Clone)]
pub struct Out {
    within: PathBuf,
    base: PathBuf,
}

impl Out {
    /// `.delurio/gallery` of a checkout.
    pub fn of_checkout(root: &Path) -> Self {
        Self { within: root.to_path_buf(), base: root.join(".delurio").join("gallery") }
    }

    /// A folder the person named, made where it is not there yet.
    ///
    /// # Errors
    /// When it cannot be made.
    pub fn at_folder(folder: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(folder)?;
        let base = folder.canonicalize()?;
        Ok(Self { within: base.clone(), base })
    }

    fn at(&self, flow: &str, file: &Path) -> Result<PathBuf, BindingError> {
        inside(&self.within, &self.base.join(crate::report::folder_name(flow)).join(file))
    }

    /// Takes away the last gallery's files of a flow, so none of them stands for this one's.
    ///
    /// # Errors
    /// When one cannot be taken away.
    pub fn clear(&self, flow: &str) -> Result<(), BindingError> {
        let of = |e: std::io::Error| BindingError(format!("the last gallery of {flow} could not be taken away: {e}"));
        let ours = |_: &str, file: &str| {
            let whole = file.strip_suffix(".thumb.png").or_else(|| file.strip_suffix(".diff.png"));
            whole.map_or_else(|| is_capture(file), |name| is_capture(&format!("{name}.png")))
        };
        take_away(&found(&self.at(flow, Path::new("captures"))?, ours).map_err(of)?).map_err(of)?;
        for name in REPORTS {
            match std::fs::remove_file(self.at(flow, Path::new(name))?) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(of(e)),
                _ => {}
            }
        }
        Ok(())
    }

    /// Writes one picture where the gallery's page links it: `captures/<state>/<theme>-<width>.png`, `.thumb.png` or
    /// `.diff.png`.
    ///
    /// # Errors
    /// When it cannot be written.
    pub fn picture(&self, flow: &str, taken: &Taken) -> Result<(), BindingError> {
        let path = self.at(flow, &Path::new("captures").join(taken.shot.file(taken.kind)?))?;
        put(&path, &taken.bytes).map_err(|e| BindingError(format!("{}: {e}", path.display())))
    }

    /// Writes a flow's page and reports, and gives the page's path.
    ///
    /// # Errors
    /// When one cannot be written.
    pub fn reports(&self, flow: &str, reports: &BTreeMap<String, String>) -> Result<PathBuf, BindingError> {
        for name in REPORTS {
            if let Some(text) = reports.get(name) {
                let path = self.at(flow, Path::new(name))?;
                put(&path, text.as_bytes()).map_err(|e| BindingError(format!("{}: {e}", path.display())))?;
            }
        }
        self.at(flow, Path::new(REPORTS[0]))
    }
}

/// A flow's gallery, as its result has it (delurio-gallery/0): what this machine reads of it.
#[derive(Debug, Clone, Deserialize)]
pub struct Gallery {
    matrix: Matrix,
    states: Vec<State>,
}

#[derive(Debug, Clone, Deserialize)]
struct Matrix {
    themes: Vec<Theme>,
    widths: Vec<u32>,
}

#[derive(Debug, Clone, Deserialize)]
struct Theme {
    name: String,
}

#[derive(Debug, Clone, Deserialize)]
struct State {
    state: String,
    status: String,
    #[serde(default)]
    captures: Vec<Capture>,
    #[serde(default)]
    findings: Vec<serde::de::IgnoredAny>,
}

#[derive(Debug, Clone, Deserialize)]
struct Capture {
    theme: String,
    width: u32,
    #[serde(default)]
    picture: Option<String>,
    #[serde(default)]
    error: Option<String>,
}

impl Gallery {
    /// each capture that may be a baseline, with its sha256: one that failed, or of a screen that is not the state's, is
    /// none
    fn captured(&self) -> impl Iterator<Item = (Shot, &str)> {
        self.states.iter().filter(|s| s.status == "captured").flat_map(|s| {
            s.captures.iter().filter(|c| c.error.is_none()).filter_map(|c| {
                let shot = Shot { state: s.state.clone(), theme: c.theme.clone(), width: c.width };
                Some((shot, c.picture.as_deref()?))
            })
        })
    }

    /// the states it has, captured or not, and the files each has a baseline in
    fn has(&self) -> Result<(BTreeSet<&str>, BTreeSet<String>), BindingError> {
        let states: BTreeSet<&str> = self.states.iter().map(|s| s.state.as_str()).collect();
        let themes = &self.matrix.themes;
        let files: BTreeSet<String> =
            themes.iter().flat_map(|t| self.matrix.widths.iter().map(|w| format!("{}-{w}.png", t.name))).collect();
        // with none of either, every baseline would be one it no longer has
        if states.is_empty() || files.is_empty() {
            return err("the gallery came with no state, theme or width");
        }
        Ok((states, files))
    }

    /// How much of it there is, in words.
    pub fn counted(&self) -> String {
        let captures = self.states.iter().flat_map(|s| &s.captures).filter(|c| c.error.is_none()).count();
        let findings = self.states.iter().map(|s| s.findings.len()).sum();
        let (states, captures) = (plural(self.states.len(), "state"), plural(captures, "capture"));
        format!("{states}, {captures}, {}", plural(findings, "WCAG finding"))
    }
}

/// A count and its word.
pub fn plural(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Folder;

    fn png(word: &str) -> Vec<u8> {
        [PNG, word.as_bytes()].concat()
    }
    fn shot(state: &str, theme: &str, width: u32) -> Shot {
        Shot { state: state.into(), theme: theme.into(), width }
    }
    /// a checkout with one flow, `shop.pay`, whose binding says `gallery`
    fn checkout(gallery: &str) -> (Folder, HashMap<String, Binding>) {
        let f = Folder::with(&[("repo/bind/pay.binding.yaml", &format!("kind: binding\nflow: shop.pay\n{gallery}"))]);
        let b = Binding::read(&f.path("repo/bind/pay.binding.yaml")).unwrap();
        (f, HashMap::from([("bind/pay.binding.yaml".to_string(), b)]))
    }
    fn names() -> BTreeMap<String, String> {
        BTreeMap::from([("bind/pay.binding.yaml".to_string(), "shop.pay".to_string())])
    }
    fn ask(b: &Baselines, shot: Shot, sum: &str) -> Result<serde_json::Value, BindingError> {
        b.answer(&AskedBaseline { binding: "bind/pay.binding.yaml".into(), shot, sha256: sum.into() })
    }
    fn write(f: &Folder, name: &str, bytes: &[u8]) {
        f.write(name, "");
        std::fs::write(f.path(name), bytes).unwrap();
    }
    fn files(at: &Path) -> Vec<String> {
        let mut out = Vec::new();
        let mut left = vec![at.to_path_buf()];
        while let Some(folder) = left.pop() {
            for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                if e.file_type().unwrap().is_dir() {
                    left.push(e.path());
                } else {
                    out.push(e.path().strip_prefix(at).unwrap().to_string_lossy().replace('\\', "/"));
                }
            }
        }
        out.sort();
        out
    }

    #[test]
    fn an_exit_that_names_its_cause_has_its_folder_and_nothing_else_with_a_dot_does() {
        let (f, bindings) = checkout("");
        write(&f, "repo/bind/gallery/shop.pay/invalid_token.dpop_bound/dark-390.png", &png("a"));
        let b = Baselines::of(&f.path("repo"), &bindings).unwrap();
        let at = |state| shot(state, "dark", 390);
        assert_eq!(ask(&b, at("invalid_token.dpop_bound"), &sha256(&png("a"))).unwrap()["baseline"], "same");
        for name in ["", ".", "..", ".a", "a.", "a..b", "a.b.c", "a/b", "../a", "a.1", &"a".repeat(101)] {
            assert!(!is_state(name), "{name}");
            assert!(ask(&b, at(name), "").is_err(), "{name}");
        }
    }

    #[test]
    fn a_baseline_is_the_same_other_or_none() {
        let (f, bindings) = checkout("");
        write(&f, "repo/bind/gallery/shop.pay/cart/dark-390.png", &png("a"));
        let b = Baselines::of(&f.path("repo"), &bindings).unwrap();
        let at = || shot("cart", "dark", 390);
        assert_eq!(ask(&b, at(), &sha256(&png("a"))).unwrap()["baseline"], "same");
        let other = ask(&b, at(), &sha256(&png("b"))).unwrap();
        assert_eq!((&other["baseline"], &other["data"]), (&"other".into(), &BASE64.encode(png("a")).into()));
        assert_eq!(ask(&b, shot("cart", "dark", 391), "").unwrap(), serde_json::json!({ "baseline": "none" }));
    }

    #[test]
    fn the_binding_says_where_its_baselines_are() {
        let (f, bindings) = checkout("gallery: { baseline: ../shots }\n");
        write(&f, "repo/shots/cart/dark-390.png", &png("a"));
        let b = Baselines::of(&f.path("repo"), &bindings).unwrap();
        assert_eq!(ask(&b, shot("cart", "dark", 390), &sha256(&png("a"))).unwrap()["baseline"], "same");
    }

    #[test]
    fn a_name_that_is_none_reaches_no_file() {
        let (f, bindings) = checkout("");
        write(&f, "repo/bind/gallery/shop.pay/x-1.png", &png("a"));
        let b = Baselines::of(&f.path("repo"), &bindings).unwrap();
        for bad in [
            shot("..", "x", 1),
            shot("", "x", 1),
            shot("a/b", "x", 1),
            shot("cart", "../x", 1),
            shot("cart", "Dark", 1),
            shot("cart", "", 1),
            shot("cart", "x", 0),
            shot("cart", "x", 10_001),
        ] {
            assert!(ask(&b, bad.clone(), "").is_err(), "{bad:?}");
        }
        let other = AskedBaseline { binding: "other".into(), shot: shot("cart", "x", 1), sha256: String::new() };
        assert!(b.answer(&other).is_err());
    }

    #[test]
    fn a_baseline_folder_outside_the_checkout_is_refused() {
        let (f, bindings) = checkout("gallery: { baseline: ../../shots }\n");
        let said = Baselines::of(&f.path("repo"), &bindings).unwrap_err().0;
        assert!(said.contains("gallery.baseline") && said.contains("outside"), "{said}");
    }

    #[test]
    fn two_flows_do_not_share_a_folder_of_baselines() {
        let (f, mut bindings) = checkout("gallery: { baseline: shots }\n");
        f.write("repo/bind/b.binding.yaml", "kind: binding\nflow: shop.read\ngallery: { baseline: ./shots/ }\n");
        bindings.insert("b".into(), Binding::read(&f.path("repo/bind/b.binding.yaml")).unwrap());
        assert!(Baselines::of(&f.path("repo"), &bindings).unwrap_err().0.contains("in one folder"));
    }

    #[cfg(unix)]
    #[test]
    fn no_link_leads_out_of_the_checkout() {
        use std::os::unix::fs::symlink;
        let (f, bindings) = checkout("");
        write(&f, "secret/dark-390.png", &png("a"));
        let root = f.path("repo");
        // the folder of all of them, a state's folder, a file, and a link to what is not there
        std::fs::create_dir_all(f.path("repo/bind/gallery/shop.pay/paid")).unwrap();
        let b = Baselines::of(&root, &bindings).unwrap();
        symlink(f.path("secret"), f.path("repo/bind/gallery/shop.pay/cart")).unwrap();
        symlink(f.path("secret/dark-390.png"), f.path("repo/bind/gallery/shop.pay/paid/dark-390.png")).unwrap();
        symlink(f.path("secret/new.png"), f.path("repo/bind/gallery/shop.pay/paid/dark-1.png")).unwrap();
        for at in [shot("cart", "dark", 390), shot("paid", "dark", 390), shot("paid", "dark", 1)] {
            assert!(ask(&b, at.clone(), "").is_err(), "{at:?}");
        }
        std::fs::rename(f.path("repo/bind/gallery"), f.path("repo/bind/was")).unwrap();
        symlink(f.path("secret"), f.path("repo/bind/gallery")).unwrap();
        assert!(Baselines::of(&root, &bindings).is_err());
        // one that stays in it is followed
        std::fs::remove_file(f.path("repo/bind/gallery")).unwrap();
        write(&f, "repo/shots/shop.pay/cart/dark-390.png", &png("a"));
        symlink("../shots", f.path("repo/bind/gallery")).unwrap();
        let b = Baselines::of(&root, &bindings).unwrap();
        assert_eq!(ask(&b, shot("cart", "dark", 390), "").unwrap()["baseline"], "other");
        // and the pictures of the last gallery, or this one's, go through no link either
        symlink(f.path("secret"), f.path("repo/.delurio")).unwrap();
        assert!(Out::of_checkout(&root).clear("shop.pay").is_err());
        assert!(
            Out::of_checkout(&root).reports("shop.pay", &BTreeMap::from([("index.html".into(), "x".into())])).is_err()
        );
        assert_eq!(files(&f.path("secret")), ["dark-390.png"]);
    }

    #[test]
    fn a_picture_is_taken_only_whole() {
        let (f, bindings) = checkout("");
        let b = Baselines::of(&f.path("repo"), &bindings).unwrap();
        let handed = |bytes: &[u8], sum: &str, binding: &str| Handed {
            binding: binding.into(),
            shot: shot("cart", "dark", 390),
            sha256: sum.into(),
            picture: Kind::Diff,
            data: BASE64.encode(bytes),
        };
        let (good, at) = (png("a"), "bind/pay.binding.yaml");
        let out = Out::of_checkout(&f.path("repo"));
        out.picture("shop.pay", &b.take(handed(&good, &sha256(&good), at)).unwrap()).unwrap();
        assert_eq!(files(&f.path("repo/.delurio/gallery")), ["shop.pay/captures/cart/dark-390.diff.png"]);
        // the next one goes beside it, into a folder that is there by now
        let second = Taken { kind: Kind::Thumb, ..b.take(handed(&good, &sha256(&good), at)).unwrap() };
        out.picture("shop.pay", &second).unwrap();
        out.reports("shop.pay", &BTreeMap::from([("index.html".to_string(), "x".to_string())])).unwrap();
        assert_eq!(
            files(&f.path("repo/.delurio/gallery/shop.pay")),
            ["captures/cart/dark-390.diff.png", "captures/cart/dark-390.thumb.png", "index.html"]
        );
        assert!(b.take(handed(&good, &sha256(b"x"), at)).is_err());
        assert!(b.take(handed(b"<html>", &sha256(b"<html>"), at)).is_err());
        assert!(b.take(handed(&good, &sha256(&good), "other")).is_err());
    }

    /// `cart` captured in two widths, one of which failed; `paid` not reached
    fn gallery(picture: &[u8]) -> BTreeMap<String, Gallery> {
        let of = serde_json::json!({
            "matrix": { "themes": [{ "name": "dark" }], "widths": [390, 1280], "fullPage": true },
            "states": [
                { "state": "cart", "status": "captured", "findings": [{ "rule": "x" }], "captures": [
                    { "theme": "dark", "width": 390, "picture": sha256(picture) },
                    { "theme": "dark", "width": 1280, "error": "too large" }
                ] },
                { "state": "paid", "status": "not reached", "captures": [], "findings": [] },
                { "state": "late", "status": "differs", "findings": [], "captures": [
                    { "theme": "dark", "width": 390, "picture": sha256(picture) }
                ] }
            ]
        });
        BTreeMap::from([("bind/pay.binding.yaml".to_string(), serde_json::from_value(of).unwrap())])
    }

    #[test]
    fn an_update_writes_what_was_captured_and_takes_away_what_is_gone() {
        let (f, bindings) = checkout("");
        let b = Baselines::of(&f.path("repo"), &bindings).unwrap();
        let out = Out::of_checkout(&f.path("repo"));
        for name in [
            "cart/dark-390.png",
            "cart/dark-1280.png",
            "cart/light-390.png",
            "cart/notes.png",
            "paid/dark-390.png",
            "late/dark-390.png",
            "old/dark-390.png",
        ] {
            write(&f, &format!("repo/bind/gallery/shop.pay/{name}"), &png("before"));
        }
        let now = png("now");
        // not the capture that was taken: nothing is touched
        write(&f, "repo/.delurio/gallery/shop.pay/captures/cart/dark-390.png", &png("else"));
        assert!(b.update(&out, &names(), &gallery(&now)).is_err());
        assert_eq!(files(&f.path("repo/bind/gallery")).len(), 7);
        write(&f, "repo/.delurio/gallery/shop.pay/captures/cart/dark-390.png", &now);
        let changed = b.update(&out, &names(), &gallery(&now)).unwrap();
        let at = |n: &str| format!("bind/gallery/shop.pay/{n}");
        assert_eq!(changed.wrote, [at("cart/dark-390.png")]);
        assert_eq!(changed.took, [at("cart/light-390.png"), at("old/dark-390.png")]);
        assert_eq!(
            files(&f.path("repo/bind/gallery/shop.pay")),
            ["cart/dark-1280.png", "cart/dark-390.png", "cart/notes.png", "late/dark-390.png", "paid/dark-390.png"]
        );
        assert!(!f.path("repo/bind/gallery/shop.pay/old").exists());
        let of = |n: &str| std::fs::read(f.path("repo/bind/gallery/shop.pay").join(n)).unwrap();
        assert_eq!((of("cart/dark-390.png"), of("late/dark-390.png")), (now.clone(), png("before")));
        // the same again changes nothing
        let again = b.update(&out, &names(), &gallery(&now)).unwrap();
        assert_eq!(again.lines(), "the baselines were already these captures\n");
    }

    #[test]
    fn the_last_gallery_goes_and_nothing_else() {
        let f = Folder::with(&[]);
        for name in [
            "captures/cart/dark-390.png",
            "captures/cart/dark-390.thumb.png",
            "captures/cart/dark-390.diff.png",
            "captures/cart/mine.png",
            "captures/top.txt",
            "index.html",
            "replay.md",
        ] {
            f.write(&format!("out/shop.pay/{name}"), "x");
        }
        let out = Out::at_folder(&f.path("out")).unwrap();
        out.clear("shop.pay").unwrap();
        out.clear("shop.new").unwrap();
        assert_eq!(
            files(&f.path("out")),
            ["shop.pay/captures/cart/mine.png", "shop.pay/captures/top.txt", "shop.pay/replay.md"]
        );
        let reports = BTreeMap::from([("gallery.md".to_string(), "# g".to_string()), ("../evil".into(), "x".into())]);
        assert_eq!(out.reports("shop.new", &reports).unwrap(), f.path("out/shop.new/index.html"));
        assert_eq!(files(&f.path("out/shop.new")), ["gallery.md"]);
        assert_eq!(gallery(b"").values().next().unwrap().counted(), "3 states, 2 captures, 1 WCAG finding");
    }
}
