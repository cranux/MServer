//! New versions of MServer itself, from its releases on GitHub.

use crate::net::{self, Transfer};
use crate::Paths;
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// Where people can read about the releases, and download them themselves.
pub const PAGE: &str = "https://github.com/cranux/MServer/releases";
/// Neither drafts nor pre-releases.
const LATEST: &str = "https://api.github.com/repos/cranux/MServer/releases/latest";

/// The end of the name of this system's file, as the scripts in `scripts` build it.
const SYSTEM: &str = if cfg!(windows) {
    "windows-x64-setup.exe"
} else if cfg!(target_arch = "aarch64") {
    "macos-apple-silicon.dmg"
} else {
    "macos-intel.dmg"
};

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub page: String,
    file: String,
    url: String,
    sha256: String,
}

/// The newest release, if it is newer than `current`.
pub fn check(current: &str) -> Result<Option<Release>> {
    net::get_text(LATEST)
        .and_then(|text| parse(&text, current, SYSTEM))
        .with_context(|| {
            msg!(
                "无法检查更新",
                "Cannot check for updates",
                "Impossible de rechercher les mises à jour"
            )
        })
}

fn parse(text: &str, current: &str, system: &str) -> Result<Option<Release>> {
    let release: serde_json::Value = serde_json::from_str(text)?;
    let tag = release["tag_name"].as_str().context("tag_name")?;
    let version = tag.trim_start_matches('v');
    let new = order(version).with_context(|| tag.to_string())?;
    if order(current).is_some_and(|current| new <= current) {
        return Ok(None);
    }
    let file = format!("MServer-{version}-{system}");
    let assets = release["assets"].as_array().map(Vec::as_slice).unwrap_or_default();
    // Each system is packaged by itself, and one takes longer than the other.
    let asset = assets.iter().find(|a| a["name"] == file.as_str()).with_context(|| {
        msg!(
            "{} 已经发布，但适用于这台电脑的安装包还没有准备好，请稍后再试",
            "{} is out, but its file for this computer is not ready yet; try again later",
            "{} est sorti, mais son fichier pour cet ordinateur n'est pas encore prêt ; réessayez plus tard",
            version
        )
    })?;
    let sha256 = asset["digest"].as_str().and_then(|d| d.strip_prefix("sha256:"));
    Ok(Some(Release {
        version: version.into(),
        page: release["html_url"].as_str().unwrap_or(PAGE).into(),
        url: asset["browser_download_url"]
            .as_str()
            .context("browser_download_url")?
            .into(),
        sha256: sha256.context("digest")?.into(),
        file,
    }))
}

/// `0.4.0` comes after `0.4.0-beta.1`, and that after `0.3.9`.
pub(crate) fn order(version: &str) -> Option<([u64; 3], bool)> {
    let (numbers, finished) = match version.split_once('-') {
        Some((numbers, _)) => (numbers, false),
        None => (version, true),
    };
    let numbers: Vec<u64> = numbers.split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?;
    Some((numbers.try_into().ok()?, finished))
}

pub fn download(paths: &Paths, r: &Release, cancel: &AtomicBool, on: &dyn Fn(Transfer)) -> Result<PathBuf> {
    paths.prepare()?;
    let file = paths.downloads().join(&r.file);
    net::download(std::slice::from_ref(&r.url), &file, Some(&r.sha256), cancel, on)?;
    Ok(file)
}

