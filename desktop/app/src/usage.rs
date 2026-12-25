//! The count of days with a save, kept for the person on this computer alone ([`SaveDays`]).

use std::path::PathBuf;

use delurio_desktop_source::SaveDays;
use gpui_kit::{App, AppContext as _, Global};
use jiff::{Timestamp, tz::TimeZone};

use crate::instance;

struct Days(SaveDays);

impl Global for Days {}

/// Where this person's count is, by the environment.
#[must_use]
pub fn place() -> Option<PathBuf> {
    instance::state_folder().map(|folder| folder.join("usage.json"))
}

/// Counts in this file from now on. Without it nothing is counted.
pub fn keep_in(path: PathBuf, cx: &mut App) {
    cx.set_global(Days(SaveDays::at(path)));
}

/// Counts today: a file was saved.
pub(crate) fn saved(cx: &App) {
    let Some(Days(days)) = cx.try_global::<Days>() else { return };
    let (days, today) =
        (days.clone(), Timestamp::now().to_zoned_datetime(TimeZone::system()).strftime("%Y-%m-%d").to_string());
    cx.background_spawn(async move {
        if let Err(error) = days.count(&today) {
            log::warn!("the day was not counted: {error}");
        }
    })
    .detach();
}
