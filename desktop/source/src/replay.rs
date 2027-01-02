//! A flow replayed on this computer (F(desktop.replay.here)): what the replay would do, read as data ([`Plan`]), what the
//! person agreed to ([`Agreed`]), the pinned release's own program ([`Program`]), and what it found ([`Found`]).

mod agreed;
mod found;
mod program;

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use delurio_core::binding::{self, Does, Read};
use delurio_core::{config, sources, yaml};
use ureq::http::Uri;

use crate::{Pin, Place};

pub use agreed::{Agreed, AgreedFile, project_in};
pub use found::{Differs, Found, NotMade, StepResult};
pub use program::{Ended, Program, release};

/// The first release that replays on this computer.
pub const SINCE: (u64, u64, u64) = (0, 32, 0);

/// Something a replay does on this computer. It is told whole, and agreed to as it is told.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Act {
    /// Runs this command, as a shell would be given it: with the folder it runs in, where that is another.
    Runs(String),
    /// The browser opens this address.
    Reaches(String),
    /// Reads this from the computer and gives it to the app: a name, and the file that has it.
    Reads(String),
}

/// What a replay of a flow would do, as the files on disk have it. Nothing of them has run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The flow's id.
    pub flow: String,
    /// The folder the replay runs in, every link followed: that of the nearest `delurio.yaml`, or else the checkout's.
    pub folder: PathBuf,
    /// The release that folder pins.
    pub pin: Pin,
    /// Everything it may do on this computer. Empty when the flow has no binding.
    pub acts: BTreeSet<Act>,
    /// The names its reports go by. None when the flow has no binding.
    pub reports: BTreeSet<String>,
    /// The texts it was read from, by their whole paths: the flow's own, its screens', its catalogs' and its bindings'.
    pub texts: BTreeSet<(PathBuf, String)>,
}

/// Why it cannot be told what a replay would do.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct NotRead(pub String);

impl Plan {
    /// Reads what a replay of the flow in this file would do, by the file's path from the folder.
    ///
    /// # Errors
    ///
    /// [`NotRead`] when a file it rests on cannot be read: what it would do is then not known.
    pub fn read(place: &Place, file: &str) -> Result<Self, NotRead> {
        // the files may be anyone's, and nested as deep as they like
        yaml::with_stack(|| Self::read_here(place, file))
    }

    fn read_here(place: &Place, file: &str) -> Result<Self, NotRead> {
        let not_read = |path: &Path, error: &io::Error| NotRead(format!("{}: {error}", path.display()));
        let file = place.path().join(file);
        let file = fs::canonicalize(&file).map_err(|error| not_read(&file, &error))?;
        let at = file.parent().unwrap_or(&file).to_owned();
        let checkout = at.ancestors().find(|folder| folder.join(".git").exists()).unwrap_or(&place.real).to_owned();
        let config = match config::find(&utf8(&at)?) {
            Some(file) => Some(config::read(&file).map_err(|error| NotRead(format!("{file}: {}", error.message)))?),
            None => None,
        };
        let (folder, graphs, pin) = if let Some(config) = config {
            let graphs = config.graph_folders().iter().map(PathBuf::from).collect();
            (PathBuf::from(&config.dir), graphs, Pin::Version(config.version))
        } else {
            let graphs = vec![checkout.join(config::DEFAULT_GRAPHS)];
            (checkout.clone(), graphs, Pin::None)
        };
        let folder = fs::canonicalize(&folder).map_err(|error| not_read(&folder, &error))?;
        let mut plan = Self {
            flow: String::new(),
            folder,
            pin,
            acts: BTreeSet::new(),
            reports: BTreeSet::new(),
            texts: BTreeSet::new(),
        };
        let graphs: Vec<PathBuf> = graphs.iter().filter_map(|folder: &PathBuf| fs::canonicalize(folder).ok()).collect();
        let at_flow = binding::flows_in(&graphs, &plan.folder).map_err(NotRead)?;
        // one outside those folders is not replayed, nor one whose name another has too: that one would be walked. A name
        // that is a flag would be taken for it.
        let Some((flow, _)) = at_flow.iter().find(|(flow, folder)| **folder == at && !flow.starts_with('-')) else {
            return Ok(plan);
        };
        plan.flow.clone_from(flow);
        let mut chosen = binding::bindings_in(&graphs, &at_flow, std::slice::from_ref(flow)).map_err(NotRead)?;
        binding::only_walked(&mut chosen);
        plan.reports = binding::report_names(&chosen).into_values().collect();
        if chosen.is_empty() {
            return Ok(plan);
        }
        let does = binding::does(chosen.values()).map_err(|error| NotRead(error.0))?;
        plan.acts = acts(&does, &plan.folder);
        let catalogs = fs::read_dir(at.join("catalog")).into_iter().flatten().flatten().map(|entry| entry.path());
        let own = [at.join("flow.yaml"), at.join("ui.yaml")].into_iter().chain(catalogs);
        for path in own.filter(|path| path.is_file()).chain(does.files) {
            let text = text_of(&path).map_err(|error| not_read(&path, &error))?;
            plan.texts.insert((path, text));
        }
        Ok(plan)
    }

