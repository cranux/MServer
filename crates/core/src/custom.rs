//! Programs the user adds, described in `custom.json`.

use crate::settings::write_atomic;
use crate::{catalog, nginx, Kind, Paths, Service};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Custom {
    pub name: String,
    pub label: String,
    pub kind: Kind,
    /// The server's program, or the tool to open.
    pub exe: String,
    /// Separate program that starts and stops the server; may be empty.
    pub control: String,
    pub start_args: String,
    pub stop_args: String,
    /// 0: tell whether it runs by its program alone.
    pub port: u16,
    pub conf: String,
    pub desc: String,
}

impl Default for Custom {
    fn default() -> Self {
        Self {
            name: String::new(),
            label: String::new(),
            kind: Kind::Server,
            exe: String::new(),
            control: String::new(),
            start_args: String::new(),
            stop_args: String::new(),
            port: 0,
            conf: String::new(),
            desc: String::new(),
        }
    }
}

impl Custom {
    pub fn service(&self) -> Option<Service> {
        if self.kind == Kind::Tool {
            return None;
        }
        let native = |s: &str| s.components_path();
        let exe = native(&self.exe);
        let control = (!self.control.is_empty()).then(|| native(&self.control));
        let dir = control
            .as_ref()
            .unwrap_or(&exe)
            .parent()
            .unwrap_or(Path::new(""))
            .to_path_buf();
        let mut files = vec![];
        if !self.conf.is_empty() {
            let p = native(&self.conf);
            files.push((
                p.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                p,
            ));
        }
        Some(Service {
            name: self.name.clone(),
            label: if self.label.is_empty() {
                self.name.clone()
            } else {
                self.label.clone()
            },
            custom: true,
            kind: self.kind,
            dir: dir.clone(),
            cwd: dir,
            exe,
            control,
            start_args: split_args(&self.start_args),
            stop_args: split_args(&self.stop_args),
            env: vec![],
            port: (self.port != 0).then_some(self.port),
            by_port: self.port != 0,
            script: None,
            files,
            keeps_data: false,
        })
    }

    fn check(&self) -> Result<()> {
        let empty = |what: &str| -> Result<()> {
            bail!(msg!(
                "{} 不能为空",
                "{} must not be empty",
                "{} ne doit pas être vide",
                what
            ))
        };
        if self.name.trim().is_empty() {
            return empty(&msg!("名称", "Name", "Nom"));
        }
        if self.exe.trim().is_empty() {
            return empty(&msg!("程序路径", "Program", "Programme"));
        }
        Ok(())
    }
}

trait ComponentsPath {
    fn components_path(&self) -> PathBuf;
}
impl ComponentsPath for str {
    fn components_path(&self) -> PathBuf {
        Path::new(self.trim()).components().collect()
    }
}

/// Splits like a shell does, but leaves backslashes alone so Windows paths work.
pub fn split_args(s: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur: Option<String> = None;
    let mut quote = None;
    for c in s.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => cur.get_or_insert_with(String::new).push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                cur.get_or_insert_with(String::new);
            }
            None if c.is_whitespace() => out.extend(cur.take()),
            None => cur.get_or_insert_with(String::new).push(c),
        }
    }
    out.extend(cur);
    out
}

pub fn load(paths: &Paths) -> Result<Vec<Custom>> {
    let f = paths.custom();
    match std::fs::read_to_string(&f) {
        Ok(s) => serde_json::from_str(&s).with_context(|| f.display().to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e).with_context(|| f.display().to_string()),
    }
}

fn save(paths: &Paths, list: &[Custom]) -> Result<()> {
    write_atomic(&paths.custom(), serde_json::to_string_pretty(list)?.as_bytes())
}

/// Adds an entry, or replaces the one called `old`.
pub fn put(paths: &Paths, old: Option<&str>, item: &Custom) -> Result<()> {
    item.check()?;
    let mut list = load(paths)?;
    let item = Custom {
        name: item.name.trim().into(),
        ..item.clone()
    };
    let taken = catalog::find(&item.name).is_some() || list.iter().any(|c| c.name.eq_ignore_ascii_case(&item.name));
    if old != Some(item.name.as_str()) && taken {
        bail!(msg!(
            "名称 {} 已存在",
            "The name {} is taken",
            "Le nom {} existe déjà",
            item.name
        ));
    }
    match old.and_then(|o| list.iter_mut().find(|c| c.name == o)) {
        Some(slot) => *slot = item.clone(),
        None => list.push(item.clone()),
    }
    save(paths, &list)?;
    link_php(paths, &item)
}

pub fn remove(paths: &Paths, name: &str) -> Result<()> {
    let mut list = load(paths)?;
    list.retain(|c| c.name != name);
    save(paths, &list)
}

/// `php-8.4-test` is offered to websites as version `8.4-test`.
pub fn php_version(name: &str) -> Option<String> {
    let v = name
        .get(..4)
        .filter(|p| p.eq_ignore_ascii_case("php-"))
        .map(|_| &name[4..])?;
    (!v.is_empty() && v.chars().all(|c| c.is_ascii_alphanumeric() || "-._".contains(c))).then(|| v.into())
}

/// Lets websites use a custom PHP by pointing Nginx at the address it listens on.
fn link_php(paths: &Paths, item: &Custom) -> Result<()> {
    if item.kind != Kind::Php || !paths.nginx_conf().is_dir() {
        return Ok(());
    }
    // php-fpm is told its port in a file; php-cgi in its arguments.
    let port = (item.port != 0).then_some(item.port).or_else(|| {
        split_args(&item.start_args)
            .iter()
            .find_map(|a| a.rsplit(':').next()?.parse::<u16>().ok())
    });
    if let (Some(v), Some(port)) = (php_version(&item.name), port) {
        let f = paths.nginx_conf().join("php").join(format!("php-{v}.conf"));
        write_atomic(&f, nginx::php_conf(port).as_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments() {
        assert_eq!(
            split_args(r#"-D "C:\my data" --x='a b' "" y"#),
            ["-D", r"C:\my data", "--x=a b", "", "y"]
        );
        assert!(split_args("  ").is_empty());
    }

    #[test]
    fn websites_reach_a_custom_php() {
        let p = Paths::new(std::env::temp_dir().join(format!("mserver-custom-{}", std::process::id())));
        std::fs::create_dir_all(p.nginx_conf()).unwrap();
        let link = |name: &str, port, args: &str| {
            let item = Custom {
                name: name.into(),
                kind: Kind::Php,
                port,
                start_args: args.into(),
                ..Default::default()
            };
            link_php(&p, &item).unwrap();
            let v = php_version(name).unwrap();
            std::fs::read_to_string(p.nginx_conf().join("php").join(format!("php-{v}.conf"))).unwrap_or_default()
        };
        assert!(link("php-8.4-fpm", 9184, "-F -y \"/x/php-fpm.conf\"").contains("127.0.0.1:9184;"));
        assert!(link("php-8.4-cgi", 0, "-b 127.0.0.1:9185").contains("127.0.0.1:9185;"));
        assert!(link("php-8.4-none", 0, "-F").is_empty());
        std::fs::remove_dir_all(p.root()).unwrap();
    }

    #[test]
    fn versions_from_names() {
        assert_eq!(php_version("PHP-8.3.1"), Some("8.3.1".into()));
        assert_eq!(php_version("php-"), None);
        assert_eq!(php_version("node"), None);
        assert_eq!(php_version("php-a/b"), None);
    }
}
