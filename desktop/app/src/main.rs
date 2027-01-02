//! The desktop editor's binary: `delurio-desktop [folder]`. It opens the folder's window, or with no folder the start
//! window, and runs until that is closed; when the app runs already, it has that one do so, and ends.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::OnceLock;

use anyhow::Context as _;
use delurio_check::child::Program;
use delurio_core::release;
use delurio_desktop::instance::{self, Instance};
use delurio_desktop::{agents, crash, folders, journal, judges, language, logs, recents, replay, settings, usage};
use delurio_desktop_source::Releases;
use delurio_record::Record;

/// The hidden command a check runs as, in a process of its own: [`Program::this`].
const CHECK: &str = "__check";

fn main() -> ExitCode {
    if std::env::args_os().nth(1).is_some_and(|first| first == CHECK) {
        return u8::try_from(delurio_check::request::child_main()).map_or(ExitCode::FAILURE, ExitCode::from);
    }
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            say(&error);
            ExitCode::FAILURE
        }
    }
}

fn say(error: &anyhow::Error) {
    use std::io::Write as _;
    // with stderr closed there is nobody left to tell; the exit code still says it
    let _ = writeln!(std::io::stderr(), "delurio-desktop: {error:#}");
}

fn run() -> anyhow::Result<()> {
    // GPUI's `run` returns nothing, so why the window did not open is kept here until it ends
    static FAILED: OnceLock<anyhow::Error> = OnceLock::new();

    let folder = named_folder()?;
    let meeting = instance::meeting_place().context("this account has no home folder")?;
    let requests = match instance::claim(&meeting, folder.as_deref())? {
        Instance::First(requests) => requests,
        Instance::Told => return Ok(()),
    };

    if let Some(place) = crash::place() {
        crash::keep_in(place);
    }
    // with none, the app works as well, and has nothing to copy
    if let Some(place) = logs::place() {
        let _ = logs::keep_in(place);
    }
    log::info!("the app starts, version {}", env!("CARGO_PKG_VERSION"));

    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(|cx| {
        delurio_desktop::init(cx);
        settings::follow_system_language(cx);
        if let Some(place) = settings::place() {
            settings::keep_in(place, cx);
        }
        if let Some(place) = usage::place() {
            usage::keep_in(place, cx);
        }
        // with none, what was agreed to lasts until the app ends
        if let Some(place) = replay::place() {
            replay::keep_in(place, cx);
        }
        // with none, the Agents screen says that it cannot be read
        match Record::of_environment() {
            Ok(record) => agents::read_from(record, cx),
            Err(error) => log::warn!("the record of the agents' acts is nowhere: {error}"),
        }
        folders::watch(cx);
        match Program::this() {
            Ok(check) => language::check_with(check, cx),
            Err(error) => {
                say(&anyhow::Error::new(error).context("no folder will be checked: this app cannot find itself"));
            }
        }
        if let Some(cache) = release::cache_root() {
            let releases = Releases::new(cache.clone());
            judges::releases_in(cache, cx);
            judges::fetch_with(move |version, from| releases.fetch(version, from), cx);
        }
        judges::node_on(std::env::var_os("PATH"), cx);
        // with none, quitting asks about edits that are not saved
        if let Some(place) = journal::place()
            && let Err(error) = journal::keep_in(place, cx)
        {
            log::warn!("edits are not kept between runs: {error}");
        }
        // and the start window lists what opens from now on
        if let Some(place) = recents::place()
            && let Err(error) = recents::keep_in(place, cx)
        {
            log::warn!("the folders opened are not kept between runs: {error}");
        }
        cx.spawn(async move |cx| {
            let shown = match folder {
                Some(folder) => cx.update(|cx| folders::open_path(folder, cx)).await.map(Result::err),
                None => cx.update(|cx| folders::start(None, cx)).await.map(|_| None),
            };
            match shown {
                Ok(refused) => {
                    if let Some(error) = refused {
                        // the start window says it too
                        say(&error.into());
                    }
                    cx.update(|cx| folders::serve(requests, cx));
                }
                Err(error) => {
                    log::error!("the window did not open: {error:#}");
                    FAILED.get_or_init(|| error.context("the window did not open"));
                    cx.update(|cx| cx.quit());
                }
            }
        })
        .detach();
    });

    match FAILED.get() {
        None => Ok(()),
        Some(error) => Err(anyhow::anyhow!("{error:#}")),
    }
}

/// The folder named on the command line, absolute.
fn named_folder() -> anyhow::Result<Option<PathBuf>> {
    let mut arguments = std::env::args_os().skip(1);
    let folder = arguments.next();
    let is_option = folder.as_ref().is_some_and(|folder| folder.as_encoded_bytes().starts_with(b"-"));
    anyhow::ensure!(!is_option && arguments.next().is_none(), "usage: delurio-desktop [folder]");
    folder.map(|folder| std::path::absolute(PathBuf::from(folder)).context("the folder has no name")).transpose()
}
