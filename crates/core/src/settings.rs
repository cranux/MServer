use crate::Paths;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Stands for "every PHP version that some website uses" in the one-click list.
pub const SITE_PHP: &str = "PHP-FPM";

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub language: String,
    /// `system`, `light` or `dark`
    pub theme_mode: String,
    pub theme_color: String,
    pub enable_env: bool,
    pub php_cli_version: String,
    pub enable_composer: bool,
    /// Empty: the system's default text editor.
    pub text_editor: String,
    /// Empty: `www` in the data directory.
    pub website_dir: String,
    pub one_click: Vec<String>,
    pub auto_restart: bool,
    pub start_on_open: bool,
    pub timer_enabled: bool,
    pub timer_services: Vec<String>,
    pub timer_seconds: u64,
    /// Groups of the software on this computer that are folded or unfolded other than at first.
    pub local_folds: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: String::new(),
            theme_mode: "system".into(),
            theme_color: "#2f6fde".into(),
            enable_env: false,
            php_cli_version: String::new(),
            enable_composer: false,
            text_editor: String::new(),
            website_dir: String::new(),
            one_click: vec!["Nginx".into(), SITE_PHP.into(), "MySQL-8.4".into()],
            auto_restart: true,
            start_on_open: false,
            timer_enabled: false,
            timer_services: vec![],
            timer_seconds: 3600,
            local_folds: vec![],
        }
    }
}

impl Settings {
    pub fn load(paths: &Paths) -> Result<Self> {
        let file = paths.settings();
        match std::fs::read_to_string(&file) {
            Ok(s) => serde_json::from_str(&s).with_context(|| file.display().to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| file.display().to_string()),
        }
    }

    pub fn save(&self, paths: &Paths) -> Result<()> {
        write_atomic(&paths.settings(), serde_json::to_string_pretty(self)?.as_bytes())
    }

    pub fn website_dir(&self, paths: &Paths) -> PathBuf {
        if self.website_dir.is_empty() {
            paths.www()
        } else {
            PathBuf::from(&self.website_dir)
        }
    }
}

/// Replaces a file in one step, so a crash never leaves half a config behind.
pub fn write_atomic(file: &std::path::Path, data: &[u8]) -> Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
    }
    let mut tmp = file.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, data).with_context(|| tmp.display().to_string())?;
    std::fs::rename(&tmp, file).with_context(|| file.display().to_string())
}
