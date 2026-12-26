//! A click on the Dock icon brings back a window that was closed.
//!
//! macOS asks the application's delegate, which belongs to winit and does not answer that
//! question, so the method is added to its class.

use objc2::runtime::{AnyObject, Bool, Imp, Sel};
use objc2::{class, msg_send, sel};
use std::sync::OnceLock;

static REOPEN: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Runs on the main thread, called by macOS.
unsafe extern "C-unwind" fn should_handle_reopen(
    _this: *mut AnyObject,
    _cmd: Sel,
    _app: *mut AnyObject,
    _has_visible_windows: Bool,
) -> Bool {
    if let Some(f) = REOPEN.get() {
        f();
    }
    // And what macOS does by itself.
    Bool::YES
}

/// AppKit may look up what a delegate answers only when it is set, so it is set once more.
///
/// # Safety
///
/// On the main thread, with the `NSApplication` and its present delegate.
unsafe fn ask_again(app: &AnyObject, delegate: &AnyObject) {
    let delegate = std::ptr::from_ref(delegate).cast_mut();
    // SAFETY: the caller passes a live object. The application does not own its delegate, so it is
    // kept alive here while it is not set.
    let delegate = unsafe { objc2::ffi::objc_retain(delegate) };
    // SAFETY: `setDelegate:` takes an object or nil and returns nothing. No event is handled
    // between the two calls, as this is the main thread.
    unsafe {
        let _: () = msg_send![app, setDelegate: std::ptr::null_mut::<AnyObject>()];
        let _: () = msg_send![app, setDelegate: delegate];
    }
    // SAFETY: undoes the `objc_retain` above. winit still owns the delegate.
    unsafe { objc2::ffi::objc_release(delegate) };
}

/// `f` is called for every click on the icon, also while the window is open. Only works once the
/// first window was made, as that is when winit sets its delegate.
pub fn on_reopen(f: impl Fn() + Send + Sync + 'static) {
    if REOPEN.set(Box::new(f)).is_err() {
        return;
    }
    // BOOL is another type on Intel.
    let types = if cfg!(target_arch = "aarch64") {
        c"B@:@B"
    } else {
        c"c@:@c"
    };
    // SAFETY: called on the main thread, and the function has the signature that AppKit
    // documents for this selector.
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let Some(app) = app.as_ref() else { return };
        let delegate: *mut AnyObject = msg_send![app, delegate];
        let Some(delegate) = delegate.as_ref() else { return };
        // Does nothing if winit ever has such a method itself.
        let added = objc2::ffi::class_addMethod(
            std::ptr::from_ref(delegate.class()).cast_mut(),
            sel!(applicationShouldHandleReopen:hasVisibleWindows:),
            std::mem::transmute::<unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, Bool) -> Bool, Imp>(
                should_handle_reopen,
            ),
            types.as_ptr(),
        );
        if added.as_bool() {
            ask_again(app, delegate);
        }
    }
}
