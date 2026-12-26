//! `php` and `composer` on the command line.

use crate::settings::write_atomic;
use crate::{php, Paths, Settings};
use anyhow::{Context, Result};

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
fn set_path(paths: &Paths, on: bool) -> Result<()> {
    use winreg::enums::*;
    let key = winreg::RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags("Environment", KEY_READ | KEY_WRITE)
        .context("HKCU\\Environment")?;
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
    let dir = paths.bin().display().to_string();
    let listed = old
        .split(';')
        .any(|p| p.trim_end_matches('\\').eq_ignore_ascii_case(&dir));
    if listed == on {
        return Ok(());
    }
    let new = edit_path(&old, &dir, on);
    let bytes: Vec<u8> = new.encode_utf16().chain(Some(0)).flat_map(u16::to_le_bytes).collect();
    // The type is kept, so entries such as %USERPROFILE%\bin still expand.
    key.set_raw_value("Path", &winreg::RegValue { bytes, vtype: kind })?;
    crate::sys::broadcast_env_change();
    Ok(())
}

#[cfg(not(windows))]
fn set_path(paths: &Paths, on: bool) -> Result<()> {
    let home = std::env::var_os("HOME").context("HOME")?;
    let rc = std::path::Path::new(&home).join(".zshrc");
    let old = match std::fs::read_to_string(&rc) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| rc.display().to_string()),
    };
    let new = edit_rc(&old, &paths.bin().to_string_lossy(), on);
    if new != old {
        // Written in place: .zshrc is often a link into a dotfiles folder.
        std::fs::write(&rc, new).with_context(|| rc.display().to_string())?;
    }
    Ok(())
}

#[cfg(any(not(windows), test))]
fn edit_rc(old: &str, dir: &str, on: bool) -> String {
    const MARK: &str = "# MServer";
    let mut t: String = old
        .split_inclusive('\n')
        .filter(|l| !l.trim_end().ends_with(MARK))
        .collect();
    if on {
        if !t.is_empty() && !t.ends_with('\n') {
            t.push('\n');
        }
        t += &format!("export PATH=\"{dir}:$PATH\" {MARK}\n");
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
    }

    #[test]
    fn shell_profile() {
        let on = edit_rc("alias a=b", "/x/bin", true);
        assert_eq!(on, "alias a=b\nexport PATH=\"/x/bin:$PATH\" # MServer\n");
        assert_eq!(edit_rc(&on, "/x/bin", true), on);
        assert_eq!(edit_rc(&on, "/x/bin", false), "alias a=b\n");
    }
}
