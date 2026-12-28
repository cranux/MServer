//! `php` and `composer` on the command line.

use crate::settings::write_atomic;
use crate::{php, Paths, Settings};
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// Makes PATH and the launchers in `bin` match the settings.
pub fn apply(paths: &Paths, s: &Settings) -> Result<()> {
    set_path(paths, s.enable_env)?;
    let php = if s.php_cli_version.is_empty() {
        None
    } else {
        let exe = php::exe(paths, &s.php_cli_version)?;
        let ini = php::ini_path(paths, &s.php_cli_version);
        Some(format!("\"{}\" -c \"{}\"", exe.display(), ini.display()))
    };
    launcher(paths, "php", php.as_deref())?;
    let phar = paths.type_dir(crate::Kind::Tool).join("Composer").join("composer.phar");
    let composer = match (&php, s.enable_composer) {
        (Some(p), true) => {
            if !phar.exists() {
                anyhow::bail!(msg!(
                    "请先在应用商店安装 Composer",
                    "Install Composer from the store first",
                    "Installez d'abord Composer depuis le catalogue"
                ));
            }
            Some(format!("{p} \"{}\"", phar.display()))
        }
        _ => None,
    };
    launcher(paths, "composer", composer.as_deref())
}

fn launcher(paths: &Paths, name: &str, command: Option<&str>) -> Result<()> {
    let file = paths.bin().join(if cfg!(windows) {
        format!("{name}.bat")
    } else {
        name.to_string()
    });
    let Some(cmd) = command else {
        return match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e).with_context(|| file.display().to_string()),
            _ => Ok(()),
        };
    };
    if cfg!(windows) {
        return write_atomic(&file, format!("@echo off\r\n{cmd} %*\r\n").as_bytes());
    }
    write_atomic(&file, format!("#!/bin/sh\nexec {cmd} \"$@\"\n").as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// Adds or removes one directory in a `;` separated PATH, leaving the rest as it is.
#[cfg(any(windows, test))]
fn edit_path(old: &str, dir: &str, on: bool) -> String {
    let same = |p: &str| {
        p.trim_end_matches('\\')
            .eq_ignore_ascii_case(dir.trim_end_matches('\\'))
    };
    let mut v: Vec<&str> = old.split(';').filter(|p| !p.is_empty() && !same(p)).collect();
    if on {
        v.insert(0, dir);
    }
    v.join(";")
}

#[cfg(windows)]
const SYSTEM_ENV: &str = "SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment";

#[cfg(windows)]
fn set_path(paths: &Paths, on: bool) -> Result<()> {
    let dir = paths.bin().display().to_string();
    if !on && in_path(&path_value(winreg::enums::HKEY_LOCAL_MACHINE, SYSTEM_ENV), &dir) {
        crate::sys::run_elevated(&["--system-path", "remove", &dir])?;
    }
    edit_key(winreg::enums::HKEY_CURRENT_USER, "Environment", &dir, on)
}

/// Puts a folder first in the PATH of all users, or removes it. Needs administrator rights.
#[cfg(windows)]
pub fn system_path(dir: &str, on: bool) -> Result<()> {
    edit_key(winreg::enums::HKEY_LOCAL_MACHINE, SYSTEM_ENV, dir, on)
}

#[cfg(windows)]
fn path_value(root: winreg::HKEY, key: &str) -> String {
    winreg::RegKey::predef(root)
        .open_subkey(key)
        .and_then(|k| k.get_value::<String, _>("Path"))
        .unwrap_or_default()
}

#[cfg(any(windows, test))]
fn in_path(path: &str, dir: &str) -> bool {
    path.split(';').any(|p| {
        p.trim_end_matches('\\')
            .eq_ignore_ascii_case(dir.trim_end_matches('\\'))
    })
}

/// The folders a new terminal searches, in order: those of all users come before the user's own.
#[cfg(windows)]
pub fn search_path() -> Vec<std::path::PathBuf> {
    let all = path_value(winreg::enums::HKEY_LOCAL_MACHINE, SYSTEM_ENV);
    let own = path_value(winreg::enums::HKEY_CURRENT_USER, "Environment");
    std::env::split_paths(&crate::sys::expand(&format!("{all};{own}")))
        .filter(|p| p.is_absolute())
        .collect()
}

/// The folders a new terminal searches, in order. Asks a shell, which can take a moment.
#[cfg(not(windows))]
pub fn search_path() -> Vec<PathBuf> {
    search_path_of(&login_shell())
}

#[cfg(not(windows))]
fn search_path_of(shell: &Path) -> Vec<PathBuf> {
    let path = ask_shell(shell, "-ilc", "$PATH").unwrap_or_default();
    std::env::split_paths(&path).filter(|p| p.is_absolute()).collect()
}

/// The folder with another program of this name that new terminals find before MServer's.
#[cfg(windows)]
pub fn in_front(paths: &Paths, names: &[&str]) -> Vec<Option<PathBuf>> {
    let (dirs, bin) = (search_path(), paths.bin());
    names.iter().map(|n| find_in_front(&dirs, &bin, n)).collect()
}

/// For each name, the folder with another program of that name that new terminals find before
/// MServer's. Asks a shell, which can take a moment.
#[cfg(not(windows))]
pub fn in_front(paths: &Paths, names: &[&str]) -> Vec<Option<PathBuf>> {
    let bin = paths.bin();
    let answer = ask_shell(&login_shell(), "-ilc", "$PATH");
    let asked = answer.is_some();
    // The best there is without an answer, if it comes from a terminal that has MServer's folder.
    let path = answer.map(Into::into).or_else(|| std::env::var_os("PATH"));
    let dirs: Vec<PathBuf> = std::env::split_paths(&path.unwrap_or_default()).collect();
    if !asked && !dirs.iter().any(|d| crate::sys::same_path(d, &bin)) {
        return vec![None; names.len()];
    }
    names.iter().map(|n| find_in_front(&dirs, &bin, n)).collect()
}

fn find_in_front(dirs: &[PathBuf], bin: &Path, name: &str) -> Option<PathBuf> {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    dirs.iter()
        .take_while(|d| !crate::sys::same_path(d, bin))
        .find(|d| d.join(&file).is_file())
        .cloned()
}

/// What a variable is in a new terminal.
#[cfg(windows)]
pub fn in_new_shell(variable: &str) -> Option<String> {
    use winreg::enums::*;
    let places = [(HKEY_CURRENT_USER, "Environment"), (HKEY_LOCAL_MACHINE, SYSTEM_ENV)];
    let mut values = places.into_iter().filter_map(|(root, key)| {
        let key = winreg::RegKey::predef(root).open_subkey(key).ok()?;
        key.get_value::<String, _>(variable).ok()
    });
    let value = values.find(|v| !v.is_empty())?;
    Some(crate::sys::expand(&value).to_string_lossy().into_owned())
}

/// What a variable is in a new terminal. Asks a shell, which can take a moment.
#[cfg(not(windows))]
pub fn in_new_shell(variable: &str) -> Option<String> {
    ask_shell(&login_shell(), "-ilc", &format!("${variable}")).filter(|v| !v.is_empty())
}

#[cfg(not(windows))]
fn login_shell() -> PathBuf {
    std::env::var_os("SHELL")
        .filter(|s| !s.is_empty())
        .map_or_else(|| "/bin/zsh".into(), PathBuf::from)
}

#[cfg(any(not(windows), test))]
const MARKS: (&str, &str) = ("<mserver>", "</mserver>");

/// The answer among whatever else the user's profile prints.
#[cfg(any(not(windows), test))]
fn between_marks(text: &str) -> Option<&str> {
    Some(text.split_once(MARKS.0)?.1.split_once(MARKS.1)?.0)
}

#[cfg(any(not(windows), test))]
fn is_fish(shell: &Path) -> bool {
    shell.file_name().is_some_and(|n| n == "fish")
}

/// Prints a variable between the marks. PATH is a list in fish, which has to be put together.
#[cfg(any(not(windows), test))]
fn shell_probe_script(shell: &Path, variable: &str) -> String {
    let value = if is_fish(shell) {
        format!("(string join : {variable})")
    } else {
        format!("\"{variable}\"")
    };
    format!("printf '{}%s{}' {value}", MARKS.0, MARKS.1)
}

/// What a variable is in a new shell. A profile that hangs is given up on, but nvm and conda
/// together can take seconds.
#[cfg(not(windows))]
fn ask_shell(shell: &Path, options: &str, variable: &str) -> Option<String> {
    ask_shell_timeout(shell, options, variable, std::time::Duration::from_secs(5))
}

#[cfg(not(windows))]
fn ask_shell_timeout(shell: &Path, options: &str, variable: &str, timeout: std::time::Duration) -> Option<String> {
    use std::io::Read;
    use std::process::Stdio;
    let script = shell_probe_script(shell, variable);
    let mut command = crate::sys::command(shell);
    command
        .args([options, &script])
        // What a terminal starts with.
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("TERM", "xterm-256color")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // Ends the shell when this function does.
    let mut group = crate::sys::spawn_session(&mut command).ok()?;
    let mut out = group.1.stdout.take()?;
    let (answer, answered) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (mut text, mut part) = (vec![], [0; 4096]);
        while let Ok(n @ 1..) = out.read(&mut part) {
            text.extend_from_slice(&part[..n]);
            if let Some(t) = between_marks(&String::from_utf8_lossy(&text)) {
                let _ = answer.send(t.to_string());
                return;
            }
        }
    });
    answered.recv_timeout(timeout).ok()
}

