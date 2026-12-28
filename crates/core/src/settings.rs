use crate::Paths;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

/// Stands for "every PHP version that some website uses" in the one-click list.
pub const SITE_PHP: &str = "PHP-FPM";

/// Where agents reach MServer unless told otherwise.
pub const DEFAULT_AGENT_PORT: u16 = 9393;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub language: String,
    /// `system`, `light` or `dark`
    pub theme_mode: String,
    /// Of buttons and what is chosen.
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
    /// AI agents may control MServer through MCP, on a port of this computer only.
    pub agent_enabled: bool,
    pub agent_port: u16,
    /// What every request has to show; made when agents are first let in.
    pub agent_token: String,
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
            agent_enabled: false,
            agent_port: DEFAULT_AGENT_PORT,
            agent_token: String::new(),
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
        replace(&paths.settings(), serde_json::to_string_pretty(self)?.as_bytes(), true)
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
pub fn write_atomic(file: &Path, data: &[u8]) -> Result<()> {
    replace(file, data, false)
}

/// `private`: other users of this computer may not read it, as it has a secret. On Windows, the
/// folder sees to that.
fn replace(file: &Path, data: &[u8], private: bool) -> Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
    }
    let mut tmp = file.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    if private {
        // One left by a crash would keep its permissions.
        let _ = std::fs::remove_file(&tmp);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    let written = options.open(&tmp).and_then(|mut f| f.write_all(data));
    written.with_context(|| tmp.display().to_string())?;
    std::fs::rename(&tmp, file).with_context(|| file.display().to_string())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn nobody_else_reads_the_token_for_agents() {
        let paths = Paths::new(std::env::temp_dir().join(format!("mserver-settings-{}", std::process::id())));
        let mode = || std::fs::metadata(paths.settings()).unwrap().permissions().mode() & 0o777;
        let settings = Settings {
            agent_token: "secret".into(),
            ..Default::default()
        };
        settings.save(&paths).unwrap();
        assert_eq!(mode(), 0o600, "a new file");

        // One from an older version, and what a crash left behind.
        let open = || std::fs::Permissions::from_mode(0o644);
        std::fs::set_permissions(paths.settings(), open()).unwrap();
        let tmp = paths.root().join("settings.json.tmp");
        std::fs::write(&tmp, "").unwrap();
        std::fs::set_permissions(&tmp, open()).unwrap();
        settings.save(&paths).unwrap();
        assert_eq!(mode(), 0o600, "one that was there");
        assert!(!tmp.exists());
        assert_eq!(Settings::load(&paths).unwrap(), settings);
        std::fs::remove_dir_all(paths.root()).unwrap();
    }
}
