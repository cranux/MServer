//! MServer as an application on a Mac: one copy of it, in Applications.
//!
//! macOS shows an icon for every copy it finds. "Keep Both" in Finder leaves `MServer 2.app` beside
//! the MServer that was there, and a disk image that stays open has one as well. So a copy that is
//! opened from its disk image installs itself, and one in Applications takes the place of the
//! older ones there.

use crate::update::order;
use std::path::{Path, PathBuf};

const ID: &str = "local.mserver.app";
const NAME: &str = "MServer.app";

/// A copy of MServer.
#[derive(Clone, Debug, PartialEq)]
pub struct Bundle {
    pub path: PathBuf,
    pub version: String,
}

impl Bundle {
    /// `None` for anything that is not MServer, whatever its name.
    fn read(path: &Path) -> Option<Self> {
        let list = std::fs::read_to_string(path.join("Contents/Info.plist")).ok()?;
        let get = |key: &str| strings(&list).find(|(k, _)| *k == key).map(|(_, text)| text);
        (get("CFBundleIdentifier")? == ID).then_some(Self {
            path: path.into(),
            version: get("CFBundleShortVersionString")?,
        })
    }

    /// The copies in a folder, by the names Finder gives them: `MServer 2.app`, `MServer copy.app`.
    fn all(dir: &Path) -> Vec<Self> {
        let mut list: Vec<Self> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            // A link is no copy.
            .filter(|f| f.file_type().is_ok_and(|t| t.is_dir()))
            .filter(|f| {
                let name = f.file_name().to_string_lossy().into_owned();
                name.starts_with("MServer") && name.ends_with(".app")
            })
            .filter_map(|f| Self::read(&f.path()))
            .collect();
        list.sort_by(|a, b| a.path.cmp(&b.path));
        list
    }
}

/// The texts in a property list, each with its key.
fn strings(list: &str) -> impl Iterator<Item = (&str, String)> {
    list.split("<key>").skip(1).filter_map(|part| {
        let (key, rest) = part.split_once("</key>")?;
        let (text, _) = rest.trim_start().strip_prefix("<string>")?.split_once("</string>")?;
        let text = text.replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
        Some((key, text))
    })
}

/// A disk image that is open.
#[derive(Debug, PartialEq)]
struct Image {
    file: String,
    mount: PathBuf,
}

impl Image {
    /// From what `hdiutil info -plist` prints.
    fn all(list: &str) -> Vec<Self> {
        let mut file = String::new();
        let mut out = vec![];
        for (key, text) in strings(list) {
            match key {
                "image-path" => file = text,
                "mount-point" => out.push(Self {
                    file: file.clone(),
                    mount: text.into(),
                }),
                _ => {}
            }
        }
        out
    }

    /// Whether this is MServer's, and not of a version that is still to be installed. Goes by the
    /// names that `scripts/bundle-macos.sh` gives: macOS may ask the user before it lets a program
    /// look into a volume.
    fn is_done(&self, version: &str) -> bool {
        let volume = self.mount.strip_prefix("/Volumes").ok().and_then(Path::to_str);
        // The second one that is open is called `MServer 1`.
        let ours = volume
            .and_then(|v| v.strip_prefix("MServer"))
            .is_some_and(|n| n.is_empty() || n.strip_prefix(' ').is_some_and(|n| n.parse::<u32>().is_ok()));
        let of = Path::new(&self.file)
            .file_name()
            .and_then(|n| n.to_str()?.strip_prefix("MServer-")?.split_once("-macos-"));
        ours && of.is_none_or(|(of, _)| order(of) <= order(version))
    }
}

/// Whether the application at `path` was opened from one of these disk images.
fn on_image(path: &Path, version: &str, open: &[Image]) -> bool {
    // macOS runs a download it does not trust yet from a read-only place with a random name, and
    // has no supported way to tell where it really is. An open disk image of MServer says enough.
    if path.components().any(|c| c.as_os_str() == "AppTranslocation") {
        return open.iter().any(|i| i.is_done(version));
    }
    open.iter().any(|i| path.starts_with(&i.mount))
}