#[cfg(windows)]
fn edit_key(root: winreg::HKEY, name: &str, dir: &str, on: bool) -> Result<()> {
    use winreg::enums::*;
    let key = winreg::RegKey::predef(root)
        .open_subkey_with_flags(name, KEY_READ | KEY_WRITE)
        .with_context(|| name.to_string())?;
    let (old, kind) = match key.get_raw_value("Path") {
        Ok(v) => {
            let units: Vec<u16> = v
                .bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_le_bytes(*b))
                .collect();
            // Stopping at anything unreadable is the only safe choice: this is the user's PATH.
            let text = String::from_utf16(&units).context("PATH")?;
            (text.trim_end_matches('\0').to_string(), v.vtype)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (String::new(), REG_EXPAND_SZ),
        Err(e) => return Err(e).context("PATH"),
    };
    // For all users, being first is the point.
    let first = old.split(';').next().is_some_and(|p| in_path(p, dir));
    if in_path(&old, dir) == on && (!on || first || root == HKEY_CURRENT_USER) {
        return Ok(());
    }
    let new = edit_path(&old, dir, on);
    let bytes: Vec<u8> = new.encode_utf16().chain(Some(0)).flat_map(u16::to_le_bytes).collect();
    // The type is kept, so entries such as %USERPROFILE%\bin still expand.
    key.set_raw_value("Path", &winreg::RegValue { bytes, vtype: kind })?;
    crate::sys::broadcast_env_change();
    Ok(())
}