    /// Whether the flow can be walked: something binds it to the app.
    #[must_use]
    pub fn is_bound(&self) -> bool {
        !self.reports.is_empty()
    }

    /// Whether the texts are those it was read from, as `now` gives each: what an editor holds of it, or none to have it
    /// read from the disk.
    pub fn is_of_now(&self, now: impl Fn(&Path) -> Option<String>) -> bool {
        self.texts.iter().all(|(path, text)| match now(path) {
            Some(held) => held == *text,
            None => text_of(path).is_ok_and(|on_disk| on_disk == *text),
        })
    }

    /// Where its reports are written.
    fn reports_in(&self) -> PathBuf {
        let root = self.folder.ancestors().find(|folder| folder.join(".git").exists()).unwrap_or(&self.folder);
        root.join(".delurio/replay")
    }
}

/// A file's text, as the bindings' own reader has it: never a pipe or a device, and nothing too large.
fn text_of(path: &Path) -> io::Result<String> {
    sources::read_to_string(path.to_str().ok_or(io::ErrorKind::InvalidFilename)?)
}

fn utf8(path: &Path) -> Result<String, NotRead> {
    path.to_str().map(str::to_owned).ok_or_else(|| NotRead(format!("{} is not valid Unicode", path.display())))
}

/// What a binding does, each in the words it is told with.
fn acts(does: &Does, folder: &Path) -> BTreeSet<Act> {
    let runs = does.runs.iter().map(|command| {
        let mut words: Vec<String> = command.argv.iter().map(|word| quoted(word)).collect();
        // a program of the binding's own is named from where it runs
        if let Some(own) = Path::new(&command.argv[0]).strip_prefix(&command.root).ok().and_then(Path::to_str) {
            words[0] = quoted(&format!("./{own}"));
        }
        let line = words.join(" ");
        let at = named(&command.root, folder);
        Act::Runs(if at.is_empty() { line } else { format!("cd {} && {line}", quoted(&at)) })
    });
    let reads = does.reads.iter().map(|read| match read {
        Read::Environment(name) => Act::Reads(format!("${name}")),
        Read::Value { file, name } => Act::Reads(format!("{name} ({})", named(file, folder))),
        Read::File(file) => Act::Reads(named(file, folder)),
    });
    runs.chain(does.reaches.iter().map(|url| Act::Reaches(address(url)))).chain(reads).collect()
}

/// A path from the folder, or whole when it is not in it.
fn named(path: &Path, folder: &Path) -> String {
    path.strip_prefix(folder).unwrap_or(path).to_string_lossy().into_owned()
}