/// The copy that runs, and those in Applications.
#[derive(Debug)]
pub struct Here {
    pub bundle: Bundle,
    on_image: bool,
    /// The folders for applications: everybody's, then the user's own.
    dirs: Vec<PathBuf>,
    found: Vec<Bundle>,
}

impl Here {
    fn new(bundle: Bundle, on_image: bool, dirs: Vec<PathBuf>) -> Self {
        let found = dirs.iter().flat_map(|d| Bundle::all(d)).collect();
        Self {
            bundle,
            on_image,
            dirs,
            found,
        }
    }

    pub fn on_image(&self) -> bool {
        self.on_image
    }

    fn installed(&self) -> bool {
        self.found.iter().any(|b| b.path == self.bundle.path)
    }

    /// The newest copy in Applications, if it is newer than this one.
    pub fn newer(&self) -> Option<&Bundle> {
        self.found
            .iter()
            .filter(|b| order(&b.version) > order(&self.bundle.version))
            .max_by_key(|b| order(&b.version))
    }

    /// The other copies in Applications that this one makes unnecessary. It has to be there itself.
    pub fn older(&self) -> Vec<&Bundle> {
        if !self.installed() || self.newer().is_some() {
            return vec![];
        }
        self.found.iter().filter(|b| b.path != self.bundle.path).collect()
    }

    /// Where this copy has to go, if it is not there yet.
    pub fn target(&self) -> Option<PathBuf> {
        if self.on_image {
            let places: Vec<PathBuf> = self.dirs.iter().map(|d| d.join(NAME)).collect();
            let there = places.iter().find(|p| self.found.iter().any(|b| b.path == **p));
            return there.or(places.first()).cloned();
        }
        let place = self.bundle.path.with_file_name(NAME);
        (!self.older().is_empty() && place != self.bundle.path).then_some(place)
    }
}

#[cfg(target_os = "macos")]
pub use on_mac::*;

#[cfg(target_os = "macos")]
mod on_mac {
    use super::*;
    use crate::sys;
    pub use crate::sys::trash;
    use crate::update::{put, run};
    use anyhow::{bail, Result};
    use std::process::Command;
    use std::time::Duration;

