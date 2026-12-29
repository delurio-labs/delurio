//! Fetches a release of delurio into the user's cache, where every folder that pins it shares it. What came is kept, and
//! so can run, only once it matches the release's `SHA256SUMS` and, after the last release with none, is attested as
//! delurio's own. This is the one part of the app that opens a connection.
#![expect(clippy::disallowed_types, reason = "the one part of the app that opens a connection: see clippy.toml")]

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Read, Write as _};
use std::net::ToSocketAddrs as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use delurio_attest::NotAttested;
use delurio_core::config;
use delurio_core::release::{self, ATTESTATION, EXE, RELEASES, SUMS};
use sha2::{Digest as _, Sha256};
use ureq::Agent;
use ureq::http::Uri;
use ureq::tls::{RootCerts, TlsConfig};

/// The largest binary taken. A release's is about 13 MB.
const LARGEST: u64 = 256 * 1024 * 1024;

/// The largest list of checksums taken. A release's is under 1 KB.
const LARGEST_SUMS: u64 = 64 * 1024;

/// The largest attestation taken. A release's is about 11 KB.
const LARGEST_ATTESTATION: u64 = 1024 * 1024;

/// How long a server may take to be reached, to answer, and to go on with what it sends.
const PATIENCE: Duration = Duration::from_secs(20);

/// How long one file may take in all.
const LONGEST: Duration = Duration::from_mins(15);

/// Why a release could not be fetched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotFetched {
    /// This computer is offline.
    Offline,
    /// The download failed: what gives the releases does not answer, or not all of it came.
    Failed,
    /// What came is not what was released.
    NotVerified,
    /// Nothing shows that what came is delurio's own release: its attestation is missing, or is not of it.
    NotAttested,
    /// There is no such release.
    Unreleased,
}

/// Where the releases come from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Origin {
    /// delurio's own, on GitHub.
    #[default]
    GitHub,
    /// A mirror at this HTTPS address.
    Web(String),
    /// A mirror in this folder.
    Folder(PathBuf),
}

impl Origin {
    /// The mirror at an HTTPS address or in a folder, by its whole path. None of anything else, and of an address that
    /// holds a password, which would be shown and kept in the settings.
    #[must_use]
    pub fn mirror(at: &str) -> Option<Self> {
        if Path::new(at).is_absolute() {
            return Some(Self::Folder(at.into()));
        }
        let address: Uri = at.parse().ok()?;
        let is_plain = address.query().is_none() && !address.authority()?.as_str().contains('@') && !at.contains('#');
        let is_safe = address.scheme_str() == Some("https") && address.host().is_some_and(|host| !host.is_empty());
        (is_safe && is_plain).then(|| Self::Web(at.to_owned()))
    }

    fn base(&self) -> &str {
        if let Self::Web(address) = self { address } else { RELEASES }
    }

    /// Whether its server's name is not found, as that of any other when there is no connection.
    fn is_out_of_reach(&self) -> bool {
        let address = self.base().parse::<Uri>().ok();
        let host = address.as_ref().and_then(Uri::host);
        host.is_some_and(|host| (host.trim_matches(['[', ']']), 443).to_socket_addrs().is_err())
    }
}

/// How long [`start_program`] waits for a program that is still open to be written.
const BUSY: Duration = Duration::from_secs(2);

/// Starts a program that may have been written a moment ago, as a release that was just fetched. A process this app
/// starts at that same moment, on another thread, holds the file open until it runs its own program, and until then the
/// system refuses to run it.
///
/// # Errors
///
/// The system's error when it does not start.
pub fn start_program(command: &mut Command) -> io::Result<Child> {
    let latest = Instant::now() + BUSY;
    loop {
        match command.spawn() {
            Err(error) if error.kind() == io::ErrorKind::ExecutableFileBusy && Instant::now() < latest => {
                thread::sleep(Duration::from_millis(5));
            }
            started => return started,
        }
    }
}

/// The binary of a release that is in the cache and may run: neither it nor a folder it is kept in, up to the cache's own,
/// is one that somebody else could have put there or can change. Elsewhere than on Unix only whether it is there is
/// looked at.
#[must_use]
pub fn kept(cache: &str, version: &str) -> Option<String> {
    let binary = release::kept(cache, version)?;
    let open =
        open_to_others(cache, version).or_else(|| is_open_to_others(Path::new(&binary)).then(|| (&binary).into()));
    if let Some(open) = &open {
        log::warn!("delurio {version} is not run from the cache: others can write {}", open.display());
    }
    open.is_none().then_some(binary)
}

