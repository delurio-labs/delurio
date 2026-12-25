//! On how many days the person saved something with the app. The count is for them: it is kept in one file on this
//! computer, holds no more than the number and the last such day, and is sent nowhere.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::save;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    version: u32,
    days_with_a_save: u32,
    last_day: String,
}

/// The form of the file. One that says a later one is left alone.
const VERSION: u32 = 1;

/// The file that keeps the count. A clone is the same file.
#[derive(Clone, Debug)]
pub struct SaveDays {
    path: PathBuf,
    /// The last day counted, so that a day's other saves touch no disk.
    last: Arc<Mutex<Option<String>>>,
}

impl SaveDays {
    /// The count in the file at `path`, which need not be there.
    #[must_use]
    pub fn at(path: PathBuf) -> Self {
        Self { path, last: Arc::default() }
    }

    /// Counts `today`, written as the calendar has it (`2026-12-25`), unless it is counted already. Gives the count.
    ///
    /// # Errors
    ///
    /// The system's error when the file cannot be read or written, and [`Unsupported`](io::ErrorKind::Unsupported) when
    /// a later version of the app wrote it.
    pub fn count(&self, today: &str) -> io::Result<Option<u32>> {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if last.as_deref() == Some(today) {
            return Ok(None);
        }
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        // one that is broken counts from the start
        let mut kept: Kept = serde_json::from_slice(&bytes).unwrap_or_default();
        if kept.version > VERSION {
            return Err(io::ErrorKind::Unsupported.into());
        }
        if kept.last_day != today {
            kept = Kept {
                version: VERSION,
                days_with_a_save: kept.days_with_a_save.saturating_add(1),
                last_day: today.to_owned(),
            };
            save::create_private(self.path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
            save::put(&self.path, &serde_json::to_vec(&kept)?)?;
        }
        *last = Some(today.to_owned());
        Ok(Some(kept.days_with_a_save))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_is_counted_once_and_across_runs() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("delurio/usage.json");
        let days = SaveDays::at(path.clone());
        assert_eq!(days.count("2026-12-25")?, Some(1));
        assert_eq!(days.count("2026-12-25")?, None);
        // the app started again
        let days = SaveDays::at(path.clone());
        assert_eq!(days.count("2026-12-25")?, Some(1));
        assert_eq!(days.count("2026-12-26")?, Some(2));
        let kept = fs::read_to_string(&path)?;
        assert_eq!(kept, r#"{"version":1,"days_with_a_save":2,"last_day":"2026-12-26"}"#);

        fs::write(&path, r#"{"version":2,"days_with_a_save":9,"last_day":""}"#)?;
        let later = SaveDays::at(path).count("2026-12-27").map_err(|error| error.kind());
        assert_eq!(later, Err(io::ErrorKind::Unsupported));
        Ok(())
    }
}
