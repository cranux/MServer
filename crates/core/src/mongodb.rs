//! MongoDB configuration.

use crate::catalog::App;
use crate::paths::slash;
use crate::settings::write_atomic;
use crate::Paths;
use anyhow::Result;
use std::path::{Path, PathBuf};

pub fn conf_path(paths: &Paths, app: &App) -> PathBuf {
    app.etc_dir(paths).join("mongod.conf")
}

pub fn data_dir(paths: &Paths, app: &App) -> PathBuf {
    paths.database().join(&app.dir)
}

pub fn port(conf: &Path) -> u16 {
    std::fs::read_to_string(conf)
        .ok()
        .and_then(|t| parse_port(&t))
        .unwrap_or(27017)
}

/// `port:` below `net:`, or `net.port:` on a line of its own.
fn parse_port(text: &str) -> Option<u16> {
    let mut section = "";
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim_end();
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let nested = key.starts_with([' ', '\t']);
        if !nested {
            section = key;
        }
        if key == "net.port" || (nested && section == "net" && key.trim() == "port") {
            return value.trim().parse().ok();
        }
    }
    None
}

fn conf_text(paths: &Paths, app: &App) -> String {
    format!(
        r#"net:
  port: 27017
  bindIp: 127.0.0.1

storage:
  dbPath: "{data}"
  wiredTiger:
    engineConfig:
      # Otherwise it may take half of the computer's memory.
      cacheSizeGB: 0.5

# Asks for a user name and password; create a user first.
# security:
#   authorization: enabled

# Statistics for MongoDB's own support. Collecting them is most of what an idle server does.
setParameter:
  diagnosticDataCollectionEnabled: false
"#,
        data = slash(data_dir(paths, app)),
    )
}

pub fn configure(paths: &Paths, app: &App, force: bool) -> Result<()> {
    std::fs::create_dir_all(data_dir(paths, app))?;
    let conf = conf_path(paths, app);
    if force || !conf.exists() {
        write_atomic(&conf, conf_text(paths, app).as_bytes())?;
    }
    Ok(())
}

/// Leaves only the errors of MongoDB's log, which end up far above its last lines. What is not
/// written in its format stays: complaints about the configuration, and other programs' logs.
pub(crate) fn errors_only(log: &str) -> String {
    let mut out: Vec<String> = vec![];
    for line in log.lines() {
        let entry = serde_json::from_str::<serde_json::Value>(line).ok();
        let Some((entry, level)) = entry.as_ref().and_then(|e| Some((e, e["s"].as_str()?))) else {
            out.push(line.into());
            continue;
        };
        if matches!(level, "E" | "F") {
            let message = entry["msg"].as_str().unwrap_or_default();
            out.push(match &entry["attr"]["error"] {
                serde_json::Value::Null => message.into(),
                serde_json::Value::String(e) => format!("{message}: {e}"),
                e => format!("{message}: {e}"),
            });
        }
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ports() {
        let paths = Paths::new("C:/MServer/data");
        let app = crate::catalog::all().into_iter().find(|a| a.is_mongodb()).unwrap();
        let text = conf_text(&paths, &app);
        assert!(text.contains(&format!("dbPath: \"C:/MServer/data/database/{}\"\n", app.dir)));
        assert_eq!(parse_port(&text), Some(27017));
        let changed = text.replace("port: 27017", "port: 27018 # mine");
        assert_eq!(parse_port(&changed.replace('\n', "\r\n")), Some(27018));
        assert_eq!(parse_port("net.port: 27019\n"), Some(27019));
        assert_eq!(parse_port("# port: 1\nother:\n  port: 2\nnet:\n  bindIp: ::1\n"), None);
        assert_eq!(port(Path::new("no such file")), 27017);
    }

    #[test]
    fn the_reason_is_found_in_the_log() {
        let log = r#"{"t":{"$date":"2026"},"s":"I","c":"CONTROL","msg":"starting"}
{"t":{"$date":"2026"},"s":"E","c":"CONTROL","msg":"DBException, terminating","attr":{"error":"NonExistentPath: gone"}}
{"t":{"$date":"2026"},"s":"F","c":"-","msg":"Fatal"}
{"t":{"$date":"2026"},"s":"I","c":"CONTROL","msg":"Shutting down","attr":{"exitCode":100}}"#;
        assert_eq!(
            errors_only(log),
            "DBException, terminating: NonExistentPath: gone\nFatal"
        );
        let plain = "Error parsing YAML config file\n[1] {\"s\":1}\n{\"a\":2}";
        assert_eq!(errors_only(plain), plain);
    }
}
