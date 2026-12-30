use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// How long an act is kept after it ended, and a reading after it was read (D:act-kept-90-days).
pub const KEPT_DAYS: u64 = 90;

const KEPT_MILLIS: u64 = KEPT_DAYS * 24 * 60 * 60 * 1000;

/// A moment, in milliseconds since the Unix epoch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Time(pub u64);

impl Time {
    /// The machine's clock now.
    #[must_use]
    pub fn now() -> Self {
        let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        Self(u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
    }

    /// when what is kept from this moment on is erased
    pub(crate) fn kept_until(self) -> Self {
        Self(self.0.saturating_add(KEPT_MILLIS))
    }
}
