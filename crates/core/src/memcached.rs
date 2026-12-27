//! Memcached configuration. The program itself has no configuration file, only options, so MServer
//! keeps those in one, as Debian does.

use crate::catalog::App;
use crate::custom::split_args;
use crate::settings::write_atomic;
use crate::Paths;
use anyhow::Result;
use std::path::{Path, PathBuf};

const CONF: &str = "\
# Options for memcached, one per line. `memcached -h` lists them all.
# Restart Memcached to apply changes.

# Port
-p 11211

# Only this computer can connect. Memcached asks for no password.
-l 127.0.0.1

# Memory for the cache, in megabytes
-m 64

# Connections at the same time
-c 1024

# Largest item
# -I 1m
";

pub fn conf_path(paths: &Paths, app: &App) -> PathBuf {
    app.etc_dir(paths).join("memcached.conf")
}

/// The options in the configuration file.
pub fn args(conf: &Path) -> Vec<String> {
    parse(&std::fs::read_to_string(conf).unwrap_or_default())
}

fn parse(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        // Debian's file has other lines too.
        .filter(|l| l.starts_with('-'))
        // In the background, it would look as if it had ended.
        .filter(|l| !matches!(*l, "-d" | "--daemon"))
        .flat_map(split_args)
        .collect()
}

pub fn port(args: &[String]) -> u16 {
    let given = args.iter().enumerate().rev().find_map(|(i, a)| {
        let value = match a.as_str() {
            "-p" | "--port" => args.get(i + 1)?,
            _ => a.strip_prefix("--port=").or_else(|| a.strip_prefix("-p"))?,
        };
        value.parse().ok()
    });
    given.unwrap_or(11211)
}

pub fn configure(paths: &Paths, app: &App, force: bool) -> Result<()> {
    let conf = conf_path(paths, app);
    if force || !conf.exists() {
        write_atomic(&conf, CONF.as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_in_a_file() {
        let mine = parse(CONF);
        assert_eq!(mine.join(" "), "-p 11211 -l 127.0.0.1 -m 64 -c 1024");
        assert_eq!(port(&mine), 11211);

        let debian = "# memcached default config file\n-d\r\nlogfile /var/log/memcached.log\n  -m 128\n\
                      -p 11300 \n-s \"/a b/x.sock\"\n-vv\n";
        let theirs = parse(debian);
        assert_eq!(theirs, ["-m", "128", "-p", "11300", "-s", "/a b/x.sock", "-vv"]);
        assert_eq!(port(&theirs), 11300);
        for (text, want) in [
            ("--port=1", 1),
            ("--port 2", 2),
            ("-p3", 3),
            ("-p 4\n-p 5", 5),
            ("--protocol=ascii", 11211),
            ("-p", 11211),
            ("", 11211),
        ] {
            assert_eq!(port(&parse(text)), want, "{text}");
        }
    }
}
