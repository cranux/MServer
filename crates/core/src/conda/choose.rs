//! Where conda keeps things in its environments.
//!
//! MServer and the small launcher it puts on PATH share this file, so it only uses the standard
//! library.

use crate::node::choose::exe_name;
use std::path::{Path, PathBuf};

/// The conda MServer installs where there is none. It is a single program.
pub const MICROMAMBA: &str = "micromamba";

/// That program, if MServer installed it. Another one is on PATH already.
pub fn own_program(root: &Path) -> Option<PathBuf> {
    let file = root
        .join("apps/tool")
        .join(MICROMAMBA)
        .join(exe_name(MICROMAMBA))
        .components()
        .collect::<PathBuf>();
    file.is_file().then_some(file)
}

/// Tells micromamba where its environments and downloads are.
pub const ROOT: &str = "MAMBA_ROOT_PREFIX";

/// Where MServer's own keeps them. Short, as Windows allows no more than 260 characters.
pub fn own_root(root: &Path) -> PathBuf {
    root.join("conda")
}

/// The version of a package in an environment. Each one there has a file such as
/// `conda-meta/python-3.12.16-hb12b558_0_cpython.json`.
pub fn version_of(env: &Path, package: &str) -> Option<String> {
    let files = std::fs::read_dir(env.join("conda-meta")).ok()?.flatten();
    files
        .filter_map(|e| e.file_name().into_string().ok())
        .find_map(|n| version_in(&n, package))
}

pub fn version_in(file: &str, package: &str) -> Option<String> {
    let mut parts = file.strip_suffix(".json")?.rsplitn(3, '-');
    let (_build, version, name) = (parts.next()?, parts.next()?, parts.next()?);
    (name == package).then(|| version.into())
}

pub fn is_env(dir: &Path) -> bool {
    dir.join("conda-meta").is_dir()
}

/// The folders `conda activate` puts in front of PATH.
pub fn path_dirs(env: &Path) -> Vec<PathBuf> {
    if !cfg!(windows) {
        return vec![env.join("bin")];
    }
    let below = [
        "Library\\mingw-w64\\bin",
        "Library\\usr\\bin",
        "Library\\bin",
        "Scripts",
        "bin",
    ];
    std::iter::once(env.into()).chain(below.map(|d| env.join(d))).collect()
}
