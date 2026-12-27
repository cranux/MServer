//! Tries Memcached, and PHP's extension for it, with real software in a data directory of its own.
//!
//!     cargo run -p mserver-core --example memcached -- <new data dir>
//!
//! Everything is downloaded. Memcached gets port 21211, so one that already runs on this computer
//! is left alone.

use anyhow::{bail, ensure, Context, Result};
use mserver_core::{catalog, install, php, service, sys, Paths};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

const PORT: u16 = 21211;
const PHP: &str = "8.4";

fn main() -> Result<()> {
    mserver_core::i18n::set("en");
    sys::init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [root] = args.as_slice() else {
        bail!("usage: memcached <new data dir>")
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

fn run(paths: &Paths, step: &(dyn Fn(&str) + Sync)) -> Result<()> {
    let go = AtomicBool::new(false);
    let fetch = |name: &str| -> Result<catalog::App> {
        let app = catalog::find(name).context("not in the catalog")?;
        install::install(paths, &app, &go, &|_| ()).with_context(|| name.to_string())?;
        ensure!(app.installed(paths), "{name}");
        step(&format!("installed {name} {}", app.version));
        Ok(app)
    };
    let app = std::thread::scope(|s| {
        let php = s.spawn(|| {
            fetch(&format!("PHP-{PHP}"))?;
            let ext = php::extensions().iter().find(|e| e.name == "memcached");
            let ext = ext.context("extension")?;
            php::install_ext(paths, PHP, ext, &go, &|_| ())?;
            ensure!(php::ext_installed(paths, PHP, ext));
            step("installed PHP's extension");
            Ok(())
        });
        let app = fetch("Memcached");
        php.join().unwrap().and(app)
    })?;

    let find = || service::find(paths, &app.name).context("service");
    ensure!(find()?.port == Some(11211));
    let conf = find()?.files[0].1.clone();
    let text = std::fs::read_to_string(&conf)?;
    std::fs::write(
        &conf,
        text.replace("-p 11211", &format!("-p {PORT}"))
            .replace("-m 64", "-m 77"),
    )?;
    let s = find()?;
    ensure!(s.port == Some(PORT), "{:?}", s.port);

    for run in 1..=2 {
        service::start(paths, &s)?;
        let pid = service::pid(&s).context("not running")?;
        let mine: Vec<_> = sys::listeners().into_iter().filter(|l| l.pid == pid).collect();
        ensure!(
            mine.len() == 1 && mine[0].port == PORT && mine[0].addr == "127.0.0.1",
            "{mine:?}"
        );
        let settings = ask("stats settings\r\n")?;
        ensure!(settings.contains(&format!("maxbytes {}", 77 << 20)), "{settings}");
        // Nothing survives a restart.
        ensure!(ask("get a\r\n")? == "END\r\n", "run {run}");
        ensure!(ask("set a 0 0 5\r\nhello\r\n")? == "STORED\r\n");
        let said = php_says(paths, "$m->set('b', ['x' => 1]); echo $m->get('a'), $m->get('b')['x'];")?;
        ensure!(said == "hello1", "{said}");
        step(&format!("run {run}: it answers, and PHP reads and writes"));
        let begun = Instant::now();
        service::stop(&s)?;
        ensure!(!sys::alive(pid) && service::pid(&s).is_none(), "still running");
        step(&format!("stopped in {:.1} s", begun.elapsed().as_secs_f32()));
    }

    std::fs::write(&conf, text.replace("-c 1024", "-c nonsense"))?;
    let e = service::start(paths, &find()?).expect_err("a wrong option").to_string();
    step(&format!("a wrong option: {}", e.replace('\n', " | ")));
    std::fs::write(&conf, text)?;

    install::uninstall(paths, &app, &|_| ())?;
    ensure!(service::find(paths, &app.name).is_none() && conf.exists());
    step("uninstalled; the configuration is kept");
    Ok(())
}

/// Sends something in Memcached's own language and returns the whole answer.
fn ask(what: &str) -> Result<String> {
    let mut c = std::net::TcpStream::connect(("127.0.0.1", PORT))?;
    c.set_read_timeout(Some(Duration::from_secs(5)))?;
    c.write_all(what.as_bytes())?;
    let (mut text, mut part) = (String::new(), [0; 4096]);
    while !["END\r\n", "STORED\r\n", "ERROR\r\n"].iter().any(|e| text.ends_with(e)) {
        let n = c.read(&mut part)?;
        ensure!(n > 0, "it hung up after {text:?}");
        text += &String::from_utf8_lossy(&part[..n]);
    }
    Ok(text)
}

fn php_says(paths: &Paths, code: &str) -> Result<String> {
    let out = sys::command(php::exe(paths, PHP)?)
        .arg("-c")
        .arg(php::ini_path(paths, PHP))
        .arg("-r")
        .arg(format!(
            "$m = new Memcached; $m->addServer('127.0.0.1', {PORT}); {code}"
        ))
        .output()?;
    let text = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    Ok(text.trim().into())
}
