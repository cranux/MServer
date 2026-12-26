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

/// Compares paths the way the platform's file system does.
pub fn same_path(a: &Path, b: &Path) -> bool {
    a == b || a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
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

    #[test]
    fn sees_a_listening_port() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        assert!(listeners()
            .iter()
            .any(|x| x.port == port && x.pid == std::process::id()));
    }
}