/// The first of the folders a release is kept in, from the cache's own, that somebody else can put a file into.
fn open_to_others(cache: &str, version: &str) -> Option<PathBuf> {
    let folder = PathBuf::from(release::release_dir(cache, version));
    let folders = [Some(Path::new(cache)), folder.parent(), Some(&folder)];
    folders.into_iter().flatten().find(|folder| is_open_to_others(folder)).map(Path::to_owned)
}

/// Whether somebody else than the person and root owns the file or folder, or can write it. One that is not there is not.
#[cfg(unix)]
fn is_open_to_others(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    let Ok(metadata) = fs::metadata(path) else { return false };
    let me = rustix::process::geteuid().as_raw();
    let (owner, group, mode) = (metadata.uid(), metadata.gid(), metadata.mode());
    // in a folder like /tmp nobody moves what is another's
    let is_sticky = metadata.is_dir() && mode & 0o1000 != 0;
    // many systems give each person a group of their own, of the same number, that writes what they write
    let is_written = mode & 0o002 != 0 || (mode & 0o020 != 0 && group != me);
    ![me, 0].contains(&owner) || (is_written && !is_sticky)
}

#[cfg(not(unix))]
fn is_open_to_others(_: &Path) -> bool {
    false
}

/// Why it did not come, for the log.
#[derive(Debug, thiserror::Error)]
enum Problem {
    #[error("no such release")]
    Unreleased,
    #[error("the server answers {0}")]
    Status(u16),
    #[error("{0}")]
    Web(#[from] ureq::Error),
    #[error("{0}")]
    File(#[from] io::Error),
    #[error("others can write {}, where it would be kept", .0.display())]
    Shared(PathBuf),
    #[error("it has no binary for this platform")]
    NoBinary,
    #[error("a file of it is larger than any release's")]
    TooLarge,
    #[error("its binary is not the one its checksum is of")]
    NotVerified,
    #[error("it has no attestation")]
    NoAttestation,
    #[error("its binary is not attested as this release: {0}")]
    NotAttested(#[from] NotAttested),
}

impl Problem {
    fn reason(&self, origin: &Origin) -> NotFetched {
        use io::ErrorKind::{HostUnreachable, NetworkDown, NetworkUnreachable};
        let is_offline = match self {
            Self::Unreleased => return NotFetched::Unreleased,
            Self::NotVerified => return NotFetched::NotVerified,
            Self::NoAttestation | Self::NotAttested(_) => return NotFetched::NotAttested,
            Self::Web(ureq::Error::Io(error)) => {
                matches!(error.kind(), NetworkDown | NetworkUnreachable | HostUnreachable) || origin.is_out_of_reach()
            }
            Self::Web(ureq::Error::HostNotFound | ureq::Error::ConnectionFailed | ureq::Error::Timeout(_)) => {
                origin.is_out_of_reach()
            }
            _ => false,
        };
        if is_offline { NotFetched::Offline } else { NotFetched::Failed }
    }
}

/// What came of a fetch, once it did.
type Came = Arc<OnceLock<Result<(), NotFetched>>>;

/// Fetches releases into a cache.
#[derive(Debug)]
pub struct Releases {
    cache: String,
    agent: Agent,
    /// Where this app's own releases are.
    github: String,
    /// Whether the release of a version must have an attestation.
    is_attested: fn(&str) -> bool,
    under_way: Mutex<HashMap<(String, Origin), Came>>,
}

impl Releases {
    /// Fetches into this cache, as [`release::cache_root`] names it.
    #[must_use]
    pub fn new(cache: String) -> Self {
        Self::from(RELEASES.to_owned(), true, cache)
    }

    fn from(github: String, https_only: bool, cache: String) -> Self {
        let tls = TlsConfig::builder()
            .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let agent = Agent::config_builder()
            .tls_config(tls)
            .https_only(https_only)
            .http_status_as_error(false)
            .timeout_global(Some(LONGEST))
            .timeout_resolve(Some(PATIENCE))
            .timeout_connect(Some(PATIENCE))
            .timeout_recv_response(Some(PATIENCE))
            .timeout_per_read(Some(PATIENCE))
            .user_agent(concat!("delurio-desktop/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        Self { cache, agent, github, is_attested: release::is_attested, under_way: Mutex::default() }
    }

    /// Has the release of this version in the cache, and waits until it is. Asked for by several at once it is fetched
    /// once, and each is told what came of it.
    ///
    /// # Errors
    ///
    /// Why it cannot be had. Nothing of it is then in the cache.
    pub fn fetch(&self, version: &str, origin: &Origin) -> Result<(), NotFetched> {
        let asked = (version.to_owned(), origin.clone());
        let one = Arc::clone(self.under_way().entry(asked.clone()).or_default());
        let came = *one.get_or_init(|| {
            self.bring(version, origin).map_err(|problem| {
                log::warn!("delurio {version} was not fetched: {problem}");
                problem.reason(origin)
            })
        });
        let mut under_way = self.under_way();
        // a later one may be under way by now
        if under_way.get(&asked).is_some_and(|now| Arc::ptr_eq(now, &one)) {
            under_way.remove(&asked);
        }
        came
    }

    fn under_way(&self) -> MutexGuard<'_, HashMap<(String, Origin), Came>> {
        self.under_way.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn bring(&self, version: &str, origin: &Origin) -> Result<(), Problem> {
        if !config::is_release(version) {
            return Err(Problem::Unreleased);
        }
        if let Some(folder) = open_to_others(&self.cache, version) {
            return Err(Problem::Shared(folder));
        }
        if kept(&self.cache, version).is_some() {
            return Ok(());
        }
        let asset = release::asset(version).ok_or(Problem::NoBinary)?;
        let sums = self.read(version, SUMS, origin, LARGEST_SUMS)?;
        let released = release::checksum_in(&sums, &asset).ok_or(Problem::NoBinary)?;
        // a later release without one is refused, or to leave it out would be a way round it
        let attestation = (self.is_attested)(version)
            .then(|| self.read(version, ATTESTATION, origin, LARGEST_ATTESTATION))
            .transpose()?;

        // not in the release's own folder before it is verified, and no program before then
        let folder = PathBuf::from(release::release_dir(&self.cache, version));
        let above = folder.parent().ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        fs::create_dir_all(above)?;
        let mut new = tempfile::Builder::new().prefix(".delurio-").suffix(EXE).tempfile_in(above)?;
        let mut digest = Sha256::new();
        copy(self.open(version, &asset, origin)?, LARGEST, |some| {
            digest.update(some);
            new.write_all(some)
        })?;
        let digest = digest.finalize();
        if hex(&digest) != released {
            return Err(Problem::NotVerified);
        }
        if let Some(attestation) = attestation {
            delurio_attest::verify(digest.into(), version, &attestation)?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            new.as_file().set_permissions(fs::Permissions::from_mode(0o755))?;
        }
        new.as_file().sync_all()?;
        fs::create_dir_all(&folder)?;
        // closed first: a file that is open to be written cannot run
        match new.into_temp_path().persist(release::binary_in(&folder.to_string_lossy())) {
            // the command line may have put it there meanwhile, and Windows keeps one that runs
            Err(_) if kept(&self.cache, version).is_some() => Ok(()),
            done => Ok(done.map_err(|error| error.error)?),
        }
    }

    /// The text of a small asset.
    fn read(&self, version: &str, asset: &str, origin: &Origin, most: u64) -> Result<String, Problem> {
        let mut text = Vec::new();
        copy(self.open(version, asset, origin)?, most, |some| {
            text.extend_from_slice(some);
            Ok(())
        })?;
        Ok(String::from_utf8_lossy(&text).into_owned())
    }

    fn open(&self, version: &str, asset: &str, origin: &Origin) -> Result<Box<dyn Read>, Problem> {
        let base = match origin {
            Origin::Folder(folder) => {
                return match fs::File::open(folder.join(format!("v{version}")).join(asset)) {
                    Err(error) if asset == ATTESTATION && error.kind() == io::ErrorKind::NotFound => {
                        Err(Problem::NoAttestation)
                    }
                    file => Ok(Box::new(file?)),
                };
            }
            Origin::Web(address) => address,
            Origin::GitHub => &self.github,
        };
        let answer = self.agent.get(release::asset_at(base, version, asset)).call()?;
        match answer.status().as_u16() {
            200 => Ok(Box::new(answer.into_body().into_reader())),
            // every release has its checksums; that a mirror has none says nothing of the release
            404 if *origin == Origin::GitHub && asset == SUMS => Err(Problem::Unreleased),
            404 if asset == ATTESTATION => Err(Problem::NoAttestation),
            status => Err(Problem::Status(status)),
        }
    }
}

/// A checksum as `sha256sum` writes it.
fn hex(digest: &[u8]) -> String {
    digest.iter().fold(String::new(), |mut hex, byte| {
        // writing to a string cannot fail
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

/// Hands on what is read, up to this many bytes.
fn copy(mut from: impl Read, most: u64, mut to: impl FnMut(&[u8]) -> io::Result<()>) -> Result<(), Problem> {
    let (mut some, mut all) = (vec![0; 64 * 1024], 0);
    loop {
        let read = match from.read(&mut some) {
            Ok(0) => return Ok(()),
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        };
        all += read as u64;
        if all > most {
            return Err(Problem::TooLarge);
        }
        to(&some[..read])?;
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead as _, BufReader};
    use std::net::TcpListener;
    use std::process::Stdio;
    use std::sync::Barrier;

    use super::*;

    const BINARY: &[u8] = b"#!/bin/sh\necho a release\n";

    fn asset() -> String {
        release::asset("0.28.0").expect("the tests run where releases do")
    }

    fn sums_of(binary: &[u8]) -> Vec<u8> {
        format!("{}  {}\n", hex(&Sha256::digest(binary)), asset()).into_bytes()
    }

    /// What a server gives for the end of an address, when it has something there: whole answers, as they are sent.
    type Pages = Vec<(String, Vec<u8>)>;

    fn page(name: &str, status: &str, body: &[u8]) -> (String, Vec<u8>) {
        let head = format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
        (name.to_owned(), [head.as_bytes(), body].concat())
    }

    fn release_of(binary: &[u8]) -> Pages {
        vec![page(SUMS, "200 OK", &sums_of(binary)), page(&asset(), "200 OK", binary)]
    }

    /// Whether a page is what this address asks for: one of 0.28.0, unless it names another version's folder.
    fn is_page(address: &str, name: &str) -> bool {
        address.ends_with(&if name.contains('/') { format!("/{name}") } else { format!("/v0.28.0/{name}") })
    }

    /// The index of the 0.29.0 image: the one small file that delurio's `release.yml` attested at a tag, and with that
    /// attestation, as GitHub gave it (`gh api repos/delurio-labs/delurio/attestations/sha256:<digest>`). It stands for
    /// a binary, which is attested the same way.
    const ATTESTED: &[u8] = include_bytes!("../../../crates/delurio-attest/tests/attested/v0.29.0-image.json");
    const ITS_ATTESTATION: &str =
        include_str!("../../../crates/delurio-attest/tests/attested/v0.29.0-image.sigstore.json");

    /// A release whose checksums are right, with this attestation, or none.
    fn attested_release(version: &str, binary: &[u8], attestation: Option<&str>) -> Pages {
        let asset = release::asset(version).expect("the tests run where releases do");
        let sums = format!("{}  {asset}\n", hex(&Sha256::digest(binary)));
        let mut pages = vec![
            page(&format!("v{version}/{SUMS}"), "200 OK", sums.as_bytes()),
            page(&format!("v{version}/{asset}"), "200 OK", binary),
        ];
        let name = format!("v{version}/{ATTESTATION}");
        pages.extend(attestation.map(|attestation| page(&name, "200 OK", attestation.as_bytes())));
        pages
    }

    /// A server of releases on this computer, which counts what it is asked for, and an empty cache.
    struct Server {
        releases: Releases,
        cache: tempfile::TempDir,
        asked: Arc<Mutex<Vec<String>>>,
    }

    fn server(pages: Pages) -> io::Result<Server> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let at = format!("http://{}", listener.local_addr()?);
        let asked = Arc::new(Mutex::new(Vec::new()));
        let told = Arc::clone(&asked);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream?;
                let mut lines = BufReader::new(stream.try_clone()?).lines();
                let first = lines.next().transpose()?.unwrap_or_default();
                // all of what is asked is read before the answer, or closing may cut that short
                while lines.next().transpose()?.is_some_and(|line| !line.is_empty()) {}
                let address = first.split(' ').nth(1).unwrap_or_default().to_owned();
                let page = pages.iter().find(|(name, _)| is_page(&address, name));
                let gone = self::page("", "404 Not Found", b"no").1;
                told.lock().expect("no test failed in it").push(address);
                stream.write_all(page.map_or(&gone, |(_, answer)| answer))?;
            }
            io::Result::Ok(())
        });
        let cache = tempfile::tempdir()?;
        let mut releases = Releases::from(at, false, cache.path().to_string_lossy().into_owned());
        // of those the tests serve, the two with a real attestation in tests/attested
        releases.is_attested = |version| ["0.29.0", "0.29.1"].contains(&version);
        Ok(Server { releases, cache, asked })
    }

    impl Server {
        fn fetch(&self) -> Result<(), NotFetched> {
            self.releases.fetch("0.28.0", &Origin::GitHub)
        }

        /// Every file in the cache.
        fn files(&self) -> Vec<PathBuf> {
            files_in(self.cache.path())
        }

        fn asked(&self) -> usize {
            self.asked.lock().expect("no test failed in it").len()
        }
    }

    fn files_in(folder: &Path) -> Vec<PathBuf> {
        let all = fs::read_dir(folder).expect("a folder").map(|entry| entry.expect("it is there").path());
        all.flat_map(|path| if path.is_dir() { files_in(&path) } else { vec![path] }).collect()
    }

    #[test]
    fn a_release_that_matches_its_sums_is_kept_to_run() -> io::Result<()> {
        let server = server(release_of(BINARY))?;
        assert_eq!(server.fetch(), Ok(()));
        let kept = release::kept(&server.releases.cache, "0.28.0").expect("it is kept");
        assert_eq!(fs::read(&kept)?, BINARY);
        assert_eq!(server.files(), [PathBuf::from(&kept)], "and nothing beside it");
        #[cfg(unix)]
        {
            let said =
                start_program(Command::new(kept).stdout(Stdio::piped()).stderr(Stdio::piped()))?.wait_with_output()?;
            assert_eq!(said.stdout, b"a release\n");
        }
        // it is not asked for again
        assert_eq!((server.fetch(), server.asked()), (Ok(()), 2));
        Ok(())
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_program_still_open_to_be_written_starts_once_it_is_closed() -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = tempfile::tempdir()?;
        let program = dir.path().join("program");
        fs::write(&program, BINARY)?;
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755))?;
        let open = fs::OpenOptions::new().append(true).open(&program)?;
        let refused = Command::new(&program).spawn().map_err(|error| error.kind());
        assert_eq!(refused.err(), Some(io::ErrorKind::ExecutableFileBusy));

        let closing = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            drop(open);
        });
        let said = start_program(Command::new(&program).stdout(Stdio::piped()))?.wait_with_output()?;
        assert_eq!(said.stdout, b"a release\n");
        closing.join().expect("it only closes the file");
        Ok(())
    }

