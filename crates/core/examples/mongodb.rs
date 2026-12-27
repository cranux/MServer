//! Tries MongoDB, and PHP's extensions for it and for Swoole, with real software in a data
//! directory of its own.
//!
//!     cargo run -p mserver-core --example mongodb -- <new data dir> <folder with official archives of MongoDB and PHP>
//!
//! Each MongoDB gets a port from 37017 on, so servers that already run on this computer are left
//! alone. The extensions are downloaded.

use anyhow::{bail, ensure, Context, Result};
use mserver_core::{catalog, install, mongodb, php, service, sys, App, Paths};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

fn main() -> Result<()> {
    mserver_core::i18n::set("en");
    sys::init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [root, archives] = args.as_slice() else {
        bail!("usage: mongodb <new data dir> <archives>")
    };
    ensure!(!Path::new(root).exists(), "{root} already exists");
    let paths = Paths::new(std::path::absolute(root)?);
    let t = Instant::now();
    let result = run(&paths, Path::new(archives), &|s| {
        println!("[{:5.1}s] {s}", t.elapsed().as_secs_f32())
    });
    for s in service::all(&paths) {
        let _ = service::stop(&s);
    }
    result?;
    println!("ALL OK");
    Ok(())
}

/// Does something with all of these at once.
fn each<T: Sync>(list: &[T], f: impl Fn(&T) -> Result<()> + Sync) -> Result<()> {
    std::thread::scope(|s| {
        let jobs: Vec<_> = list.iter().map(|x| s.spawn(|| f(x))).collect();
        jobs.into_iter().try_for_each(|j| j.join().unwrap())
    })
}

fn run(paths: &Paths, archives: &Path, step: &(dyn Fn(&str) + Sync)) -> Result<()> {
    let files: Vec<PathBuf> = std::fs::read_dir(archives)?.flatten().map(|e| e.path()).collect();
    each(&files, |f| {
        let app = install::install_file(paths, f, &|_| ())?;
        step(&format!("installed {} {}", app.name, app.version));
        Ok(())
    })?;
    let here = |f: fn(&App) -> bool| -> Vec<App> {
        let list = catalog::all().into_iter().filter(f);
        list.filter(|a| a.installed(paths)).collect()
    };
    let phps = here(App::is_php);
    let mut servers = vec![];
    for (app, port) in here(App::is_mongodb).into_iter().zip(37017..) {
        let conf = mongodb::conf_path(paths, &app);
        let text = std::fs::read_to_string(&conf)?;
        ensure!(text.contains("port: 27017"), "{text}");
        std::fs::write(&conf, text.replace("port: 27017", &format!("port: {port}")))?;
        servers.push((app, port));
    }
    ensure!(
        !servers.is_empty() && !phps.is_empty(),
        "MongoDB and PHP are both needed"
    );

    each(&phps, |app| {
        for name in ["mongodb", "swoole"] {
            let ext = php::extensions().iter().find(|e| e.name == name).context(name)?;
            php::install_ext(paths, &app.series, ext, &AtomicBool::new(false), &|_| ())?;
            ensure!(php::ext_installed(paths, &app.series, ext), "{name}");
        }
        let said = script(
            paths,
            &app.series,
            r#"Swoole\Coroutine\run(function () {
                $server = new Swoole\Coroutine\Http\Server('127.0.0.1', 0);
                $server->handle('/', fn($q, $r) => $r->end('swoole ' . swoole_version()));
                go(fn() => $server->start());
                $client = new Swoole\Coroutine\Http\Client('127.0.0.1', $server->port);
                $client->get('/');
                echo $client->body;
                $server->shutdown();
            });"#,
        )?;
        ensure!(said.starts_with("swoole ") && said.len() < 20, "{}: {said}", app.name);
        step(&format!("{}: {said} answers over HTTP", app.name));
        Ok(())
    })?;

    each(&servers, |(app, port)| {
        let s = || service::find(paths, &app.name).context("service");
        ensure!(s()?.port == Some(*port));
        let query = |code: &str| {
            let connect = format!("$m = new MongoDB\\Driver\\Manager('mongodb://127.0.0.1:{port}');");
            script(paths, &phps[0].series, &(connect + code))
        };
        for run in 1..=2 {
            service::start(paths, &s()?)?;
            let pid = service::pid(&s()?).context("not running")?;
            ensure!(sys::listeners().iter().any(|l| l.pid == pid && l.port == *port), "port");
            let said = query(
                "$w = new MongoDB\\Driver\\BulkWrite; $w->insert(['a' => 1]); $m->executeBulkWrite('t.c', $w);
                 echo count($m->executeQuery('t.c', new MongoDB\\Driver\\Query([]))->toArray());",
            )?;
            ensure!(said == run.to_string(), "{}: {said} documents in run {run}", app.name);
            let begun = Instant::now();
            service::stop(&s()?)?;
            ensure!(!sys::alive(pid) && service::pid(&s()?).is_none(), "still running");
            let log = std::fs::read_to_string(&s()?.files[1].1)?;
            ensure!(log.contains(r#""exitCode":0"#), "{}: not a clean end", app.name);
            step(&format!(
                "{}: {run} documents, stopped cleanly in {:.1} s",
                app.name,
                begun.elapsed().as_secs_f32()
            ));
        }

        // What goes wrong is said in a way that helps.
        let conf = mongodb::conf_path(paths, app);
        let good = std::fs::read_to_string(&conf)?;
        for (bad, reason) in [
            (good.replace("/database/", "/nowhere/"), "nowhere"),
            (good.replace("  bindIp", " bindIp"), "YAML"),
        ] {
            std::fs::write(&conf, bad)?;
            let e = service::start(paths, &s()?)
                .expect_err("a broken configuration")
                .to_string();
            ensure!(e.contains(reason) && !e.contains("\"msg\""), "{}: {e}", app.name);
            step(&format!("{}: {}", app.name, e.replace('\n', " | ")));
        }
        std::fs::write(&conf, &good)?;

        install::uninstall(paths, app, &|_| ())?;
        ensure!(service::find(paths, &app.name).is_none());
        ensure!(conf.exists() && mongodb::data_dir(paths, app).join("WiredTiger").exists());
        Ok(())
    })?;
    step("uninstalled; configuration and databases are kept");
    Ok(())
}

/// Runs PHP code in a terminal's PHP with the configuration MServer wrote.
fn script(paths: &Paths, series: &str, code: &str) -> Result<String> {
    let out = sys::command(php::exe(paths, series)?)
        .arg("-c")
        .arg(php::ini_path(paths, series))
        .args(["-r", code])
        .output()?;
    let text = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    Ok(text.trim().into())
}