/// Removes what earlier updates downloaded.
pub fn clean(paths: &Paths) {
    for f in std::fs::read_dir(paths.downloads()).into_iter().flatten().flatten() {
        let name = f.file_name().to_string_lossy().into_owned();
        if name.starts_with("MServer-") && name.ends_with(SYSTEM) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

/// Starts the installer, which waits until MServer has ended. It has to end right after this.
///
/// An installed MServer is replaced without questions and opened again. For a copy that was only
/// put somewhere, the installer asks what it always asks.
#[cfg(windows)]
pub fn install(paths: &Paths, file: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    let exe = std::env::current_exe()?;
    let dir = exe.parent().context("program has no directory")?;
    let language = match crate::i18n::lang() {
        crate::i18n::Lang::Zh => "zh",
        crate::i18n::Lang::En => "en",
        crate::i18n::Lang::Fr => "fr",
    };
    let mut c = std::process::Command::new(file);
    c.args(["/UPDATE=1", "/NORESTART"]).arg(format!("/LANG={language}"));
    // Quotes around the value only: that is how the installer reads them.
    c.raw_arg(format!("/DIR=\"{}\"", dir.display()));
    if dir.join("unins000.exe").is_file() {
        c.arg("/SILENT")
            .raw_arg(format!("/DATA=\"{}\"", paths.root().display()));
    }
    c.spawn().with_context(|| file.display().to_string())?;
    Ok(())
}

/// Puts the new application in the place of this one and opens it. It waits until this one has
/// ended, which has to be right after this.
#[cfg(target_os = "macos")]
pub fn install(paths: &Paths, file: &Path) -> Result<()> {
    let bundle = crate::bundle::path().context("not in an application")?;
    replace(file, &bundle)?;
    crate::bundle::open(&bundle, paths.root())
}

/// The old application stays if anything goes wrong.
#[cfg(target_os = "macos")]
fn replace(image: &Path, bundle: &Path) -> Result<()> {
    use std::process::Command;
    let disk = std::env::temp_dir().join(format!("mserver-update-{}", std::process::id()));
    let r = put(bundle, |new| {
        std::fs::create_dir_all(&disk)?;
        let mut c = Command::new("/usr/bin/hdiutil");
        c.args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"]);
        run(c.arg(&disk).arg(image))?;
        let copied = run(Command::new("/usr/bin/ditto").arg(disk.join("MServer.app")).arg(new));
        let _ = run(Command::new("/usr/bin/hdiutil").args(["detach", "-force"]).arg(&disk));
        copied
    });
    let _ = std::fs::remove_dir(&disk);
    r
}

/// Puts the application that `copy` makes in the place of `bundle`, if there is one already. That
/// one stays if anything goes wrong.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn put(bundle: &Path, copy: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    // Beside the application, so that only names change once everything is there. This also fails
    // at once where nothing can be written, such as on the disk image itself.
    let work = bundle.with_file_name(format!(".MServer-update-{}", std::process::id()));
    std::fs::create_dir(&work).with_context(|| work.display().to_string())?;
    let (new, old) = (work.join("new.app"), work.join("old.app"));
    let r = (|| {
        copy(&new)?;
        if bundle.exists() {
            std::fs::rename(bundle, &old).with_context(|| bundle.display().to_string())?;
        }
        std::fs::rename(&new, bundle).with_context(|| {
            let _ = std::fs::rename(&old, bundle);
            bundle.display().to_string()
        })
    })();
    // If the old one could not go back to its place, it is still in there.
    if bundle.exists() || !old.exists() {
        let _ = std::fs::remove_dir_all(&work);
    }
    r
}

#[cfg(target_os = "macos")]
pub(crate) fn run(c: &mut std::process::Command) -> Result<()> {
    let out = c.stdin(std::process::Stdio::null()).output()?;
    anyhow::ensure!(
        out.status.success(),
        "{}: {}",
        c.get_program().to_string_lossy(),
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = r#"{
        "tag_name": "v0.4.0",
        "html_url": "https://github.com/cranux/MServer/releases/tag/v0.4.0",
        "assets": [
            {"name": "MServer-0.4.0-macos-intel.dmg", "digest": "sha256:aa", "browser_download_url": "https://x/intel"},
            {"name": "MServer-0.4.0-windows-x64-setup.exe", "digest": "sha256:bb", "browser_download_url": "https://x/win"}
        ]
    }"#;

    #[test]
    fn newer_releases_only() {
        let get = |current: &str, system: &str| parse(ANSWER, current, system);
        let r = get("0.3.9", "windows-x64-setup.exe").unwrap().unwrap();
        assert_eq!((r.version.as_str(), r.sha256.as_str()), ("0.4.0", "bb"));
        assert_eq!(
            (r.url.as_str(), r.file.as_str()),
            ("https://x/win", "MServer-0.4.0-windows-x64-setup.exe")
        );
        assert!(r.page.ends_with("/v0.4.0"));
        assert!(get("0.4.0-beta.1", "macos-intel.dmg").unwrap().is_some());
        for current in ["0.4.0", "0.4.1", "0.10.0", "1.0.0"] {
            assert_eq!(get(current, "windows-x64-setup.exe").unwrap(), None, "{current}");
        }
        // Not packaged yet; no concern of somebody who has that version.
        assert!(get("0.3.9", "macos-apple-silicon.dmg")
            .unwrap_err()
            .to_string()
            .contains("0.4.0"));
        assert_eq!(get("0.4.0", "macos-apple-silicon.dmg").unwrap(), None);
        // Nothing is installed without its checksum.
        assert!(parse(&ANSWER.replace("sha256:bb", ""), "0.3.9", "windows-x64-setup.exe").is_err());
        assert!(parse(r#"{"message": "API rate limit exceeded"}"#, "0.3.9", "x").is_err());
    }

    #[test]
    fn order_of_versions() {
        let list = ["0.3.9", "0.3.10", "0.4.0-beta.1", "0.4.0", "1.0.0"];
        assert!(list.windows(2).all(|w| order(w[0]).unwrap() < order(w[1]).unwrap()));
        for bad in ["", "1.0", "1.0.0.0", "1.x.0", "../1.0.0"] {
            assert_eq!(order(bad), None, "{bad}");
        }
    }

    #[test]
    fn only_old_updates_are_cleaned_up() {
        let p = Paths::new(std::env::temp_dir().join(format!("mserver-update-clean-{}", std::process::id())));
        std::fs::create_dir_all(p.downloads()).unwrap();
        let old = p.downloads().join(format!("MServer-0.1.0-{SYSTEM}"));
        let other = p.downloads().join("nginx-1.30.9.zip");
        for f in [&old, &other] {
            std::fs::write(f, "").unwrap();
        }
        clean(&p);
        assert!(!old.exists() && other.exists());
        std::fs::remove_dir_all(p.root()).unwrap();
    }

    #[test]
    fn an_application_is_put_in_its_place() {
        let dir = std::env::temp_dir().join(format!("mserver-put-{}", std::process::id()));
        let bundle = dir.join("MServer.app");
        std::fs::create_dir_all(&dir).unwrap();
        let version = || std::fs::read_to_string(bundle.join("version")).ok();
        let copy = |text: &'static str| {
            move |new: &Path| {
                std::fs::create_dir(new)?;
                Ok(std::fs::write(new.join("version"), text)?)
            }
        };
        let fails = |new: &Path| {
            std::fs::create_dir(new)?;
            anyhow::bail!("disk full")
        };
        assert!(put(&bundle, fails).is_err());
        assert_eq!(version(), None);
        put(&bundle, copy("1")).unwrap();
        assert_eq!(version().as_deref(), Some("1"));
        assert!(put(&bundle, fails).is_err());
        assert_eq!(version().as_deref(), Some("1"), "the old one stays");
        put(&bundle, copy("2")).unwrap();
        assert_eq!(version().as_deref(), Some("2"));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "nothing is left behind");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_application_is_replaced_from_a_disk_image() {
        let dir = std::env::temp_dir().join(format!("mserver-replace-{}", std::process::id()));
        let program = |bundle: &Path| bundle.join("Contents/MacOS/MServer");
        let make = |bundle: &Path, text: &str| {
            std::fs::create_dir_all(bundle.join("Contents/MacOS")).unwrap();
            std::fs::write(program(bundle), text).unwrap();
        };
        let (source, apps, image) = (dir.join("source"), dir.join("My Apps"), dir.join("new.dmg"));
        make(&source.join("MServer.app"), "new");
        let bundle = apps.join("MServer.app");
        make(&bundle, "old");

        std::fs::write(&image, "not a disk image").unwrap();
        assert!(replace(&image, &bundle).is_err());
        assert_eq!(std::fs::read_to_string(program(&bundle)).unwrap(), "old");

        let mut c = std::process::Command::new("/usr/bin/hdiutil");
        c.args([
            "create",
            "-volname",
            "MServer",
            "-fs",
            "HFS+",
            "-format",
            "UDZO",
            "-ov",
            "-srcfolder",
        ]);
        run(c.arg(&source).arg(&image)).unwrap();
        replace(&image, &bundle).unwrap();
        assert_eq!(std::fs::read_to_string(program(&bundle)).unwrap(), "new");
        assert_eq!(std::fs::read_dir(&apps).unwrap().count(), 1, "nothing is left behind");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
