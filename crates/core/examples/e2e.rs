//! Walks through the whole product with real software, in a data directory of its own.
//!
//!     cargo run -p mserver-core --example e2e -- <new data dir> <folder with official archives> [cert key]
//!
//! It uses ports 80 and 888 for Nginx and moves MySQL and Redis to 13306 and 16379, so servers
//! that already run on this computer are left alone.

use anyhow::{bail, ensure, Context, Result};
use mserver_core::{envvar, install, mysql, nginx, php, service, Paths, Settings};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

fn http(url: &str, host: &str) -> Result<(u16, String)> {
    use std::io::{Read, Write};
    let (addr, path) = url.split_once('/').unwrap_or((url, ""));
    let mut s = std::net::TcpStream::connect(addr)?;
    s.set_read_timeout(Some(std::time::Duration::from_secs(20)))?;
    write!(s, "GET /{path} HTTP/1.0\r\nHost: {host}\r\n\r\n")?;
    let mut b = vec![];
    s.read_to_end(&mut b)?;
    let t = String::from_utf8_lossy(&b).into_owned();
    let code = t
        .split(' ')
        .nth(1)
        .and_then(|c| c.parse().ok())
        .context("status line")?;
    Ok((code, t))
}

fn replace(file: &Path, from: &str, to: &str) -> Result<()> {
    let t = std::fs::read_to_string(file)?;
    ensure!(t.contains(from), "{} lacks {from}", file.display());
    Ok(std::fs::write(file, t.replace(from, to))?)
}

fn main() -> Result<()> {
    mserver_core::i18n::set("en");
    mserver_core::sys::init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [root, archives, tls @ ..] = args.as_slice() else {
        bail!("usage: e2e <new data dir> <archives> [cert key]")
    };
    ensure!(!Path::new(root).exists(), "{root} already exists");
    let paths = Paths::new(root);
    let result = run(&paths, Path::new(archives), tls);
    // Never leave servers behind, whatever happened.
    for s in service::all(&paths) {
        let _ = service::stop(&s);
    }
    result?;
    println!("ALL OK");
    Ok(())
}