    /// The application this program is in.
    pub fn path() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        let path = exe
            .ancestors()
            .nth(3)
            .filter(|b| b.extension().is_some_and(|e| e == "app"))?;
        Some(path.canonicalize().unwrap_or_else(|_| path.into()))
    }

    /// `None` if this is not the application, but only its program.
    pub fn here() -> Option<Here> {
        let bundle = Bundle::read(&path()?)?;
        let own = std::env::var_os("HOME").map(|h| Path::new(&h).join("Applications"));
        let dirs: Vec<PathBuf> = [Some("/Applications".into()), own]
            .into_iter()
            .flatten()
            .filter_map(|d: PathBuf| d.canonicalize().ok())
            .collect();
        // Nothing has to be asked about one that is in its place.
        let away = !dirs.iter().any(|d| bundle.path.starts_with(d));
        let on_image = away && on_image(&bundle.path, &bundle.version, &images());
        Some(Here::new(bundle, on_image, dirs))
    }

    pub(super) fn images() -> Vec<Image> {
        let out = Command::new("/usr/bin/hdiutil").args(["info", "-plist"]).output();
        out.map(|o| Image::all(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or_default()
    }

    impl Here {
        /// Copies this application to `to`. What was there stays if anything goes wrong.
        pub fn install(&self, to: &Path) -> Result<()> {
            if to.symlink_metadata().is_ok() && !self.found.iter().any(|b| b.path == to) {
                bail!(msg!(
                    "{} 是另一个程序",
                    "{} is another application",
                    "{} est une autre application",
                    to.display()
                ));
            }
            put(to, |new| {
                let mut c = Command::new("/usr/bin/ditto");
                // The user has already allowed this application to run; macOS would ask again.
                run(c.arg("--noqtn").arg(&self.bundle.path).arg(new))
            })
        }

        /// Ejects the disk images this version or an older one came on. Tells whether there were
        /// any.
        pub fn eject(&self) -> Result<bool> {
            let volumes = std::fs::read_dir("/Volumes").into_iter().flatten().flatten();
            let mut names = volumes.map(|f| f.file_name());
            if !self.installed() || !names.any(|n| n.to_string_lossy().starts_with("MServer")) {
                return Ok(false);
            }
            let done: Vec<Image> = images()
                .into_iter()
                .filter(|i| i.is_done(&self.bundle.version))
                .collect();
            for image in &done {
                eject(&image.mount)?;
            }
            Ok(!done.is_empty())
        }
    }

    /// The copy that ran from there has only just ended, and macOS needs a moment to notice.
    fn eject(mount: &Path) -> Result<()> {
        let detach = |force: &[&str]| run(Command::new("/usr/bin/hdiutil").arg("detach").args(force).arg(mount));
        for _ in 0..8 {
            if detach(&[]).is_ok() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        // It cannot be written to, so nothing is lost. But a program would crash without its file.
        if others().is_empty() {
            detach(&["-force"])
        } else {
            detach(&[])
        }
    }

    /// Opens a copy that waits until this one has ended, which has to be right after this.
    pub fn open(bundle: &Path, root: &Path) -> Result<()> {
        let mut c = Command::new("/usr/bin/open");
        c.arg("-n").arg(bundle).args(["--args", "--restarted", "--data"]);
        run(c.arg(root))
    }

    /// Whether it is there, and is this user's.
    fn runs(pid: u32) -> bool {
        sys::signal(pid, 0)
    }

    /// Other copies of MServer that this user has open.
    pub fn others() -> Vec<u32> {
        let me = std::process::id();
        sys::processes(&|name| name == "MServer")
            .into_iter()
            .filter(|p| p.pid != me && runs(p.pid))
            .filter(|p| p.path.ancestors().nth(3).and_then(Bundle::read).is_some())
            .map(|p| p.pid)
            .collect()
    }

    /// Whether all of them end within five seconds.
    pub fn ended(pids: &[u32]) -> bool {
        for _ in 0..50 {
            if !pids.iter().any(|p| runs(*p)) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }

    /// Ends other copies of MServer. The servers they started keep running.
    pub fn quit(pids: &[u32]) -> Result<()> {
        for pid in pids {
            sys::signal(*pid, libc::SIGTERM);
        }
        if !ended(pids) {
            bail!(msg!(
                "正在运行的 MServer 没有退出。请点菜单栏里的 MServer 图标，选择“退出”，再打开一次",
                "The MServer that is open did not exit. Choose Exit from its icon in the menu bar, then open this one again",
                "Le MServer ouvert ne s'est pas arrêté. Choisissez Quitter depuis son icône dans la barre des menus, puis rouvrez celui-ci"
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("mserver-bundle-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir.canonicalize().unwrap())
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn make(path: &Path, id: &str, version: &str) -> Bundle {
        std::fs::create_dir_all(path.join("Contents/MacOS")).unwrap();
        // Laid out as `scripts/bundle-macos.sh` writes it.
        let list = format!(
            "<plist version=\"1.0\"><dict>\n<key>CFBundleName</key><string>MServer</string>\n\
             <key>CFBundleIdentifier</key><string>{id}</string>\n\
             <key>CFBundleShortVersionString</key><string>{version}</string>\n\
             <key>NSHighResolutionCapable</key><true/>\n</dict></plist>\n"
        );
        std::fs::write(path.join("Contents/Info.plist"), list).unwrap();
        std::fs::write(path.join("Contents/MacOS/MServer"), version).unwrap();
        Bundle {
            path: path.into(),
            version: version.into(),
        }
    }

    fn opened(b: &Bundle, on_image: bool, dirs: &[&Path]) -> Here {
        let dirs = dirs.iter().map(|d| d.to_path_buf()).collect();
        Here::new(b.clone(), on_image, dirs)
    }

    #[test]
    fn a_disk_image_installs_in_applications() {
        let f = Folder::new("image");
        let (all, own) = (f.0.join("Applications"), f.0.join("home"));
        for d in [&all, &own] {
            std::fs::create_dir_all(d).unwrap();
        }
        let image = make(&f.0.join("volume/MServer.app"), ID, "0.4.0");
        let dirs = [all.as_path(), own.as_path()];

        // The first time.
        let here = opened(&image, true, &dirs);
        assert_eq!(here.target(), Some(all.join(NAME)));
        assert!(here.newer().is_none() && here.older().is_empty());
        // Where the user keeps it.
        make(&own.join(NAME), ID, "0.3.1");
        assert_eq!(opened(&image, true, &dirs).target(), Some(own.join(NAME)));
        // The one for everybody comes first, whatever else is there.
        make(&all.join(NAME), ID, "0.3.0");
        make(&all.join("MServer 2.app"), ID, "0.3.1");
        let here = opened(&image, true, &dirs);
        assert_eq!(here.target(), Some(all.join(NAME)));
        assert!(here.newer().is_none(), "nothing to ask");
        // The user is asked before a newer one is replaced.
        let new = make(&all.join("MServer 3.app"), ID, "0.10.0");
        assert_eq!(opened(&image, true, &dirs).newer(), Some(&new));
        // Not opened from a disk image, such as a copy somebody has just built.
        let here = opened(&image, false, &dirs);
        assert!(here.target().is_none() && here.older().is_empty());
    }

    #[test]
    fn the_newest_copy_takes_the_place_of_the_others() {
        let f = Folder::new("copies");
        let dir = f.0.as_path();
        let first = make(&dir.join(NAME), ID, "0.3.1");
        let alone = opened(&first, false, &[dir]);
        assert!(alone.target().is_none() && alone.older().is_empty());

        let second = make(&dir.join("MServer 2.app"), ID, "0.4.0");
        // Neither of these is a copy.
        make(&dir.join("MServer Tools.app"), "com.example.tools", "0.1.0");
        std::fs::create_dir_all(dir.join("MServer")).unwrap();
        let here = opened(&second, false, &[dir]);
        assert_eq!(here.older(), [&first]);
        assert_eq!(here.target(), Some(first.path.clone()));
        // An old one that is opened leaves the newer one alone.
        let here = opened(&first, false, &[dir]);
        assert_eq!(here.newer(), Some(&second));
        assert!(here.target().is_none() && here.older().is_empty());

        // Once it has moved, only the copy it moved from is left over.
        let moved = make(&first.path, ID, "0.4.0");
        let here = opened(&moved, false, &[dir]);
        assert!(here.target().is_none());
        assert_eq!(here.older(), [&second]);
    }

    #[test]
    fn open_disk_images() {
        let list = r#"<plist version="1.0"><dict><key>framework</key><string>671.140.2</string>
            <key>images</key><array>
            <dict><key>blocksize</key><integer>512</integer>
                <key>image-path</key><string>/Users/me/A &amp; B/MServer-0.4.0-macos-intel.dmg</string>
                <key>system-entities</key><array>
                    <dict><key>dev-entry</key><string>/dev/disk4</string></dict>
                    <dict><key>dev-entry</key><string>/dev/disk4s1</string>
                        <key>mount-point</key><string>/Volumes/MServer</string></dict>
                </array></dict>
            <dict><key>image-path</key><string>/Users/me/other.dmg</string>
                <key>system-entities</key><array>
                    <dict><key>mount-point</key><string>/Volumes/MServer Backup</string></dict>
                </array></dict>
            </array></dict></plist>"#;
        let images = Image::all(list);
        assert_eq!(images.len(), 2);
        assert_eq!(images[0].file, "/Users/me/A & B/MServer-0.4.0-macos-intel.dmg");
        assert_eq!(images[0].mount, Path::new("/Volumes/MServer"));
        assert!(images[0].is_done("0.4.0") && images[0].is_done("0.10.0"));
        assert!(!images[0].is_done("0.3.1"), "still to be installed");
        assert!(!images[1].is_done("0.4.0"), "not MServer's");
        for (file, mount, done) in [
            (
                "/tmp/MServer-0.3.1-macos-apple-silicon (1).dmg",
                "/Volumes/MServer 1",
                true,
            ),
            ("/tmp/renamed.dmg", "/Volumes/MServer", true),
            ("/tmp/MServer-0.3.1-macos-intel.dmg", "/private/tmp/update", false),
        ] {
            let image = Image {
                file: file.into(),
                mount: mount.into(),
            };
            assert_eq!(image.is_done("0.4.0"), done, "{file} {mount}");
        }
        assert!(Image::all("").is_empty());

        // Which of them an application was opened from.
        let hidden = Path::new("/private/var/folders/ab/T/AppTranslocation/1234-ABCD/d/MServer.app");
        for (path, version, on) in [
            (Path::new("/Volumes/MServer/MServer.app"), "0.4.0", true),
            (Path::new("/Volumes/MServer 1/MServer.app"), "0.4.0", false),
            (Path::new("/Users/me/dist/MServer.app"), "0.4.0", false),
            (hidden, "0.4.0", true),
            (hidden, "0.3.1", false),
        ] {
            assert_eq!(on_image(path, version, &images), on, "{} {version}", path.display());
        }
        assert!(!on_image(hidden, "0.4.0", &images[1..]));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn from_a_disk_image_to_a_single_copy() {
        use std::process::Command;
        let f = Folder::new("mac");
        let run = |program: &str, args: &[&str]| {
            let out = Command::new(program).args(args).output().unwrap();
            assert!(out.status.success(), "{program}: {out:?}");
            String::from_utf8_lossy(&out.stdout).into_owned()
        };
        let text = |p: &Path| p.to_str().unwrap().to_string();
        // An old version, so that nothing of a real MServer on this Mac counts as done.
        let source = f.0.join("source");
        make(&source.join(NAME), ID, "0.0.2");
        let file = f.0.join("MServer-0.0.2-macos-test.dmg");
        let mut create = vec!["create", "-volname", "MServer", "-fs", "HFS+", "-srcfolder"];
        let (from, dmg) = (text(&source), text(&file));
        create.extend([from.as_str(), dmg.as_str()]);
        run("/usr/bin/hdiutil", &create);
        // As a browser marks what it downloads.
        let mark = ["-w", "com.apple.quarantine", "0081;00000000;Test;", dmg.as_str()];
        run("/usr/bin/xattr", &mark);
        run(
            "/usr/bin/hdiutil",
            &["attach", "-nobrowse", "-readonly", "-noautoopen", &dmg],
        );
        let image = images().into_iter().find(|i| i.file.ends_with("0.0.2-macos-test.dmg"));
        let image = image.expect("it is open");

        let apps = f.0.join("Applications");
        let old = make(&apps.join(NAME), ID, "0.0.1");
        let copy = Bundle::read(&image.mount.join(NAME)).unwrap();
        let here = opened(&copy, true, &[&apps]);
        here.install(&here.target().unwrap()).unwrap();
        let new = Bundle::read(&old.path).unwrap();
        assert_eq!(new.version, "0.0.2");
        let marks = run("/usr/bin/xattr", &["-r", &text(&new.path)]);
        assert!(!marks.contains("quarantine"), "macOS would ask again: {marks}");
        let left = std::fs::read_dir(&apps).unwrap().count();
        assert_eq!(left, 1, "nothing is left behind");

        // Not over somebody else's application.
        let other = f.0.join("other");
        make(&other.join(NAME), "com.example.app", "9");
        let here = opened(&copy, true, &[&other]);
        assert!(here.install(&here.target().unwrap()).is_err());

        let here = opened(&new, false, &[&apps]);
        assert!(here.eject().unwrap());
        assert!(!images().contains(&image), "ejected");
        // Only where the bin is nobody's.
        if std::env::var_os("CI").is_some() {
            let second = make(&apps.join("MServer 2.app"), ID, "0.0.1");
            trash(&second.path).unwrap();
            assert!(!second.path.exists());
        }
    }
}