#[cfg(not(windows))]
fn set_path(paths: &Paths, on: bool) -> Result<()> {
    let home = std::env::var_os("HOME").context("HOME")?;
    // Usually set in .zshenv, which programs started from the Dock never saw.
    let zsh = std::env::var_os("ZDOTDIR")
        .map(PathBuf::from)
        .or_else(|| ask_shell(Path::new("/bin/zsh"), "-c", "$ZDOTDIR").map(PathBuf::from))
        .filter(|d| d.is_absolute());
    let dir = paths.bin().to_string_lossy().into_owned();
    for p in profiles(Path::new(&home), zsh.as_deref(), &login_shell()) {
        p.update(&dir, on)?;
    }
    Ok(())
}

/// A file that shells read when they start.
#[cfg(any(not(windows), test))]
#[derive(Debug)]
struct Profile {
    file: PathBuf,
    fish: bool,
    /// The other ones only lose a line of MServer's, if they have one.
    used: bool,
}

/// The files to put MServer's folder in: zsh is what every Mac starts with, the other shells are
/// for those who use them.
#[cfg(any(not(windows), test))]
fn profiles(home: &Path, zdotdir: Option<&Path>, shell: &Path) -> Vec<Profile> {
    let mine = |name: &str| shell.file_name().is_some_and(|n| n == name);
    let sh = |file: PathBuf, used| Profile {
        file,
        fish: false,
        used,
    };
    let mut v = vec![sh(home.join(".zshrc"), zdotdir.is_none_or(|d| d == home))];
    if let Some(dir) = zdotdir.filter(|d| *d != home) {
        v.push(sh(dir.join(".zshrc"), true));
    }
    // A login bash reads only the first of these, so a new one must not hide what is there.
    let login = [".bash_profile", ".bash_login", ".profile"].map(|n| home.join(n));
    let rc = home.join(".bashrc");
    let bash = mine("bash") || login[0].exists() || rc.exists();
    let first = login.iter().position(|f| f.exists()).unwrap_or(0);
    v.extend(login.into_iter().enumerate().map(|(i, f)| sh(f, bash && i == first)));
    let there = rc.exists();
    v.push(sh(rc, there));
    let fish = home.join(".config/fish");
    let there = is_fish(shell) || fish.is_dir();
    // Earlier versions used the second one, which fish reads before the first.
    v.extend(
        [("config.fish", there), ("conf.d/mserver.fish", false)].map(|(name, used)| Profile {
            file: fish.join(name),
            fish: true,
            used,
        }),
    );
    v
}

