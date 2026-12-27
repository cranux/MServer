//! Lets AI agents control MServer through the Model Context Protocol.
//!
//! The server lives in the running program, so that what an agent does goes the way a click does
//! and shows in the window at once. It listens on this computer only and wants a token.
//! `mserver mcp` connects an agent that speaks MCP on its standard input and output, and starts
//! MServer when it is not running; `mserver call` does one thing, for agents that only run
//! commands.

mod bridge;
mod http;
mod mcp;
mod tools;

pub use bridge::{call, claude_skills, place_console, skill_command, stdio, write_skill};

use crate::app::{lock, Ctx};
use mserver_core::{msg, paths::slash};
use std::collections::{HashMap, HashSet};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Where the protocol is spoken; `/health` only tells who answers.
pub const ENDPOINT: &str = "/mcp";

struct Server {
    port: u16,
    token: String,
    stop: Arc<AtomicBool>,
}

static SERVER: Mutex<Option<Server>> = Mutex::new(None);
/// Why the server is not listening although it should, for the settings page.
static PROBLEM: Mutex<String> = Mutex::new(String::new());

pub fn problem() -> String {
    lock(&PROBLEM).clone()
}

/// A token nobody can guess.
pub fn new_token() -> anyhow::Result<String> {
    let mut b = [0u8; 24];
    mserver_core::sys::random_bytes(&mut b)?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// Starts, moves or ends the server as the settings say.
pub fn apply(ctx: &Ctx) {
    let s = ctx.settings();
    let want = (s.agent_enabled && !s.agent_token.is_empty()).then(|| (s.agent_port, s.agent_token.clone()));
    let mut current = lock(&SERVER);
    if let Some(c) = current.as_ref() {
        if want.as_ref() == Some(&(c.port, c.token.clone())) {
            return;
        }
        c.stop.store(true, Ordering::Relaxed);
        // `accept` waits for somebody; this is somebody.
        let _ = TcpStream::connect_timeout(&([127, 0, 0, 1], c.port).into(), Duration::from_millis(500));
        *current = None;
    }
    *lock(&PROBLEM) = String::new();
    let Some((port, token)) = want else { return };
    // The previous one may need a moment to let go of the port.
    let mut bound = TcpListener::bind(("127.0.0.1", port));
    for _ in 0..10 {
        if bound.is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
        bound = TcpListener::bind(("127.0.0.1", port));
    }
    match bound {
        Ok(listener) => {
            let stop = Arc::new(AtomicBool::new(false));
            let server = Server {
                port,
                token: token.clone(),
                stop: stop.clone(),
            };
            let ctx = ctx.clone();
            std::thread::spawn(move || accept(ctx, listener, token, stop));
            *current = Some(server);
        }
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            *lock(&PROBLEM) = msg!(
                "端口 {} 已被其他程序占用，请换一个",
                "Port {} is taken by another program; choose another one",
                "Le port {} est pris par un autre programme ; choisissez-en un autre",
                port
            )
        }
        Err(e) => {
            *lock(&PROBLEM) = msg!(
                "端口 {} 无法使用：{}",
                "Port {} cannot be used: {}",
                "Le port {} est inutilisable : {}",
                port,
                e
            )
        }
    }
}

fn accept(ctx: Ctx, listener: TcpListener, token: String, stop: Arc<AtomicBool>) {
    let token: Arc<str> = token.into();
    for stream in listener.incoming() {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let Ok(stream) = stream else {
            // Such as too many open files, which can pass.
            std::thread::sleep(Duration::from_millis(200));
            continue;
        };
        let (ctx, token) = (ctx.clone(), token.clone());
        std::thread::spawn(move || {
            let _ = http::serve(stream, |req| answer(&ctx, &token, req));
        });
    }
}

fn answer(ctx: &Ctx, token: &str, req: &http::Request) -> http::Response {
    // A web page in a browser on this computer must not get in.
    if let Some(origin) = req.header("origin") {
        if !http::is_local_origin(origin) {
            return http::Response::text(403, "Forbidden origin");
        }
    }
    if !req.header("host").is_some_and(http::is_local_host) {
        return http::Response::text(403, "Forbidden host");
    }
    match (req.method.as_str(), req.path.split('?').next().unwrap_or_default()) {
        ("GET", "/health") => http::Response::json(
            200,
            &serde_json::json!({
                "app": mserver_core::APP_NAME,
                "version": env!("CARGO_PKG_VERSION"),
                "data_dir": slash(ctx.paths.root()),
            }),
        ),
        (_, ENDPOINT) if !http::bearer_is(req, token) => {
            let mut r = http::Response::text(401, "A valid token is needed");
            r.headers.push(("WWW-Authenticate", "Bearer".into()));
            r
        }
        ("POST", ENDPOINT) => {
            let run = |name: &str, args: &serde_json::Value| tools::call(ctx, name, args);
            match mcp::answer(&req.body, &run) {
                Some(v) => http::Response::json(200, &v),
                None => http::Response::empty(202),
            }
        }
        (_, ENDPOINT) => {
            // No stream of messages from here: every answer comes with its request.
            let mut r = http::Response::text(405, "Method not allowed");
            r.headers.push(("Allow", "POST".into()));
            r
        }
        _ => http::Response::text(404, "Not found"),
    }
}

