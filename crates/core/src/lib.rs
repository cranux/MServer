//! Everything MServer does that is not user interface.

#[macro_use]
pub mod i18n;
#[cfg(any(target_os = "macos", test))]
pub mod bundle;
pub mod catalog;
pub mod category;
pub mod conda;
pub mod custom;
pub mod envvar;
pub mod hosts;
pub mod install;
pub mod java;
pub mod local;
pub mod memcached;
pub mod mongodb;
pub mod mysql;
pub mod net;
pub mod nginx;
pub mod node;
pub mod paths;
pub mod php;
pub mod python;
pub mod redis;
pub mod removal;
pub mod service;
pub mod settings;
pub mod sys;
pub mod taskboard;
pub mod textfile;
pub mod update;

pub use catalog::{App, Kind};
pub use paths::Paths;
pub use service::Service;
pub use settings::Settings;

pub const APP_NAME: &str = "MServer";
