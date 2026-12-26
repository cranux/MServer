//! Everything MServer does that is not user interface.

#[macro_use]
pub mod i18n;
pub mod catalog;
pub mod custom;
pub mod envvar;
pub mod hosts;
pub mod install;
pub mod local;
pub mod mysql;
pub mod net;
pub mod nginx;
pub mod node;
pub mod paths;
pub mod php;
pub mod redis;
pub mod service;
pub mod settings;
pub mod sys;
pub mod textfile;
pub mod update;

pub use catalog::{App, Kind};
pub use paths::Paths;
pub use service::Service;
pub use settings::Settings;

pub const APP_NAME: &str = "MServer";
