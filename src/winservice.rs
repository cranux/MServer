//! The optional Windows service that starts the servers with the computer.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum State {
    Missing,
    Stopped,
    Running,
}

#[cfg(not(windows))]
pub fn state() -> State {
    State::Missing
}

#[cfg(windows)]
pub use imp::{install, remove, run, state, stop};

#[cfg(windows)]
mod imp {
    use super::State;
    use anyhow::{bail, Context, Result};
    use mserver_core::{service, sys, Paths, Settings, APP_NAME};
    use std::ffi::OsString;
    use std::io::Write;
    use std::sync::mpsc;
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};
    use windows_service::service::*;
    use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
    use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
    use windows_service::{define_windows_service, service_dispatcher};

    /// LocalService: far fewer rights than the SYSTEM account.
    const ACCOUNT: &str = "NT AUTHORITY\\LocalService";
    const ACCOUNT_SID: &str = "*S-1-5-19";

    fn open(access: ServiceAccess) -> windows_service::Result<Service> {
        ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?.open_service(APP_NAME, access)
    }

    pub fn state() -> State {
        match open(ServiceAccess::QUERY_STATUS).and_then(|s| s.query_status()) {
            Ok(s) if s.current_state == ServiceState::Stopped => State::Stopped,
            Ok(_) => State::Running,
            Err(_) => State::Missing,
        }
    }

    fn icacls(args: &[&str]) -> Result<()> {
        let out = sys::command("icacls.exe").args(args).output()?;
        if !out.status.success() {
            bail!("icacls {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr));
        }
        Ok(())
    }

    pub fn install(paths: &Paths) -> Result<()> {
        paths.prepare()?;
        let exe = std::env::current_exe()?;
        let root = paths.root().to_string_lossy().into_owned();
        icacls(&[&root, "/grant", &format!("{ACCOUNT_SID}:(OI)(CI)M"), "/T", "/C", "/Q"])?;
        icacls(&[&exe.to_string_lossy(), "/grant", &format!("{ACCOUNT_SID}:RX"), "/Q"])?;
        let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CREATE_SERVICE)?;
        let info = ServiceInfo {
            name: APP_NAME.into(),
            display_name: APP_NAME.into(),
            service_type: ServiceType::OWN_PROCESS,
            start_type: ServiceStartType::AutoStart,
            error_control: ServiceErrorControl::Normal,
            executable_path: exe,
            launch_arguments: ["--run-service", "--data", &root].map(OsString::from).to_vec(),
            dependencies: vec![],
            account_name: Some(ACCOUNT.into()),
            account_password: None,
        };
        let s = manager.create_service(&info, ServiceAccess::CHANGE_CONFIG)?;
        let _ = s.set_description("Starts Nginx, PHP, MySQL and other servers chosen in MServer.");
        // Databases need a moment to close when Windows shuts down.
        let _ = s.set_preshutdown_timeout(Duration::from_secs(40));
        Ok(())
    }

    pub fn stop() -> Result<()> {
        let s = open(ServiceAccess::STOP | ServiceAccess::QUERY_STATUS)?;
        if s.query_status()?.current_state == ServiceState::Stopped {
            return Ok(());
        }
        s.stop()?;
        let begun = Instant::now();
        while s.query_status()?.current_state != ServiceState::Stopped {
            if begun.elapsed() > Duration::from_secs(60) {
                bail!("the service does not stop");
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        Ok(())
    }

    pub fn remove(paths: &Paths) -> Result<()> {
        stop()?;
        open(ServiceAccess::DELETE)?.delete()?;
        let root = paths.root().to_string_lossy().into_owned();
        let exe = std::env::current_exe()?;
        // The permissions are harmless; failing to take them back is no reason to stop here.
        let _ = icacls(&[&root, "/remove:g", ACCOUNT_SID, "/T", "/C", "/Q"]);
        let _ = icacls(&[&exe.to_string_lossy(), "/remove:g", ACCOUNT_SID, "/Q"]);
        Ok(())
    }

    static PATHS: OnceLock<Paths> = OnceLock::new();

    define_windows_service!(ffi_main, service_main);

    pub fn run(paths: Paths) -> Result<()> {
        let _ = PATHS.set(paths);
        service_dispatcher::start(APP_NAME, ffi_main).context("this is started by Windows only")
    }

    fn service_main(_: Vec<OsString>) {
        let paths = PATHS.get().expect("set before the dispatcher starts");
        if let Err(e) = serve(paths) {
            note(paths, &format!("{e:#}"));
        }
    }

    fn note(paths: &Paths, text: &str) {
        let log = paths.logs().join("windows-service.log");
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let _ = writeln!(f, "[{secs}] {text}");
        }
    }

    fn serve(paths: &Paths) -> Result<()> {
        let (tx, rx) = mpsc::channel();
        let handle = service_control_handler::register(APP_NAME, move |c| match c {
            ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            ServiceControl::Stop | ServiceControl::Preshutdown => {
                let _ = tx.send(());
                ServiceControlHandlerResult::NoError
            }
            _ => ServiceControlHandlerResult::NotImplemented,
        })?;
        let report = |state, wait: u64| {
            handle.set_service_status(ServiceStatus {
                service_type: ServiceType::OWN_PROCESS,
                current_state: state,
                controls_accepted: if state == ServiceState::Running {
                    ServiceControlAccept::STOP | ServiceControlAccept::PRESHUTDOWN
                } else {
                    ServiceControlAccept::empty()
                },
                exit_code: ServiceExitCode::Win32(0),
                checkpoint: 0,
                wait_hint: Duration::from_secs(wait),
                process_id: None,
            })
        };
        report(ServiceState::StartPending, 30)?;
        let list = service::one_click(paths, &Settings::load(paths)?);
        for (s, e) in service::each(&list, |s| service::start(paths, s)) {
            note(paths, &format!("{}: {e:#}", s.label));
        }
        report(ServiceState::Running, 0)?;
        let _ = rx.recv();
        report(ServiceState::StopPending, 40)?;
        for (s, e) in service::each(&list, service::stop) {
            note(paths, &format!("{}: {e:#}", s.label));
        }
        report(ServiceState::Stopped, 0)?;
        Ok(())
    }
}
