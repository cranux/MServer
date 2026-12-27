//! Layout of the data directory.

use crate::Kind;
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Paths {
    root: PathBuf,
}

impl Paths {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// `MSERVER_DATA` if set, else `data` beside the program (Windows) or `~/MServer` (macOS).
    pub fn detect() -> Result<Self> {
        if let Some(dir) = std::env::var_os("MSERVER_DATA") {
            return Ok(Self::new(dir));
        }
        if cfg!(windows) {
            let exe = std::env::current_exe()?;
            Ok(Self::new(
                exe.parent().context("program has no directory")?.join("data"),
            ))
        } else {
            let home = std::env::var_os("HOME").context("HOME is not set")?;
            Ok(Self::new(Path::new(&home).join("MServer")))
        }
    }

    /// Nginx, PHP and MySQL all misbehave when their own path has spaces or non-ASCII letters.
    pub fn check(&self) -> Result<()> {
        let s = self.root.to_string_lossy();
        if !s.is_ascii() || s.contains(' ') {
            bail!(msg!(
                "数据目录不能包含空格或中文：{}\n{}",
                "The data directory must not contain spaces or non-ASCII characters: {}\n{}",
                "Le dossier de données ne doit contenir ni espace ni caractère accentué : {}\n{}",
                s,
                way_out()
            ));
        }
        Ok(())
    }

    pub fn prepare(&self) -> Result<()> {
        self.check()?;
        for dir in [
            self.etc(),
            self.type_dir(Kind::Php),
            self.type_dir(Kind::Server),
            self.type_dir(Kind::Tool),
            self.database(),
            self.bin(),
            self.temp().join("php"),
            self.downloads(),
            self.logs(),
        ] {
            std::fs::create_dir_all(&dir).with_context(|| dir.display().to_string())?;
        }
        Ok(())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn apps(&self) -> PathBuf {
        self.root.join("apps")
    }
    pub fn type_dir(&self, kind: Kind) -> PathBuf {
        self.apps().join(match kind {
            Kind::Php => "php",
            Kind::Server => "server",
            Kind::Tool => "tool",
        })
    }
    pub fn etc(&self) -> PathBuf {
        self.root.join("etc")
    }
    pub fn bin(&self) -> PathBuf {
        self.root.join("bin")
    }
    pub fn temp(&self) -> PathBuf {
        self.root.join("temp")
    }
    pub fn downloads(&self) -> PathBuf {
        self.root.join("downloads")
    }
    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }
    pub fn database(&self) -> PathBuf {
        self.root.join("database")
    }
    /// TaskBoard's tasks, files and settings.
    pub fn taskboard(&self) -> PathBuf {
        self.root.join("taskboard")
    }
    pub fn www(&self) -> PathBuf {
        self.root.join("www")
    }
    pub fn settings(&self) -> PathBuf {
        self.root.join("settings.json")
    }
    pub fn custom(&self) -> PathBuf {
        self.root.join("custom.json")
    }

    /// Nginx's prefix: its logs and temporary files, kept apart from the program itself.
    pub fn nginx_run(&self) -> PathBuf {
        self.root.join("run").join("nginx")
    }
    pub fn nginx_logs(&self) -> PathBuf {
        self.nginx_run().join("logs")
    }
    pub fn nginx_conf(&self) -> PathBuf {
        self.etc().join("nginx").join("conf")
    }
    pub fn vhosts(&self) -> PathBuf {
        self.nginx_conf().join("vhosts")
    }
}

/// How to get a data directory that works. Only on Windows does it move with the program.
fn way_out() -> String {
    if cfg!(windows) {
        msg!(
            "请把 MServer 移动到纯英文路径，例如 D:\\MServer",
            "Move MServer to a plain path such as D:\\MServer",
            "Déplacez MServer vers un chemin simple, par exemple D:\\MServer"
        )
    } else {
        msg!(
            "请用环境变量 MSERVER_DATA 或参数 --data 指定一个纯英文、不含空格的目录，例如 ~/MServer",
            "Set the environment variable MSERVER_DATA, or the option --data, to a plain path such as ~/MServer",
            "Indiquez un chemin simple, par exemple ~/MServer, avec la variable MSERVER_DATA ou l'option --data"
        )
    }
}

/// Whether a Unix socket can have this path: macOS allows 104 bytes, and MySQL adds to it.
pub fn fits_socket(p: &Path) -> bool {
    p.as_os_str().len() <= 96
}

/// A place for a socket outside the data directory.
pub fn temp_socket(name: &str) -> PathBuf {
    Some(std::env::temp_dir().join(name))
        .filter(|p| fits_socket(p))
        .unwrap_or_else(|| Path::new("/tmp").join(name))
}

/// Path with forward slashes, which every config file we write accepts on every platform.
pub fn slash(p: impl AsRef<Path>) -> String {
    p.as_ref().to_string_lossy().replace('\\', "/")
}