    #[test]
    fn what_does_not_match_or_is_cut_short_is_not_kept() -> io::Result<()> {
        let sums = || page(SUMS, "200 OK", &sums_of(BINARY));
        let cut = |(name, mut answer): (String, Vec<u8>)| {
            answer.truncate(answer.len() - 5);
            (name, answer)
        };
        let endless = |body: &[u8]| (asset(), [b"HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n", body].concat());
        let other_sums = String::from_utf8(sums_of(BINARY)).expect("it is text").replace("0.28.0", "0.28.1");
        for (what, pages, reason) in [
            ("another binary", vec![sums(), page(&asset(), "200 OK", b"another")], NotFetched::NotVerified),
            ("cut short", vec![sums(), cut(page(&asset(), "200 OK", BINARY))], NotFetched::Failed),
            ("cut short, its length not said", vec![sums(), endless(&BINARY[..9])], NotFetched::NotVerified),
            ("sums cut short", vec![cut(sums()), page(&asset(), "200 OK", BINARY)], NotFetched::Failed),
            ("no such release", vec![], NotFetched::Unreleased),
            ("no binary", vec![sums()], NotFetched::Failed),
            ("none for this platform", vec![page(SUMS, "200 OK", other_sums.as_bytes())], NotFetched::Failed),
            ("sums without end", vec![page(SUMS, "200 OK", &vec![b'a'; 70_000])], NotFetched::Failed),
            ("a server in trouble", vec![page(SUMS, "503 Unavailable", b"later")], NotFetched::Failed),
        ] {
            let server = server(pages)?;
            assert_eq!(server.fetch(), Err(reason), "{what}");
            assert_eq!(server.files(), <[PathBuf; 0]>::default(), "{what}");
            // and it is asked for again
            let asked = server.asked();
            assert_eq!(server.fetch(), Err(reason), "{what}");
            assert!(server.asked() > asked, "{what}");
        }
        Ok(())
    }

