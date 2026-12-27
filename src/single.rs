//! One window per data directory: starting MServer again shows the one already open.

use std::path::Path;

#[cfg(windows)]
pub struct Instance(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
unsafe impl Send for Instance {}

#[cfg(windows)]
impl Instance {
    /// `None` if another one runs; with `knock` it has then been asked to come forward.
    pub fn acquire(root: &Path, wait: bool, knock: bool) -> Option<Self> {
        use std::hash::{Hash, Hasher};
        use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
        use windows_sys::Win32::System::Threading::{CreateEventW, CreateMutexW, SetEvent};
        use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
        let mut h = std::hash::DefaultHasher::new();
        root.to_string_lossy().to_lowercase().hash(&mut h);
        let name = mserver_core::sys::wide(format!("Local\\MServer-{:016x}", h.finish()));
        // After "Restart MServer" the old one needs a moment to leave.
        let mut tries = if wait { 50 } else { 1 };
        loop {
            unsafe {
                let e = CreateEventW(std::ptr::null(), 0, 0, name.as_ptr());
                if !e.is_null() && GetLastError() != ERROR_ALREADY_EXISTS {
                    // The installer looks for this name; it lives as long as the program.
                    CreateMutexW(std::ptr::null(), 0, mserver_core::sys::wide("MServer-window").as_ptr());
                    return Some(Self(e));
                }
                tries -= 1;
                if tries == 0 {
                    if knock {
                        AllowSetForegroundWindow(ASFW_ANY);
                        SetEvent(e);
                    }
                    CloseHandle(e);
                    return None;
                }
                CloseHandle(e);
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }

    pub fn on_open(self, f: impl Fn() + Send + 'static) {
        use windows_sys::Win32::System::Threading::{WaitForSingleObject, INFINITE};
        std::thread::spawn(move || {
            let me = self;
            while unsafe { WaitForSingleObject(me.0, INFINITE) } == 0 {
                f();
            }
        });
    }
}

/// macOS itself opens an application only once, but not from a terminal, nor a second copy of it.
#[cfg(not(windows))]
pub struct Instance {
    /// The data directory, locked. The system lets go of it however this program ends.
    _lock: Option<std::fs::File>,
    /// Others knock here.
    door: Option<std::os::unix::net::UnixListener>,
    path: std::path::PathBuf,
}

#[cfg(not(windows))]
impl Instance {
    /// `None` if another one runs; with `knock` it has then been asked to come forward.
    pub fn acquire(root: &Path, wait: bool, knock: bool) -> Option<Self> {
        use std::hash::{Hash, Hasher};
        use std::io::Write;
        use std::os::unix::net::{UnixListener, UnixStream};
        // A directory that cannot be used is not made; that is reported later.
        if mserver_core::Paths::new(root).check().is_ok() {
            let _ = std::fs::create_dir_all(root);
        }
        let mut h = std::hash::DefaultHasher::new();
        root.canonicalize().unwrap_or_else(|_| root.into()).hash(&mut h);
        let path = mserver_core::paths::temp_socket(&format!("mserver-inst-{:016x}.sock", h.finish()));
        let lock = std::fs::File::open(root).ok();
        // After "Restart MServer" the old one needs a moment to leave.
        let mut tries = if wait { 50 } else { 1 };
        while let Some(Err(std::fs::TryLockError::WouldBlock)) = lock.as_ref().map(std::fs::File::try_lock) {
            tries -= 1;
            if tries == 0 {
                if !knock {
                    return None;
                }
                match UnixStream::connect(&path) {
                    // Being there says it all; the other side may have hung up by now.
                    Ok(mut s) => drop(s.write_all(b"show")),
                    // macOS clears its temporary folder now and then. It also knows what runs.
                    Err(_) => mserver_core::sys::to_front(),
                }
                return None;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        // Whatever is there was left behind by one that has ended.
        let _ = std::fs::remove_file(&path);
        Some(Self {
            _lock: lock,
            door: UnixListener::bind(&path).ok(),
            path,
        })
    }

    pub fn on_open(self, f: impl Fn() + Send + 'static) {
        std::thread::spawn(move || {
            let me = self;
            for knock in me.door.iter().flat_map(|d| d.incoming()) {
                match knock {
                    Ok(_) => f(),
                    // Such as too many open files, which can pass.
                    Err(_) => std::thread::sleep(std::time::Duration::from_secs(1)),
                }
            }
            // The lock has to last as long as the program.
            loop {
                std::thread::park();
            }
        });
    }
}

#[cfg(not(windows))]
impl Drop for Instance {
    fn drop(&mut self) {
        if self.door.is_some() {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_second_one_calls_the_first() {
        let dir = |n: &str| std::env::temp_dir().join(format!("mserver-single-{n}-{}", std::process::id()));
        let (a, b) = (dir("a"), dir("b"));
        let first = Instance::acquire(&a, false, true).expect("nobody else is there");
        let other = Instance::acquire(&b, false, true).expect("another data directory");
        let (called, calls) = std::sync::mpsc::channel();
        first.on_open(move || called.send(()).unwrap());
        for _ in 0..2 {
            assert!(Instance::acquire(&a, false, true).is_none());
            calls
                .recv_timeout(std::time::Duration::from_secs(5))
                .expect("the first one is told");
        }
        // One that has ended does not stand in the way.
        #[cfg(not(windows))]
        {
            drop(other);
            assert!(Instance::acquire(&b, false, true).is_some());
        }
        #[cfg(windows)]
        let _ = other;
        for d in [a, b] {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}