fn run(paths: &Paths, archives: &Path, tls: &[String]) -> Result<()> {
    let t0 = Instant::now();
    let step = |s: &str| println!("[{:6.1}s] {s}", t0.elapsed().as_secs_f32());

    let mut files: Vec<PathBuf> = std::fs::read_dir(archives)?.flatten().map(|e| e.path()).collect();
    files.sort();
    // All at once, as an impatient user would.
    std::thread::scope(|s| {
        let jobs: Vec<_> = files
            .iter()
            .map(|f| {
                s.spawn(move || {
                    let app = install::install_file(paths, f, &|_| ())?;
                    println!("[{:6.1}s] installed {}", t0.elapsed().as_secs_f32(), app.name);
                    anyhow::Ok(())
                })
            })
            .collect();
        jobs.into_iter().try_for_each(|j| j.join().unwrap())
    })?;
    ensure!(
        install::install_file(paths, &files[0], &|_| ()).is_err(),
        "installing twice must fail"
    );

    let get = |n: &str| service::find(paths, n).with_context(|| n.to_string());

    // Occupied ports are reported, never freed behind the user's back.
    let squatter = std::net::TcpListener::bind("127.0.0.1:16379")?;
    replace(&paths.etc().join("redis-8.12/redis.conf"), "port 6379", "port 16379")?;
    let e = service::start(paths, &get("Redis-8.12")?).expect_err("port is taken");
    let p = e.downcast_ref::<service::PortInUse>().context("PortInUse expected")?;
    ensure!(p.pid == std::process::id() && p.port == 16379, "{p}");
    drop(squatter);
    step("a port conflict names the program");

    replace(&mysql::conf_path(paths, "8.4"), "port = 3306", "port = 13306")?;
    let settings = Settings {
        one_click: vec![
            "Nginx".into(),
            "PHP-FPM".into(),
            "MySQL-8.4".into(),
            "Redis-8.12".into(),
        ],
        ..Default::default()
    };
    let list = service::one_click(paths, &settings);
    ensure!(
        list.len() == 4,
        "one-click should find 4 services: {:?}",
        list.iter().map(|s| &s.name).collect::<Vec<_>>()
    );
    let bad = service::each(&list, |s| service::start(paths, s));
    ensure!(bad.is_empty(), "start: {bad:?}");
    ensure!(service::pids(&list).iter().all(Option::is_some), "all running");
    step("one-click start");

    let (code, body) = http("127.0.0.1:80/index.php", "localhost")?;
    ensure!(code == 200 && body.contains("PHP Version 8.4"), "phpinfo: {code}");
    ensure!(body.contains("FPM") || body.contains("CGI/FastCGI"), "FastCGI");
    let (code, body) = http("127.0.0.1:888/index.php", "localhost")?;
    ensure!(code == 200 && body.contains("phpMyAdmin"), "phpMyAdmin: {code}");
    step("PHP page and phpMyAdmin are served");

    let db = |password: &str| -> Result<String> {
        let f = paths.www().join("localhost/db.php");
        std::fs::write(&f, format!("<?php mysqli_report(0); $c=@mysqli_connect('127.0.0.1','root','{password}','',13306); echo $c ? 'OK '.mysqli_get_server_info($c) : 'NO '.mysqli_connect_error();"))?;
        Ok(http("127.0.0.1:80/db.php", "localhost")?.1)
    };
    ensure!(db("root")?.contains("OK 8.4"), "login: {}", db("root")?);
    mysql::reset_password(paths, "8.4", "it's\\\\new")?;
    ensure!(
        service::pid(&get("MySQL-8.4")?).is_some(),
        "MySQL runs again after the reset"
    );
    ensure!(
        db("it\\'s\\\\\\\\new")?.contains("OK 8.4"),
        "new password: {}",
        db("it\\'s\\\\\\\\new")?
    );
    ensure!(db("root")?.contains("NO "), "old password must stop working");
    step("MySQL login and password reset");

    let site = nginx::Site {
        name: "shop.test".into(),
        aliases: "www.shop.test".into(),
        port: 80,
        root: paths.www().join("my shop").display().to_string(),
        php: "8.4".into(),
        ..Default::default()
    };
    let mut site = nginx::add(paths, &site)?;
    std::fs::write(
        paths.www().join("my shop/index.php"),
        "<?php echo 'shop:', $_SERVER['REQUEST_URI'], ':', $_SERVER['PATH_INFO'] ?? '';",
    )?;
    nginx::set_rewrite(paths, &site.conf, &nginx::rewrite_templates(paths)[0].1)?;
    service::reload_nginx(paths)?;
    let page = |host: &str, path: &str| -> Result<String> {
        // A reload takes effect a moment after the signal.
        std::thread::sleep(std::time::Duration::from_millis(700));
        Ok(http(&format!("127.0.0.1:80/{path}"), host)?.1)
    };
    ensure!(
        page("www.shop.test", "products/1")?.contains("shop:/products/1:"),
        "rewrite: {}",
        page("shop.test", "products/1")?
    );
    ensure!(page("shop.test", "index.php/a/b")?.contains(":/a/b"), "PATH_INFO");
    ensure!(page("shop.test", ".env")?.contains("404"), "hidden files stay hidden");
    step("website with rewrite rules in a folder with a space");

    nginx::set_rewrite(paths, &site.conf, "oops {")?;
    let e = service::reload_nginx(paths).expect_err("broken rules must be reported");
    ensure!(e.to_string().contains("shop.test_80.conf"), "{e}");
    ensure!(
        page("localhost", "index.php")?.contains("PHP Version"),
        "a bad edit must not take the server down"
    );
    nginx::set_rewrite(paths, &site.conf, "")?;
    step("broken rules are reported and the server keeps running");

    if let [cert, key] = tls {
        let ssl = nginx::Ssl {
            enabled: true,
            port: 8443,
            cert: cert.clone(),
            key: key.clone(),
            force: true,
        };
        nginx::set_ssl(paths, &site.conf, &ssl)?;
        service::reload_nginx(paths)?;
        ensure!(
            page("shop.test", "x?y=1")?.contains("Location: https://shop.test:8443/x?y=1"),
            "redirect to HTTPS"
        );
        ensure!(
            service::pid(&get("Nginx")?).is_some() && mserver_core::sys::listeners().iter().any(|l| l.port == 8443)
        );
        nginx::set_ssl(paths, &site.conf, &nginx::Ssl::default())?;
        step("HTTPS with forced redirect");
    }
    site.php = String::new();
    nginx::update(paths, &site)?;
    nginx::remove(paths, &site.conf)?;
    service::reload_nginx(paths)?;

    let redis = php::extensions().iter().find(|e| e.name == "redis").unwrap();
    php::install_ext(paths, "8.4", redis, &AtomicBool::new(false), &|l| {
        println!("          {l}")
    })?;
    ensure!(php::ext_installed(paths, "8.4", redis), "extension file");
    service::restart(paths, &get("PHP-8.4")?)?;
    std::fs::write(
        paths.www().join("localhost/r.php"),
        "<?php $r=new Redis; $r->connect('127.0.0.1',16379); $r->set('k','persisted'); echo $r->get('k');",
    )?;
    ensure!(
        page("localhost", "r.php")?.contains("persisted"),
        "Redis through PHP: {}",
        page("localhost", "r.php")?
    );
    step("PHP extension from PECL talks to Redis");

    let bad = service::each(&list, service::stop);
    ensure!(bad.is_empty(), "stop: {bad:?}");
    ensure!(service::pids(&list).iter().all(Option::is_none), "all stopped");
    let log = std::fs::read_to_string(mysql::log_path(paths, "8.4"))?;
    ensure!(
        log.rfind("Shutdown complete") > log.rfind("ready for connections"),
        "MySQL must shut down cleanly"
    );
    ensure!(
        !log.contains("was not shutdown normally"),
        "InnoDB recovery means an unclean stop"
    );
    ensure!(
        paths.database().join("redis-8.12/dump.rdb").exists(),
        "Redis saves before it stops"
    );
    step("one-click stop, cleanly");

    service::start(paths, &get("Redis-8.12")?)?;
    service::start(paths, &get("PHP-8.4")?)?;
    install::configure_all(paths)?;
    let conf = paths.etc().join("redis-8.12/redis.conf");
    ensure!(
        std::fs::read_to_string(paths.etc().join("redis-8.12/redis.conf"))?.contains("port 6379"),
        "reset"
    );
    // Off the usual ports again at once: another server may own them.
    replace(&mysql::conf_path(paths, "8.4"), "port = 3306", "port = 13306")?;
    step("configuration reset");

    // The file now names a port that belongs to somebody else, who must not hear from us.
    let other = std::net::TcpListener::bind("127.0.0.1:16380")?;
    other.set_nonblocking(true)?;
    replace(&conf, "port 6379", "port 16380")?;
    service::stop(&get("Redis-8.12")?)?;
    ensure!(other.accept().is_err(), "the stop command went to another server");
    let log = std::fs::read_to_string(paths.logs().join("Redis-8.12.out.log"))?;
    ensure!(
        log.contains("User requested shutdown"),
        "Redis must be asked to stop, not killed"
    );
    step("stopping never reaches a stranger on the configured port");
    install::uninstall(paths, &mserver_core::catalog::find("PHP-8.4").unwrap())?;
    ensure!(
        service::find(paths, "PHP-8.4").is_none() && php::ini_path(paths, "8.4").exists(),
        "uninstall keeps settings"
    );
    step("uninstall while running");

    // Launchers only; PATH belongs to the user running this.
    let s = Settings {
        php_cli_version: "8.3".into(),
        ..Default::default()
    };
    envvar::apply(paths, &s)?;
    ensure!(paths.bin().join(if cfg!(windows) { "php.bat" } else { "php" }).exists());
    Ok(())
}