/// A word as a shell takes it for one.
fn quoted(word: &str) -> String {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "_@%+=:,./{}-".contains(c);
    if !word.is_empty() && word.chars().all(is_plain) {
        return word.to_owned();
    }
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// The host and the port of an address, as a replay lets the browser reach them. One that could be read in more than one
/// way is told as it is written.
fn address(url: &str) -> String {
    let parsed = url.parse::<Uri>().ok();
    let host = parsed.as_ref().and_then(|uri| {
        let authority = uri.authority().filter(|authority| !authority.as_str().contains('@'))?;
        let port = match (authority.port_u16(), uri.scheme_str()) {
            (Some(port), Some("http" | "https")) => port,
            (None, Some("http")) => 80,
            (None, Some("https")) => 443,
            _ => return None,
        };
        Some(format!("{}:{port}", authority.host().to_lowercase()))
    });
    host.unwrap_or_else(|| url.to_owned())
}

#[cfg(all(test, unix))]
pub(crate) mod tests {
    use super::*;

    pub(crate) const FLOW: &str = "schema: delurio-graph/0\nkind: flow\nid: shop.pay\ntitle: Pay\n";
    const BINDING: &str = "kind: binding
flow: shop.pay
root: ../..
apps: { web: 'http://localhost:5173' }
data: { shop: { dotenv: .env } }
states:
  idle: { before: [{ run: [node, seed.mjs, --basket, '2'] }, { fill: '{shop.PASSWORD} {env.TOKEN}' }] }
";

    /// A checkout with a flow and its binding, in a folder that goes with it.
    pub(crate) fn shop(binding: &str) -> Result<(tempfile::TempDir, Place), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        fs::create_dir_all(dir.path().join("graphs/pay"))?;
        fs::create_dir(dir.path().join(".git"))?;
        fs::write(dir.path().join("graphs/pay/flow.yaml"), FLOW)?;
        if !binding.is_empty() {
            fs::write(dir.path().join("graphs/pay/binding.yaml"), binding)?;
        }
        let place = Place::of(dir.path())?;
        Ok((dir, place))
    }

    const FILE: &str = "graphs/pay/flow.yaml";

    #[test]
    fn everything_a_replay_does_is_told_whole() -> Result<(), Box<dyn std::error::Error>> {
        let (_dir, place) = shop(BINDING)?;
        let plan = Plan::read(&place, FILE)?;
        assert_eq!((plan.flow.as_str(), &plan.folder, &plan.pin), ("shop.pay", &place.real, &Pin::None));
        let acts = [
            Act::Runs("node seed.mjs --basket 2".into()),
            Act::Reaches("localhost:5173".into()),
            Act::Reads("$TOKEN".into()),
            Act::Reads("PASSWORD (.env)".into()),
        ];
        assert_eq!(plan.acts, BTreeSet::from(acts));
        assert_eq!(plan.reports, BTreeSet::from(["shop.pay".to_owned()]));
        Ok(())
    }

    #[test]
    fn a_command_is_told_with_where_it_runs_and_each_word_apart() -> Result<(), Box<dyn std::error::Error>> {
        let binding = "kind: binding\nflow: shop.pay\nstates:\n  idle: { before: [{ run: [tools/a, 'b c', '', \"it's\", '; rm x'] }] }\n";
        let (_dir, place) = shop(binding)?;
        let plan = Plan::read(&place, FILE)?;
        let line = r"cd graphs/pay && ./tools/a 'b c' '' 'it'\''s' '; rm x'";
        assert_eq!(plan.acts, BTreeSet::from([Act::Runs(line.into())]));
        Ok(())
    }

    #[test]
    fn an_address_is_told_as_the_browser_is_let_there() {
        for (written, told) in [
            ("http://localhost:5173/shop", "localhost:5173"),
            ("https://Shop.example", "shop.example:443"),
            ("http://[::1]/", "[::1]:80"),
            // not what it looks like
            ("https://shop.example@evil.example/", "https://shop.example@evil.example/"),
            ("file:///etc/passwd", "file:///etc/passwd"),
        ] {
            assert_eq!(address(written), told);
        }
    }

    #[test]
    fn a_flow_is_bound_only_by_a_binding_of_its_own() -> Result<(), Box<dyn std::error::Error>> {
        let (dir, place) = shop("")?;
        assert!(!Plan::read(&place, FILE)?.is_bound());
        // another flow of the same name would be the one that is walked
        fs::write(dir.path().join("graphs/pay/binding.yaml"), BINDING)?;
        assert!(Plan::read(&place, FILE)?.is_bound());
        fs::create_dir(dir.path().join("graphs/z"))?;
        fs::write(dir.path().join("graphs/z/flow.yaml"), FLOW)?;
        assert!(!Plan::read(&place, FILE)?.is_bound());
        fs::remove_dir_all(dir.path().join("graphs/z"))?;
        // and a name that is a flag would be taken for it
        fs::write(dir.path().join(FILE), FLOW.replace("shop.pay", "--pictures"))?;
        fs::write(dir.path().join("graphs/pay/binding.yaml"), BINDING.replace("shop.pay", "--pictures"))?;
        assert!(!Plan::read(&place, FILE)?.is_bound());
        Ok(())
    }

    #[test]
    fn what_cannot_be_read_is_no_plan() -> Result<(), Box<dyn std::error::Error>> {
        let (dir, place) = shop("kind: binding\nflow: shop.pay\nextends: gone.yaml\n")?;
        assert!(Plan::read(&place, FILE).is_err_and(|why| why.0.contains("gone.yaml cannot be read")));
        fs::write(dir.path().join("delurio.yaml"), "delurio: [")?;
        assert!(Plan::read(&place, FILE).is_err_and(|why| why.0.contains("delurio.yaml")));
        Ok(())
    }

    #[test]
    fn a_pipe_in_a_files_place_holds_up_nothing() -> Result<(), Box<dyn std::error::Error>> {
        let (dir, place) = shop("kind: binding\nflow: shop.pay\nextends: ./pipe\n")?;
        let pipe = |at: &str| std::process::Command::new("mkfifo").arg(dir.path().join(at)).status();
        assert!(pipe("graphs/pay/pipe")?.success());
        assert!(Plan::read(&place, FILE).is_err());

        fs::write(dir.path().join("graphs/pay/binding.yaml"), BINDING)?;
        let plan = Plan::read(&place, FILE)?;
        let before = plan.before();
        fs::create_dir_all(dir.path().join(".delurio/replay/shop.pay"))?;
        assert!(pipe(".delurio/replay/shop.pay/replay.json")?.success());
        assert!(plan.found(&before, &Ended::default()).steps.is_empty());
        Ok(())
    }

    #[test]
    fn a_file_nested_deep_ends_nothing() -> Result<(), Box<dyn std::error::Error>> {
        let (dir, place) = shop(BINDING)?;
        fs::write(dir.path().join("graphs/deep.yaml"), format!("a: {}{}", "[".repeat(950), "]".repeat(950)))?;
        // as on a thread of the app's on macOS, whose stack is small
        let small = std::thread::Builder::new().stack_size(512 * 1024);
        let read = small.spawn(move || Plan::read(&place, FILE))?;
        assert!(read.join().expect("it does not end the thread").is_ok());
        Ok(())
    }

    #[test]
    fn it_runs_where_the_release_is_pinned() -> Result<(), Box<dyn std::error::Error>> {
        let (dir, place) = shop("")?;
        let package = dir.path().join("packages/pay");
        fs::create_dir_all(package.join("flows"))?;
        fs::write(package.join("delurio.yaml"), "delurio: 0.32.0\ngraphs: [flows]\n")?;
        fs::write(package.join("flows/flow.yaml"), FLOW)?;
        fs::write(package.join("flows/binding.yaml"), BINDING)?;
        let plan = Plan::read(&place, "packages/pay/flows/flow.yaml")?;
        assert_eq!(
            (plan.folder.clone(), plan.pin.clone()),
            (fs::canonicalize(package)?, Pin::Version("0.32.0".into()))
        );
        assert!(plan.is_bound());
        assert_eq!(plan.reports_in(), fs::canonicalize(dir.path())?.join(".delurio/replay"));
        Ok(())
    }

    #[test]
    fn an_edit_to_what_it_rests_on_is_seen() -> Result<(), Box<dyn std::error::Error>> {
        let (dir, place) = shop(BINDING)?;
        let plan = Plan::read(&place, FILE)?;
        assert!(plan.is_of_now(|_| None));
        let edited = |path: &Path| path.ends_with("binding.yaml").then(|| format!("{BINDING}# more\n"));
        assert!(!plan.is_of_now(edited));
        fs::write(dir.path().join(FILE), format!("{FLOW}# more\n"))?;
        assert!(!plan.is_of_now(|_| None));
        Ok(())
    }
}
