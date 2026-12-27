//! Operating system services: processes, ports, elevation, opening files.

use std::path::{Path, PathBuf};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(not(any(windows, target_os = "macos")))]
compile_error!("MServer supports Windows and macOS");

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    pub parent: u32,
    pub path: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listener {
    pub pid: u32,
    pub addr: String,
    pub port: u16,
}

/// Whether two paths lead to the same place.
#[cfg(windows)]
pub fn same_path(a: &Path, b: &Path) -> bool {
    a == b || a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}

/// Whether a program or library in one of these folders is in use, and so cannot be deleted.
#[cfg(windows)]
pub fn in_use(dirs: &[PathBuf]) -> bool {
    const ERROR_SHARING_VIOLATION: i32 = 32;
    dirs.iter()
        .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "exe" || x == "dll"))
        .filter_map(|p| std::fs::OpenOptions::new().write(true).open(p).err())
        .any(|e| e.raw_os_error() == Some(ERROR_SHARING_VIOLATION))
}

/// Deleting programs that run is fine.
#[cfg(unix)]
pub fn in_use(_: &[PathBuf]) -> bool {
    false
}

/// Whether two paths lead to the same place. The file system knows about links, and whether it
/// tells capital letters apart.
#[cfg(unix)]
pub fn same_path(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let id = |p: &Path| std::fs::metadata(p).ok().map(|m| (m.dev(), m.ino()));
    a == b
        || match (id(a), id(b)) {
            (Some(a), Some(b)) => a == b,
            (None, None) => resolved(a) == resolved(b),
            _ => false,
        }
}

/// A path to something that does not exist, with the links in the part that does resolved.
#[cfg(unix)]
fn resolved(p: &Path) -> PathBuf {
    p.ancestors()
        .find_map(|a| Some(a.canonicalize().ok()?.join(p.strip_prefix(a).ok()?)))
        .unwrap_or_else(|| p.into())
}

/// Keeps a program and what it starts apart from MServer, for [`interrupt_group`].
pub fn own_group(c: &mut std::process::Command) {
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(c, 0);
    #[cfg(windows)]
    let _ = c;
}

/// What Ctrl+C does in a terminal, for a program started with [`own_group`].
pub fn interrupt_group(pid: u32) {
    #[cfg(unix)]
    unsafe {
        libc::kill(-(pid as i32), libc::SIGINT)
    };
    #[cfg(windows)]
    let _ = pid;
}

pub fn kill_group(pid: u32) {
    #[cfg(unix)]
    unsafe {
        libc::kill(-(pid as i32), libc::SIGKILL)
    };
    #[cfg(windows)]
    let _ = pid;
}

/// The listening sockets in what `netstat -anv -p tcp` prints on macOS, in all its versions.
#[cfg(any(target_os = "macos", test))]
fn parse_netstat(text: &str) -> Vec<Listener> {
    let mut out: Vec<Listener> = vec![];
    let mut column = None;
    for line in text.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.first() == Some(&"Proto") {
            // `pid`, or `process:pid` since macOS 15. "Local Address" and "Foreign Address" are
            // two words each, but one column.
            column = words
                .iter()
                .position(|w| *w == "pid" || w.ends_with(":pid"))
                .and_then(|i| i.checked_sub(2));
            continue;
        }
        if words.get(5) != Some(&"LISTEN") {
            continue;
        }
        let rest = column.and_then(|c| words.get(c..)).unwrap_or_default();
        // The name of a program can have spaces, and its last word then has the number.
        let named = rest.iter().find_map(|w| w.rsplit_once(':')?.1.parse().ok());
        let pid = named.or_else(|| rest.first()?.parse().ok());
        let address = words[3].rsplit_once('.');
        if let (Some(pid), Some((addr, Ok(port)))) = (pid, address.map(|(a, p)| (a, p.parse()))) {
            let l = Listener {
                pid,
                addr: addr.into(),
                port,
            };
            if !out.contains(&l) {
                out.push(l);
            }
        }
    }
    out
}

