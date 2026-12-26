//! One window per data directory: starting MServer again shows the one already open.

use std::path::Path;

#[cfg(windows)]
pub struct Instance(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
unsafe impl Send for Instance {}

#[cfg(windows)]
impl Instance {
    /// `None` if another one runs; it has then been asked to come forward.
    pub fn acquire(root: &Path, wait: bool) -> Option<Self> {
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
                    AllowSetForegroundWindow(ASFW_ANY);
                    SetEvent(e);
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

/// On macOS the system itself opens an application only once.
#[cfg(not(windows))]
pub struct Instance;

#[cfg(not(windows))]
impl Instance {
    pub fn acquire(_: &Path, _: bool) -> Option<Self> {
        Some(Self)
    }
    pub fn on_open(self, _: impl Fn() + Send + 'static) {}
}