#[cfg(any(not(windows), test))]
impl Profile {
    fn update(&self, dir: &str, on: bool) -> Result<()> {
        let on = on && self.used;
        let name = || self.file.display().to_string();
        let old = match std::fs::read_to_string(&self.file) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            // MServer cannot have written there either.
            Err(_) if !on => return Ok(()),
            Err(e) => return Err(e).with_context(name),
        };
        let new = if self.fish {
            edit_fish(&old, dir, on)
        } else {
            edit_rc(&old, dir, on)
        };
        if new == old {
            return Ok(());
        }
        // Without a .zshrc, zsh would ask its questions for new users.
        let created =
            std::fs::symlink_metadata(&self.file).is_ok_and(|m| m.is_file()) && !self.file.ends_with(".zshrc");
        if new.is_empty() && created {
            return std::fs::remove_file(&self.file).with_context(name);
        }
        if let Some(folder) = self.file.parent() {
            std::fs::create_dir_all(folder).with_context(name)?;
        }
        // Written in place: these are often links into a dotfiles folder.
        std::fs::write(&self.file, new).with_context(name)
    }
}

#[cfg(any(not(windows), test))]
const MARK: &str = "# MServer";

/// `--path` keeps it out of fish's permanent variables, where removing this line would not help.
#[cfg(any(not(windows), test))]
fn edit_fish(old: &str, dir: &str, on: bool) -> String {
    edit_line(old, &format!("fish_add_path --path --move --prepend \"{dir}\""), on)
}

#[cfg(any(not(windows), test))]
fn edit_rc(old: &str, dir: &str, on: bool) -> String {
    edit_line(old, &format!("export PATH=\"{dir}:$PATH\""), on)
}

