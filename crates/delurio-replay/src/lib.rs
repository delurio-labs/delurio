//! `delurio login` and `delurio replay` (graphs `delurio.cli.login` and `delurio.cli.replay`): a person or a CI job
//! asks for a replay of the checkout's graphs, and delurio's engine walks the app that runs here through one connection
//! this machine opens. The engine reaches the listed addresses and nothing else; commands run here, read from the
//! checkout; a secret leaves only when a step asks for it by name.

pub mod allow;
pub mod app;
pub mod binding;
pub mod ci;
pub mod command;
pub mod engine;
pub mod gallery;
pub mod home;
pub mod keep;
pub mod kept;
pub mod login;
pub mod panel;
pub mod replay;
pub mod report;
pub mod tunnel;

#[cfg(test)]
mod testing;

pub use kept::{Keeps, Step};
pub use login::{LOGIN_USAGE, login_main};
pub use replay::{REPLAY_USAGE, replay_main};