    #[test]
    #[cfg(unix)]
    fn what_others_could_have_put_in_the_cache_does_not_run() -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt as _;
        let open = |path: &Path, mode| fs::set_permissions(path, fs::Permissions::from_mode(mode));

        let server = server(release_of(BINARY))?;
        assert_eq!(server.fetch(), Ok(()));
        let (cache, binary) = (server.releases.cache.clone(), server.files().remove(0));
        let is_kept = || kept(&cache, "0.28.0").is_some();
        assert!(is_kept());
        // a program that others can change is fetched again
        fs::write(&binary, "theirs")?;
        open(&binary, 0o777)?;
        assert!(!is_kept());
        assert_eq!(server.fetch(), Ok(()));
        assert!(is_kept() && fs::read(&binary)? == BINARY);
        // in a folder that others can write, nothing is fetched either
        let asked = server.asked();
        for folder in binary.ancestors().skip(1).take(3) {
            open(folder, 0o777)?;
            assert!(!is_kept(), "{}", folder.display());
            assert_eq!(server.fetch(), Err(NotFetched::Failed), "{}", folder.display());
            open(folder, 0o1777)?;
            assert!(is_kept(), "{}: they cannot move what is not theirs", folder.display());
            open(folder, 0o755)?;
        }
        assert_eq!(server.asked(), asked);
        assert!(is_kept());
        Ok(())
    }

    #[test]
    fn a_release_attested_as_delurio_s_own_is_kept() -> io::Result<()> {
        let server = server(attested_release("0.29.0", ATTESTED, Some(ITS_ATTESTATION)))?;
        assert_eq!(server.releases.fetch("0.29.0", &Origin::GitHub), Ok(()));
        let kept = release::kept(&server.releases.cache, "0.29.0").expect("it is kept");
        assert_eq!((fs::read(kept)?, server.asked()), (ATTESTED.to_vec(), 3));
        Ok(())
    }

    #[test]
    fn a_binary_with_a_right_sum_and_no_right_attestation_is_not_kept() -> io::Result<()> {
        for (what, version, binary, attestation) in [
            ("none", "0.29.0", ATTESTED, None),
            ("no attestation at all", "0.29.0", ATTESTED, Some("{}")),
            ("that of another binary", "0.29.0", BINARY, Some(ITS_ATTESTATION)),
            ("that of another version", "0.29.1", ATTESTED, Some(ITS_ATTESTATION)),
        ] {
            let server = server(attested_release(version, binary, attestation))?;
            let fetched = server.releases.fetch(version, &Origin::GitHub);
            assert_eq!(fetched, Err(NotFetched::NotAttested), "{what}");
            assert_eq!(server.files(), <[PathBuf; 0]>::default(), "{what}");
        }
        Ok(())
    }

    #[test]
    fn a_folder_without_the_attestation_is_no_way_round_it() -> io::Result<()> {
        let (mirror, cache) = (tempfile::tempdir()?, tempfile::tempdir()?);
        let releases = Releases::new(cache.path().to_string_lossy().into_owned());
        let from = Origin::Folder(mirror.path().to_owned());
        let asset = release::asset("0.30.0").expect("the tests run where releases do");
        let folder = mirror.path().join("v0.30.0");
        fs::create_dir(&folder)?;
        fs::write(folder.join(SUMS), format!("{}  {asset}\n", hex(&Sha256::digest(BINARY))))?;
        fs::write(folder.join(asset), BINARY)?;
        assert_eq!(releases.fetch("0.30.0", &from), Err(NotFetched::NotAttested));
        assert_eq!(files_in(cache.path()), <[PathBuf; 0]>::default());
        Ok(())
    }

    #[test]
    fn several_that_need_it_at_once_have_it_fetched_once() -> io::Result<()> {
        let server = server(release_of(BINARY))?;
        let start = Barrier::new(8);
        thread::scope(|scope| {
            let fetch = || {
                start.wait();
                server.fetch()
            };
            let all: Vec<_> = (0..8).map(|_| scope.spawn(fetch)).collect();
            for one in all {
                assert_eq!(one.join().expect("it does not panic"), Ok(()));
            }
        });
        assert_eq!(server.asked(), 2, "its sums and its binary");
        Ok(())
    }

    #[test]
    fn a_folder_can_be_the_mirror() -> io::Result<()> {
        let (mirror, cache) = (tempfile::tempdir()?, tempfile::tempdir()?);
        let releases = Releases::new(cache.path().to_string_lossy().into_owned());
        let from = Origin::mirror(&mirror.path().to_string_lossy()).expect("a whole path");
        let folder = mirror.path().join("v0.28.0");
        fs::create_dir(&folder)?;
        assert_eq!(releases.fetch("0.28.0", &from), Err(NotFetched::Failed), "that it has none says no more");
        fs::write(folder.join(SUMS), sums_of(BINARY))?;
        fs::write(folder.join(asset()), b"another")?;
        assert_eq!(releases.fetch("0.28.0", &from), Err(NotFetched::NotVerified));
        fs::write(folder.join(asset()), BINARY)?;
        assert_eq!(releases.fetch("0.28.0", &from), Ok(()));
        assert_eq!(fs::read(release::kept(&releases.cache, "0.28.0").expect("it is kept"))?, BINARY);
        Ok(())
    }

    #[test]
    fn a_server_whose_name_is_not_found_is_out_of_reach() -> io::Result<()> {
        let cache = tempfile::tempdir()?;
        let releases = Releases::new(cache.path().to_string_lossy().into_owned());
        // a name that is never given to anyone (RFC 6761)
        let nowhere = Origin::mirror("https://releases.invalid/delurio").expect("an address");
        assert_eq!(releases.fetch("0.28.0", &nowhere), Err(NotFetched::Offline));
        Ok(())
    }

    #[test]
    fn no_plain_connection_is_opened_and_no_name_leaves_the_cache() -> io::Result<()> {
        let server = server(release_of(BINARY))?;
        let releases = Releases::from(server.releases.github.clone(), true, server.releases.cache.clone());
        assert_eq!(releases.fetch("0.28.0", &Origin::GitHub), Err(NotFetched::Failed));
        assert_eq!(server.releases.fetch("../0.28.0", &Origin::GitHub), Err(NotFetched::Unreleased));
        assert_eq!(server.asked(), 0);
        Ok(())
    }

    #[test]
    fn a_mirror_is_an_https_address_or_a_whole_path() {
        let web = |at: &str| Some(Origin::Web(at.to_owned()));
        for at in ["https://mirror.example/delurio/", "https://mirror.example:8443", "https://[::1]/a"] {
            assert_eq!(Origin::mirror(at), web(at));
        }
        for at in [
            "",
            "mirror",
            "./mirror",
            "http://mirror.example",
            "https://",
            "https://me:secret@mirror.example",
            "https://mirror.example/?key=1",
            "https://mirror.example/#a",
            "file:///mirror",
            "ftp://mirror.example",
        ] {
            assert_eq!(Origin::mirror(at), None, "{at}");
        }
    }

    #[test]
    #[ignore = "fetches a release from GitHub; run: cargo test -p delurio-desktop-source a_real_release -- --ignored"]
    fn a_real_release_comes_from_github() -> io::Result<()> {
        let cache = tempfile::tempdir()?;
        let releases = Releases::new(cache.path().to_string_lossy().into_owned());
        assert_eq!(releases.fetch("0.28.0", &Origin::GitHub), Ok(()));
        let kept = release::kept(&releases.cache, "0.28.0").expect("it is kept");
        // the first with a language server says so among its commands
        let said =
            start_program(Command::new(kept).stdout(Stdio::piped()).stderr(Stdio::piped()))?.wait_with_output()?;
        assert!(String::from_utf8_lossy(&said.stderr).contains("delurio lsp"), "{said:?}");
        assert_eq!(releases.fetch("0.99.0", &Origin::GitHub), Err(NotFetched::Unreleased));
        Ok(())
    }
}
