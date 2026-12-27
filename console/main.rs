//! `MServer.com`, which MServer puts beside `MServer.exe` on Windows: the same program for
//! terminals and agents. PowerShell and cmd neither wait for a windowed program nor keep its exit
//! code, so `mserver call ...` typed there runs this first (`.com` comes before `.exe`), and this
//! runs `MServer.exe` on its own input and output and waits for it. Compiled by `build.rs`.

use std::process::{exit, Command, Stdio};

/// What answers in the terminal, as `src/main.rs` decides it.
fn answers_here(args: &[String]) -> bool {
    args.iter().any(|a| {
        ["mcp", "call", "skill"].contains(&a.as_str())
            || (a.starts_with("--") && !["--data", "--restarted", "--background"].contains(&a.as_str()))
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let exe = match std::env::current_exe() {
        Ok(p) => p.with_extension("exe"),
        Err(e) => {
            eprintln!("MServer: {e}");
            exit(1)
        }
    };
    let mut c = Command::new(&exe);
    c.args(&args);
    if !answers_here(&args) {
        // Only the window: the terminal is free again at once.
        let started = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        if let Err(e) = started {
            eprintln!("{}: {e}", exe.display());
            exit(1)
        }
        return;
    }
    match c.status() {
        Ok(s) => exit(s.code().unwrap_or(1)),
        Err(e) => {
            eprintln!("{}: {e}", exe.display());
            exit(1)
        }
    }
}
