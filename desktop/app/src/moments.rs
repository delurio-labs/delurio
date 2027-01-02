//! When something was, as the person's own clock and language have it.

use std::time::SystemTime;

use gpui_kit::SharedString;
use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};

use crate::words::words;

/// The day and the time.
pub(crate) fn at(moment: SystemTime) -> SharedString {
    full(&here(moment))
}

/// The same, for the middle of a sentence; of today the time alone is told.
pub(crate) fn within_a_sentence(moment: SystemTime) -> SharedString {
    let at = here(moment);
    if at.date() == ZonedDateTime::now().date() { words!("Date.today", time = at.strftime("%H:%M")) } else { full(&at) }
}

/// The time alone.
pub(crate) fn time(moment: SystemTime) -> SharedString {
    here(moment).strftime("%H:%M").to_string().into()
}

fn here(moment: SystemTime) -> ZonedDateTime {
    Timestamp::try_from(moment).unwrap_or_default().to_zoned_datetime(TimeZone::system())
}

fn full(at: &ZonedDateTime) -> SharedString {
    let time = at.strftime("%H:%M");
    words!("Date.at", month = at.month(), day = at.day(), year = at.year(), time = time)
}