/// Puts MServer's line last, after whatever else changes PATH, or removes it.
#[cfg(any(not(windows), test))]
fn edit_line(old: &str, line: &str, on: bool) -> String {
    let mut t: String = old
        .split_inclusive('\n')
        .filter(|l| !l.trim_end().ends_with(MARK))
        .collect();
    if on {
        if !t.is_empty() && !t.ends_with('\n') {
            t.push('\n');
        }
        t += &format!("{line} {MARK}\n");
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_editing_keeps_other_entries() {
        let old = r"%USERPROFILE%\bin;C:\Go\bin;";
        let on = edit_path(old, r"D:\M\data\bin", true);
        assert_eq!(on, r"D:\M\data\bin;%USERPROFILE%\bin;C:\Go\bin");
        assert_eq!(edit_path(&on, r"d:\m\data\bin\", false), r"%USERPROFILE%\bin;C:\Go\bin");
        assert!(in_path(&on, r"d:\m\data\bin\") && !in_path(&on, r"D:\M\data"));
    }

    #[test]
    fn shell_profile() {
        let on = edit_rc("alias a=b", "/x/bin", true);
        assert_eq!(on, "alias a=b\nexport PATH=\"/x/bin:$PATH\" # MServer\n");
        assert_eq!(edit_rc(&on, "/x/bin", true), on);
        assert_eq!(edit_rc(&on, "/x/bin", false), "alias a=b\n");
        // Something added later comes after it, until it is turned on again.
        let later = format!("{on}export PATH=\"/other:$PATH\"\n");
        assert!(edit_rc(&later, "/x/bin", true).ends_with("# MServer\n"));
    }

    #[test]
    fn fish_profile() {
        let line = "fish_add_path --path --move --prepend \"/x/bin\" # MServer\n";
        assert_eq!(edit_fish("", "/x/bin", true), line);
        assert_eq!(edit_fish(line, "/x/bin", false), "");
        let on = edit_fish("set -x A b", "/x/bin", true);
        assert_eq!(on, format!("set -x A b\n{line}"));
        assert_eq!(edit_fish(&on, "/x/bin", true), on);
        assert_eq!(edit_fish(&on, "/x/bin", false), "set -x A b\n");
        // Turning it on again moves it after what was added since.
        let later = format!("{on}fnm env | source\n");
        assert_eq!(
            edit_fish(&later, "/x/bin", true),
            format!("set -x A b\nfnm env | source\n{line}")
        );
    }

    fn home(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mserver-home-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// The files of a home folder that MServer's folder is in.
    fn used(home: &Path, zdotdir: Option<&Path>, shell: &str) -> Vec<String> {
        profiles(home, zdotdir, Path::new(shell))
            .iter()
            .filter(|p| p.used)
            .map(|p| crate::paths::slash(p.file.strip_prefix(home).unwrap()))
            .collect()
    }

    #[test]
    fn every_shell_in_use() {
        let h = home("shells");
        assert_eq!(used(&h, None, "/bin/zsh"), [".zshrc"]);
        assert_eq!(used(&h, Some(&h.join("z")), "/bin/zsh"), ["z/.zshrc"]);
        assert_eq!(used(&h, None, "/bin/bash"), [".zshrc", ".bash_profile"]);
        assert_eq!(
            used(&h, None, "/opt/homebrew/bin/fish"),
            [".zshrc", ".config/fish/config.fish"]
        );
        // A new .bash_profile would keep bash from reading this one.
        std::fs::write(h.join(".profile"), "").unwrap();
        assert_eq!(used(&h, None, "/bin/zsh"), [".zshrc"]);
        assert_eq!(used(&h, None, "/bin/bash"), [".zshrc", ".profile"]);
        std::fs::write(h.join(".bash_profile"), "").unwrap();
        std::fs::write(h.join(".bashrc"), "").unwrap();
        std::fs::create_dir_all(h.join(".config/fish")).unwrap();
        assert_eq!(
            used(&h, None, "/bin/zsh"),
            [".zshrc", ".bash_profile", ".bashrc", ".config/fish/config.fish"]
        );
        std::fs::remove_dir_all(&h).unwrap();
    }

    #[test]
    fn turning_it_off_cleans_every_profile() {
        let h = home("off");
        let set = |on, shell: &str| {
            for p in profiles(&h, None, Path::new(shell)) {
                p.update("/x/bin", on).unwrap();
            }
        };
        let read = |f: &str| std::fs::read_to_string(h.join(f)).ok();
        let [fish, legacy] = [".config/fish/config.fish", ".config/fish/conf.d/mserver.fish"];
        std::fs::write(h.join(".bashrc"), "alias a=b\n").unwrap();
        std::fs::create_dir_all(h.join(".config/fish/conf.d")).unwrap();
        std::fs::write(h.join(fish), "set -x A b\n").unwrap();
        std::fs::write(h.join(legacy), edit_fish("", "/x/bin", true)).unwrap();
        set(true, "/usr/bin/fish");
        for f in [".zshrc", ".bash_profile", ".bashrc", fish] {
            assert!(read(f).unwrap().contains("/x/bin"), "{f}");
        }
        assert_eq!(read(legacy), None, "from an earlier version");
        std::fs::write(h.join(legacy), edit_fish("", "/x/bin", true)).unwrap();
        // Another shell by now.
        set(false, "/bin/zsh");
        assert_eq!(read(".zshrc").as_deref(), Some(""));
        assert_eq!(read(".bash_profile"), None);
        assert_eq!(read(".bashrc").as_deref(), Some("alias a=b\n"));
        assert_eq!(read(fish).as_deref(), Some("set -x A b\n"));
        assert_eq!(read(legacy), None);
        // Not MServer's.
        std::fs::write(h.join(legacy), "set -x C d\n").unwrap();
        set(true, "/usr/bin/fish");
        set(false, "/usr/bin/fish");
        assert_eq!(read(legacy).as_deref(), Some("set -x C d\n"));
        std::fs::remove_dir_all(&h).unwrap();
    }

    #[test]
    fn a_node_before_mservers() {
        let h = home("front");
        let [other, bin, later] = ["other", "bin", "later"].map(|d| h.join(d));
        for d in [&other, &bin, &later] {
            std::fs::create_dir_all(d).unwrap();
            std::fs::write(d.join(format!("node{}", std::env::consts::EXE_SUFFIX)), "").unwrap();
        }
        let find = |dirs: &[&PathBuf]| {
            let dirs: Vec<PathBuf> = dirs.iter().map(|d| d.to_path_buf()).collect();
            find_in_front(&dirs, &bin, "node")
        };
        assert_eq!(find(&[&bin, &later]), None);
        assert_eq!(find(&[&h, &bin, &later]), None, "no Node in the first one");
        assert_eq!(find(&[&h, &other, &bin]), Some(other.clone()));
        assert_eq!(find(&[&later]), Some(later.clone()), "MServer's is missing");
        std::fs::remove_dir_all(&h).unwrap();
    }

    #[test]
    fn answers_among_other_output() {
        assert_eq!(between_marks("Welcome!\n<mserver>/a:/b</mserver>bye"), Some("/a:/b"));
        assert_eq!(between_marks("<mserver></mserver>"), Some(""));
        assert_eq!(between_marks("<mserver>/a"), None);
    }

    #[test]
    fn each_shell_is_asked_in_its_language() {
        for shell in ["/bin/sh", "/bin/bash", "/bin/zsh"] {
            assert_eq!(
                shell_probe_script(Path::new(shell), "$PATH"),
                "printf '<mserver>%s</mserver>' \"$PATH\""
            );
        }
        assert_eq!(
            shell_probe_script(Path::new("/opt/homebrew/bin/fish"), "$PATH"),
            "printf '<mserver>%s</mserver>' (string join : $PATH)"
        );
    }

    #[test]
    #[cfg(not(windows))]
    fn shells_answer() {
        let sh = Path::new("/bin/sh");
        assert!(ask_shell(sh, "-c", "$PATH").unwrap().contains("/usr/bin"));
        let begun = std::time::Instant::now();
        let second = std::time::Duration::from_secs(1);
        assert_eq!(ask_shell_timeout(sh, "-c", "$(sleep 30)", second), None);
        assert!(begun.elapsed() < std::time::Duration::from_secs(10));
    }

    /// An app opened from the Finder has only the system's own folders on its PATH.
    #[test]
    #[cfg(not(windows))]
    fn folders_from_the_profile() {
        use std::os::unix::fs::PermissionsExt;
        let h = home("search");
        let shell = |name: &str, script: &str| {
            let file = h.join(name);
            std::fs::write(&file, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
            file
        };
        // Does what is asked after a profile of its own.
        let usual = shell(
            "usual",
            "echo Welcome\nPATH=\"/x/vite-plus/bin:rel:$PATH\"\neval \"$2\"",
        );
        let got = search_path_of(&usual);
        let broken = search_path_of(&shell("broken", "exit 1"));
        std::fs::remove_dir_all(&h).unwrap();
        assert_eq!(got[..2], ["/x/vite-plus/bin", "/usr/bin"].map(PathBuf::from));
        assert!(broken.is_empty());
    }
}