/// Adds what only the second list knows. The two write some addresses differently, so the program
/// and the port decide.
#[cfg(any(target_os = "macos", test))]
fn merge(mut list: Vec<Listener>, more: Vec<Listener>) -> Vec<Listener> {
    let known: Vec<(u32, u16)> = list.iter().map(|l| (l.pid, l.port)).collect();
    list.extend(more.into_iter().filter(|l| !known.contains(&(l.pid, l.port))));
    list
}

/// Whether macOS opens files with this editor by its name; otherwise it is a program to run.
#[cfg(any(target_os = "macos", test))]
fn is_app_bundle_or_name(editor: &str) -> bool {
    let editor = editor.trim_end_matches('/').to_ascii_lowercase();
    editor.ends_with(".app") || !editor.contains('/')
}

/// `pid` and everything it started, parents first.
pub fn tree(procs: &[Proc], pid: u32) -> Vec<u32> {
    let mut found = vec![pid];
    let mut i = 0;
    while i < found.len() {
        let parent = found[i];
        for p in procs {
            if p.parent == parent && p.pid != 0 && !found.contains(&p.pid) {
                found.push(p.pid);
            }
        }
        i += 1;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, parent: u32) -> Proc {
        Proc {
            pid,
            parent,
            path: PathBuf::new(),
        }
    }

    #[test]
    fn tree_follows_children_and_survives_loops() {
        let procs = [p(1, 0), p(2, 1), p(3, 2), p(4, 9), p(9, 4), p(0, 0)];
        assert_eq!(tree(&procs, 1), [1, 2, 3]);
        assert_eq!(tree(&procs, 4), [4, 9]);
    }

    #[test]
    fn sees_this_process() {
        let me = std::process::id();
        let list = processes(&|_| true);
        let mine = list.iter().find(|p| p.pid == me).expect("own process listed");
        assert!(same_path(
            &mine.path.canonicalize().unwrap(),
            &std::env::current_exe().unwrap().canonicalize().unwrap()
        ));
        assert!(alive(me));
    }

    #[test]
    fn reads_how_a_process_was_started() {
        let (args, cwd) = started_with(std::process::id()).expect("own process readable");
        assert_eq!(args, std::env::args().skip(1).collect::<Vec<_>>());
        assert_eq!(
            cwd.canonicalize().unwrap(),
            std::env::current_dir().unwrap().canonicalize().unwrap()
        );
    }

    /// Checks one pair of paths in both orders.
    #[cfg(unix)]
    fn same(a: &Path, b: &Path) -> bool {
        assert_eq!(same_path(a, b), same_path(b, a));
        same_path(a, b)
    }

    #[test]
    #[cfg(unix)]
    fn links_lead_to_the_same_path() {
        let dir = std::env::temp_dir().join(format!("mserver-same-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("real/sub")).unwrap();
        std::os::unix::fs::symlink(dir.join("real"), dir.join("link")).unwrap();
        assert!(same(&dir.join("real"), &dir.join("link")));
        assert!(same(&dir.join("real/sub"), &dir.join("link/sub/")));
        assert!(!same(&dir.join("real"), &dir.join("real/sub")));
        // Neither exists, but the folders above them do.
        assert!(same(&dir.join("real/new/x"), &dir.join("link/new/x")));
        assert!(!same(&dir.join("real/new"), &dir.join("real/New")));
        assert!(!same(&dir.join("real"), &dir.join("none")));
        // Whether these are one folder depends on the disk.
        assert_eq!(same(&dir.join("real"), &dir.join("REAL")), dir.join("REAL").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    #[cfg(windows)]
    fn capital_letters_do_not_matter() {
        assert!(same_path(Path::new(r"C:\Some\Dir"), Path::new(r"c:\some\dir")));
        assert!(!same_path(Path::new(r"C:\Some\Dir"), Path::new(r"C:\Some")));
    }

    fn sockets(text: &str) -> Vec<(u32, String, u16)> {
        parse_netstat(text)
            .into_iter()
            .map(|l| (l.pid, l.addr, l.port))
            .collect()
    }

    #[test]
    fn netstat_with_program_names() {
        let text = "\
Active Internet connections (including servers)
Proto Recv-Q Send-Q  Local Address          Foreign Address        (state)          rxbytes      txbytes  rhiwat  shiwat          process:pid    state  options           gencnt    flags   flags1 usecnt rtncnt fltrs
tcp4       0      0  127.0.0.1.52011        127.0.0.1.5432         ESTABLISHED         1200          900  408300  146988           Python:901    00102 00000000 0000000000012a3b 00000081 04000900      2      0 000000
tcp4       0      0  127.0.0.1.5432         *.*                    LISTEN                 0            0  131072  131072         postgres:887    00100 00000106 0000000000001b2c 00000000 00000900      1      0 000000
tcp6       0      0  ::1.5432               *.*                    LISTEN                 0            0  131072  131072         postgres:887    00100 00000106 0000000000001b2b 00000000 00000800      1      0 000000
tcp46      0      0  *.7000                 *.*                    LISTEN                 0            0  131072  131072       ControlCe:690    00180 00000006 0000000000001a00 00000000 00000800      1      0 000000
tcp4       0      0  *.7000                 *.*                    LISTEN                 0            0  131072  131072       ControlCe:690    00180 00000006 0000000000001a01 00000000 00000800      1      0 000000
tcp6       0      0  fe80::1%lo0.8080       *.*                    LISTEN                 0            0  131072  131072   Some Helper (x:4321    00100 00000006 0000000000001a02 00000000 00000800      1      0 000000
tcp4       0      0  192.168.1.5.52100      1.2.3.4.443            TIME_WAIT              0            0  131072  131072                 :0      00100 00000006 0000000000001a03 00000000 00000800      1      0 000000
";
        assert_eq!(
            sockets(text),
            [
                (887, "127.0.0.1".into(), 5432),
                (887, "::1".into(), 5432),
                (690, "*".into(), 7000),
                (4321, "fe80::1%lo0".into(), 8080),
            ]
        );
    }

    #[test]
    fn netstat_with_plain_numbers() {
        // With and without the columns for bytes, which came later.
        let old = "\
Active Internet connections (including servers)
Proto Recv-Q Send-Q  Local Address          Foreign Address        (state)     rhiwat shiwat    pid   epid  state    options
tcp4       0      0  *.80                   *.*                    LISTEN      131072 131072     95      0 0x0100 0x00000106
tcp4       0      0  10.0.0.2.50000         1.2.3.4.443            ESTABLISHED 131072 131072    400      0 0x0102 0x00000000
";
        assert_eq!(sockets(old), [(95, "*".into(), 80)]);
        let newer = "\
Proto Recv-Q Send-Q  Local Address          Foreign Address        (state)      rxbytes  txbytes  rhiwat  shiwat    pid   epid state  options
tcp6       0      0  ::1.3306               *.*                    LISTEN             0        0  131072  131072    512      0 00100 00000106
";
        assert_eq!(sockets(newer), [(512, "::1".into(), 3306)]);
        assert!(sockets("").is_empty());
        assert!(sockets("tcp4 0 0 *.80 *.* LISTEN").is_empty());
    }

    #[test]
    fn two_views_of_the_same_sockets() {
        let l = |pid, addr: &str, port| Listener {
            pid,
            addr: addr.into(),
            port,
        };
        let mine = vec![l(5, "127.0.0.1", 9084), l(5, "0.0.0.0", 80), l(6, "0.0.0.0", 80)];
        let all = vec![l(5, "*", 80), l(5, "127.0.0.1", 9084), l(1, "*", 22), l(1, "::1", 22)];
        let got = merge(mine.clone(), all);
        assert_eq!(got[..3], mine);
        assert_eq!(got[3..], [l(1, "*", 22), l(1, "::1", 22)]);
    }

    #[test]
    fn editors_that_are_applications() {
        for e in [
            "TextEdit",
            "Visual Studio Code",
            "/Applications/Sublime Text.app",
            "/Applications/Zed.APP/",
        ] {
            assert!(is_app_bundle_or_name(e), "{e}");
        }
        for e in ["/usr/local/bin/code", "/opt/homebrew/bin/zed", "~/bin/edit"] {
            assert!(!is_app_bundle_or_name(e), "{e}");
        }
    }

    #[test]
    fn sees_a_listening_port() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        assert!(listeners()
            .iter()
            .any(|x| x.port == port && x.pid == std::process::id()));
    }
}
