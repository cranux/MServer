//! Tries TaskBoard, as this build has it, in a data directory of its own.
//!
//!     pnpm --dir taskboard install && pnpm --dir taskboard bundle
//!     cargo run -p mserver-core --example taskboard -- <new data dir>
//!
//! Nothing is downloaded; this computer needs a Node, 22 or newer. TaskBoard gets port 23777, so
//! one that already runs on this computer is left alone.

use anyhow::{bail, ensure, Context, Result};
use mserver_core::{catalog, install, node, service, sys, taskboard, Paths};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

const PORT: u16 = 23777;

fn main() -> Result<()> {
    mserver_core::i18n::set("en");
    sys::init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [root] = args.as_slice() else {
        bail!("usage: taskboard <new data dir>")
    };
    ensure!(!Path::new(root).exists(), "{root} already exists");
    let paths = Paths::new(std::path::absolute(root)?);
    let t = Instant::now();
    let result = run(&paths, &|s| println!("[{:5.1}s] {s}", t.elapsed().as_secs_f32()));
    for s in service::all(&paths) {
        let _ = service::stop(&s);
    }
    result?;
    println!("ALL OK");
    Ok(())
}

/// The status and text for a request; every request has a connection of its own.
fn http(method: &str, path: &str, token: &str, body: &str) -> Result<(u16, String)> {
    let mut s = TcpStream::connect(("127.0.0.1", PORT))?;
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    write!(
        s,
        "{method} {path} HTTP/1.1\r\nHost: localhost:{PORT}\r\nAuthorization: Bearer {token}\r\n\
         Accept: application/json, text/event-stream\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    let mut answer = vec![];
    s.read_to_end(&mut answer)?;
    let answer = String::from_utf8_lossy(&answer).into_owned();
    let status = answer.split(' ').nth(1).context("status")?.parse()?;
    Ok((status, answer))
}

fn run(paths: &Paths, step: &dyn Fn(&str)) -> Result<()> {
    let app = catalog::find(taskboard::NAME).context("this build has no TaskBoard")?;
    install::install(paths, &app, &AtomicBool::new(false), &|_| ())?;
    ensure!(app.installed(paths));
    step("installed");

    let find = || service::find(paths, taskboard::NAME).context("service");
    // Nobody has looked for a Node on this computer yet, as right after MServer's first start.
    ensure!(!find()?.exe.is_file() && node::config(paths)?.others.is_empty());
    std::fs::create_dir_all(paths.taskboard())?;
    let conf = paths.taskboard().join("config.json");
    std::fs::write(&conf, format!(r#"{{"token":"web","mcpToken":"mcp","port":{PORT}}}"#))?;

    service::start(paths, &find()?)?;
    let first = service::pid(&find()?).context("not running")?;
    step(&format!("found {} and started as {first}", find()?.exe.display()));
    ensure!(taskboard::page(paths)? == format!("http://localhost:{PORT}/?token=web"));

    let (status, page) = http("GET", "/", "", "")?;
    ensure!(status == 200 && page.contains("<div id=\"root\">"), "{page}");
    let script = page
        .split('"')
        .find(|p| p.starts_with("/assets/") && p.ends_with(".js"));
    let (status, script) = http("GET", script.context("script")?, "", "")?;
    ensure!(status == 200 && script.contains("javascript") && script.len() > 100_000);
    ensure!(http("GET", "/api/projects", "wrong", "")?.0 == 401);
    let (status, made) = http("POST", "/api/tasks", "web", r#"{"project":"p","title":"First task"}"#)?;
    ensure!(status == 201 || status == 200, "{made}");
    step("the page, its script and the REST interface work");

    let call =
        r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_tasks","arguments":{"project":"p"}}}"#;
    ensure!(http("POST", "/mcp", "web", call)?.0 == 401);
    let (status, tasks) = http("POST", "/mcp", "mcp", call)?;
    ensure!(status == 200 && tasks.contains("First task"), "{tasks}");
    step("MCP works");

    let log = std::fs::read_to_string(paths.logs().join("TaskBoard.out.log"))?;
    let settings: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&conf)?)?;
    let password = settings["backupPassword"].as_str().context("backupPassword")?;
    ensure!(
        log.contains("TaskBoard") && !log.contains(password) && !log.contains("token"),
        "{log}"
    );
    step("the log has no secrets");

    // Another Node is chosen while it runs.
    let mut other = find()?;
    other.exe = Path::new("elsewhere").join(node::choose::exe_name("node"));
    ensure!(service::pid(&other) == Some(first), "only known by its Node");

    // As after an update of MServer: what is unpacked is not what this build has.
    let main = app.install_dir(paths).join("server/dist/main.js");
    let good = std::fs::read(&main)?;
    std::fs::write(&main, "process.exit(1)")?;
    std::fs::write(app.install_dir(paths).join(".bundle"), "older")?;
    service::restart(paths, &find()?)?;
    let second = service::pid(&find()?).context("not running after the update")?;
    ensure!(second != first && std::fs::read(&main)? == good);
    ensure!(http("GET", "/api/projects", "web", "")?.1.contains("\"p\""));
    step("a restart brings it up to date and keeps the tasks");

    install::uninstall(paths, &app, &|_| ())?;
    ensure!(!app.installed(paths) && !sys::alive(second) && paths.taskboard().join("taskboard.db").is_file());
    step("uninstalled; the tasks stay");
    Ok(())
}
