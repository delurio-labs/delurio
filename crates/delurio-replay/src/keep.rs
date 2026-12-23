//! Where a sign-in is kept: the operating system's keychain, or where there is none a file only its person can read
//! (F(cli.login) `exchanging`). One sign-in for each panel. A token is never printed.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use keyring_core::{CredentialStore, Entry};
use serde::{Deserialize, Serialize};

const SERVICE: &str = "delurio";
const FILE: &str = "sign-in.json";

/// A sign-in as it is kept.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignIn {
    /// QAuth's realm that gave it
    pub issuer: String,
    /// the refresh token
    pub refresh_token: String,
}

impl std::fmt::Debug for SignIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignIn").field("issuer", &self.issuer).finish_non_exhaustive()
    }
}

/// Where one is kept, in words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// the system's keychain
    Keychain,
    /// a file, mode 0600
    File(PathBuf),
}

impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Keychain => f.write_str("this system's keychain"),
            Self::File(p) => write!(f, "{}, which only you can read", p.display()),
        }
    }
}

/// This machine's sign-ins.
pub struct Keep {
    folder: PathBuf,
    store: Option<Arc<CredentialStore>>,
}

/// the system's keychain, or None where it has none that answers
fn keychain() -> Option<Arc<CredentialStore>> {
    #[cfg(target_os = "linux")]
    {
        // with no session bus there is no Secret Service to ask
        std::env::var_os("DBUS_SESSION_BUS_ADDRESS")?;
        Some(zbus_secret_service_keyring_store::Store::new().ok()?)
    }
    #[cfg(target_os = "macos")]
    {
        Some(apple_native_keyring_store::keychain::Store::new().ok()?)
    }
    #[cfg(windows)]
    {
        Some(windows_native_keyring_store::Store::new().ok()?)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        None
    }
}

fn config_folder() -> PathBuf {
    let of = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
    let base = if cfg!(windows) { of("APPDATA") } else { of("XDG_CONFIG_HOME") };
    let base = base.or_else(|| Some(std::env::home_dir()?.join(".config"))).unwrap_or_else(std::env::temp_dir);
    base.join("delurio")
}

impl Keep {
    /// This person's, on this machine. `DELURIO_KEYCHAIN=off` keeps to the file.
    pub fn of_environment() -> Self {
        let off = std::env::var("DELURIO_KEYCHAIN").is_ok_and(|v| v == "off");
        Self { folder: config_folder(), store: if off { None } else { keychain() } }
    }

    #[cfg(test)]
    pub(crate) fn in_folder(folder: PathBuf) -> Self {
        Self { folder, store: None }
    }

    fn file(&self) -> PathBuf {
        self.folder.join(FILE)
    }

    fn entry(&self, panel: &str) -> Option<Entry> {
        Entry::new_in_store(self.store.as_ref()?, SERVICE, panel).ok()
    }

    fn all(&self) -> BTreeMap<String, SignIn> {
        std::fs::read(self.file()).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default()
    }

    fn folder_made(&self) -> std::io::Result<()> {
        let mut make = std::fs::DirBuilder::new();
        make.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        make.create(&self.folder)
    }

    fn write(&self, all: &BTreeMap<String, SignIn>) -> std::io::Result<()> {
        if all.is_empty() {
            return match std::fs::remove_file(self.file()) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        self.folder_made()?;
        // a whole new file put in the old one's place: it is never half written, nor readable for a moment
        let next = self.folder.join(format!("{FILE}.{}", std::process::id()));
        let _ = std::fs::remove_file(&next);
        let mut open = OpenOptions::new();
        open.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
        let mut file = open.open(&next)?;
        file.write_all(&serde_json::to_vec(all)?)?;
        file.sync_all()?;
        std::fs::rename(&next, self.file())
    }

    /// Held while a sign-in is read, spent and kept again: a refresh token is good once, and two commands that spend the
    /// same one would end the sign-in for both.
    ///
    /// # Errors
    /// When its folder cannot be written.
    pub fn lock(&self) -> std::io::Result<File> {
        self.folder_made()?;
        let file = OpenOptions::new().create(true).truncate(false).write(true).open(self.folder.join("lock"))?;
        file.lock()?;
        Ok(file)
    }

    /// The sign-in kept for a panel, if any.
    pub fn get(&self, panel: &str) -> Option<SignIn> {
        let kept = self.entry(panel).and_then(|e| e.get_password().ok());
        kept.and_then(|t| serde_json::from_str(&t).ok()).or_else(|| self.all().remove(panel))
    }

    /// Keeps a sign-in for a panel, in place of the one before.
    ///
    /// # Errors
    /// When neither the keychain nor the file takes it.
    pub fn put(&self, panel: &str, sign_in: &SignIn) -> std::io::Result<Place> {
        let text = serde_json::to_string(sign_in)?;
        let mut all = self.all();
        if self.entry(panel).is_some_and(|e| e.set_password(&text).is_ok()) {
            if all.remove(panel).is_some() {
                self.write(&all)?;
            }
            return Ok(Place::Keychain);
        }
        all.insert(panel.to_string(), sign_in.clone());
        self.write(&all)?;
        Ok(Place::File(self.file()))
    }

    /// Removes the sign-in kept for a panel, wherever it is.
    ///
    /// # Errors
    /// When it is still there afterwards.
    pub fn remove(&self, panel: &str) -> std::io::Result<()> {
        if let Some(entry) = self.entry(panel) {
            match entry.delete_credential() {
                Ok(()) | Err(keyring_core::Error::NoEntry) => {}
                Err(e) => return Err(std::io::Error::other(e.to_string())),
            }
        }
        let mut all = self.all();
        if all.remove(panel).is_some() { self.write(&all) } else { Ok(()) }
    }

    /// The folder its file is in.
    pub fn folder(&self) -> &Path {
        &self.folder
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::testing::Folder;

    #[test]
    fn a_sign_in_is_kept_for_each_panel_in_a_file_only_its_person_reads() {
        let f = Folder::with(&[]);
        let keep = Keep::in_folder(f.path("config/delurio"));
        let one = SignIn { issuer: "https://id.test".into(), refresh_token: "r1".into() };
        let two = SignIn { refresh_token: "r2".into(), ..one.clone() };
        assert_eq!(keep.get("https://a"), None);
        assert_eq!(keep.put("https://a", &one).unwrap(), Place::File(f.path("config/delurio/sign-in.json")));
        keep.put("https://b", &two).unwrap();
        assert_eq!((keep.get("https://a"), keep.get("https://b")), (Some(one.clone()), Some(two.clone())));
        let mode = |p: &str| f.path(p).metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!((mode("config/delurio/sign-in.json"), mode("config/delurio")), (0o600, 0o700));
        keep.remove("https://a").unwrap();
        assert_eq!((keep.get("https://a"), keep.get("https://b")), (None, Some(two)));
        keep.remove("https://b").unwrap();
        keep.remove("https://b").unwrap();
        assert!(!f.path("config/delurio/sign-in.json").exists());
        assert!(!format!("{one:?}").contains("r1"));
    }
}