// ---- jobs an agent waits for ---------------------------------------------------------------

/// How a job that takes long ended.
#[derive(Clone)]
pub struct Outcome {
    pub ok: bool,
    pub text: String,
    pub at: Instant,
}

static OUTCOMES: Mutex<Vec<(String, Outcome)>> = Mutex::new(vec![]);
/// Jobs an agent started: it hears of their failure, so the window need not tell anyone.
static ASKED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// Called at the end of every job. Returns whether an agent started it, and so hears how it went.
pub fn done<T>(job: &str, r: &anyhow::Result<T>) -> bool {
    let outcome = Outcome {
        ok: r.is_ok(),
        text: match r {
            Ok(_) => String::new(),
            Err(e) => format!("{e:#}"),
        },
        at: Instant::now(),
    };
    {
        let mut list = lock(&OUTCOMES);
        list.retain(|(n, o)| n != job && o.at.elapsed() < Duration::from_secs(3600));
        list.push((job.into(), outcome));
        let extra = list.len().saturating_sub(50);
        list.drain(..extra);
    }
    lock(&ASKED).as_mut().is_some_and(|s| s.remove(job))
}

/// Forgets how a job ended before, as it is about to start again, on an agent's behalf.
fn asked(job: &str) {
    lock(&OUTCOMES).retain(|(n, _)| n != job);
    lock(&ASKED).get_or_insert_with(HashSet::new).insert(job.into());
}

fn outcome(job: &str) -> Option<Outcome> {
    lock(&OUTCOMES).iter().find(|(n, _)| n == job).map(|(_, o)| o.clone())
}

fn outcomes() -> Vec<(String, Outcome)> {
    lock(&OUTCOMES).clone()
}

/// Waits until the job ends, at most `seconds`.
fn wait(ctx: &Ctx, job: &str, seconds: u64) -> Option<Outcome> {
    let until = Instant::now() + Duration::from_secs(seconds);
    loop {
        if let Some(o) = outcome(job) {
            if !lock(&ctx.jobs).contains_key(job) {
                return Some(o);
            }
        }
        if Instant::now() >= until {
            return None;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Runs `f` on the interface thread and returns what it returns, as the pages' functions expect.
fn on_ui<R: Send + 'static>(ctx: &Ctx, f: impl FnOnce(&Ctx) -> R + Send + 'static) -> anyhow::Result<R> {
    let (tx, rx) = std::sync::mpsc::channel();
    crate::app::on_ui(ctx, move |ctx, _, _| {
        let _ = tx.send(f(ctx));
    });
    rx.recv_timeout(Duration::from_secs(20))
        .map_err(|_| anyhow::anyhow!("MServer's window did not answer"))
}

/// What the settings page shows about connecting agents.
pub struct Connection {
    /// The command that every MCP client can start.
    pub command: String,
    /// The same in the `mcpServers` form most clients read; agents with a form of their own can
    /// be given it to add themselves.
    pub json: String,
    pub url: String,
    pub http_json: String,
}

pub fn connection(ctx: &Ctx) -> Connection {
    let exe = std::env::current_exe().unwrap_or_default();
    let exe = exe.display().to_string();
    let s = ctx.settings();
    // A data folder of its own has to be named; the usual one is found by the program itself.
    let mut args = vec!["mcp".to_string()];
    let usual = mserver_core::Paths::detect().ok();
    if usual.is_none_or(|u| !mserver_core::sys::same_path(u.root(), ctx.paths.root())) {
        args.extend(["--data".into(), ctx.paths.root().display().to_string()]);
    }
    let quote = |a: &str| {
        // Quoted backslashes stay as they are in bash too, not only in PowerShell and cmd.
        if a.contains([' ', '"', '\'', '\\']) || a.is_empty() {
            format!("\"{}\"", a.replace('"', "\\\""))
        } else {
            a.to_string()
        }
    };
    let line = std::iter::once(exe.as_str())
        .chain(args.iter().map(String::as_str))
        .map(quote)
        .collect::<Vec<_>>()
        .join(" ");
    let url = format!("http://127.0.0.1:{}{ENDPOINT}", s.agent_port);
    let mut servers = HashMap::new();
    servers.insert("mserver", serde_json::json!({ "command": exe, "args": args }));
    let json = serde_json::to_string_pretty(&serde_json::json!({ "mcpServers": servers })).unwrap_or_default();
    let http_json = serde_json::to_string_pretty(&serde_json::json!({
        "mcpServers": { "mserver": {
            "type": "http",
            "url": url,
            "headers": { "Authorization": format!("Bearer {}", s.agent_token) },
        } }
    }))
    .unwrap_or_default();
    Connection {
        command: line,
        json,
        url,
        http_json,
    }
}
