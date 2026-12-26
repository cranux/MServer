//! Nginx configuration and the websites in it.
//!
//! Each website is one readable file in `vhosts`. MServer only rewrites the marked blocks and
//! the few directives it manages, so changes made by hand elsewhere in the file survive.

use crate::paths::slash;
use crate::settings::write_atomic;
use crate::{catalog, sys, Paths};
use anyhow::{bail, Context, Result};
use regex_lite::Regex;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// macOS may keep ports below 1024 to root, so the defaults there are ones anybody can use.
pub const DEFAULT_HTTP_PORT: u16 = if cfg!(windows) { 80 } else { 8080 };
pub const DEFAULT_HTTPS_PORT: u16 = if cfg!(windows) { 443 } else { 8443 };

/// MServer's default site, named after its port.
pub const LOCALHOST: &str = if cfg!(windows) {
    "localhost_80.conf"
} else {
    "localhost_8080.conf"
};
/// What it was called on every system at first.
const OLD_LOCALHOST: &str = "localhost_80.conf";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Site {
    /// File name in `vhosts`; empty for a site that does not exist yet.
    pub conf: String,
    pub name: String,
    /// Additional domain names, separated by spaces.
    pub aliases: String,
    pub port: u16,
    pub root: String,
    /// Empty for a static site.
    pub php: String,
    pub sync_hosts: bool,
    pub note: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ssl {
    pub enabled: bool,
    pub port: u16,
    pub cert: String,
    pub key: String,
    pub force: bool,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Meta {
    sync_hosts: bool,
    note: String,
}

impl Site {
    pub fn domains(&self) -> Vec<String> {
        std::iter::once(self.name.as_str())
            .chain(self.aliases.split_whitespace())
            .map(String::from)
            .collect()
    }

    fn check(&self) -> Result<()> {
        let plain = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "-._".contains(c));
        if !plain(&self.name) {
            bail!(msg!(
                "域名只能包含字母、数字、- 和 .",
                "A domain name may only contain letters, digits, - and .",
                "Un nom de domaine ne contient que des lettres, chiffres, - et ."
            ));
        }
        if let Some(bad) = self.aliases.split_whitespace().find(|a| !plain(&a.replace('*', "x"))) {
            bail!(msg!(
                "域名无效：{}",
                "Invalid domain name: {}",
                "Nom de domaine invalide : {}",
                bad
            ));
        }
        if self.port == 0 {
            bail!(msg!("端口无效", "Invalid port", "Port invalide"));
        }
        check_path(&self.root)
    }
}

/// These characters mean something to Nginx even inside quotes, or cannot be quoted at all.
fn check_path(p: &str) -> Result<()> {
    if p.trim().is_empty() {
        bail!(msg!("路径不能为空", "The path must not be empty", "Le chemin est vide"));
    }
    if p.contains(['"', '\'', '$', ';', '{', '}', '\n', '\r']) {
        bail!(msg!(
            "路径不能包含 \" ' $ ; {{ }}：{}",
            "The path must not contain \" ' $ ; {{ }}: {}",
            "Le chemin ne doit pas contenir \" ' $ ; {{ }} : {}",
            p
        ));
    }
    Ok(())
}

// ---- marked blocks -------------------------------------------------------------------------

fn markers(name: &str) -> (String, String) {
    (format!("# >>> {name}\n"), format!("# <<< {name}\n"))
}

/// Byte range between the lines of a marked block.
fn block(text: &str, name: &str) -> Option<(usize, usize)> {
    let (open, close) = markers(name);
    let start = text.find(&open)? + open.len();
    let end = start + text[start..].find(&close)?;
    // Keep the closing marker's own indentation out of the block.
    let end = text[..end].rfind('\n').map_or(end, |i| i + 1).max(start);
    Some((start, end))
}

fn get_block<'a>(text: &'a str, name: &str) -> &'a str {
    block(text, name).map_or("", |(a, b)| &text[a..b])
}

fn set_block(text: &str, name: &str, lines: &[String]) -> Result<String> {
    let (a, b) = block(text, name).with_context(|| {
        msg!(
            "站点配置缺少标记 “{}”，无法修改，请直接编辑配置文件",
            "The site's config lost its “{}” markers; please edit the file directly",
            "La configuration du site n'a plus ses repères « {} » ; modifiez le fichier directement",
            name
        )
    })?;
    let body: String = lines.iter().map(|l| format!("    {l}\n")).collect();
    Ok(format!("{}{}{}", &text[..a], body, &text[b..]))
}

fn capture(text: &str, pattern: &str) -> Option<String> {
    Regex::new(pattern)
        .ok()?
        .captures(text)?
        .get(1)
        .map(|m| m.as_str().to_string())
}

/// Replaces the first match without giving `$` in the replacement any meaning.
fn replace_first(text: &str, pattern: &str, with: &str) -> String {
    Regex::new(pattern)
        .unwrap()
        .replace(text, regex_lite::NoExpand(with))
        .into_owned()
}

const NAMES: &str = r"(?m)^\s*server_name\s+([^;]+);";
const ROOT: &str = r#"(?m)^\s*root\s+"?([^";]+)"?\s*;"#;
const META: &str = r"(?m)^# mserver: (\{.*\})$";

// ---- websites ------------------------------------------------------------------------------

fn new_site_text(site: &Site) -> String {
    let id = site.conf.trim_end_matches(".conf");
    let off = if cfg!(windows) { "nul" } else { "/dev/null" };
    format!(
        r#"# mserver: {{}}
server {{
    # >>> listen
    listen {port};
    # <<< listen
    server_name {name};
    root "{root}";
    index index.html index.htm index.php;

    # >>> ssl
    # <<< ssl

    # >>> php
    # <<< php

    include vhosts/rewrite/{id}.conf;

    location ~ /\.(?!well-known) {{
        return 404;
    }}

    location ~* \.(gif|jpe?g|png|webp|svg|ico|bmp|css|js|woff2?)$ {{
        expires 1h;
        access_log off;
        error_log {off};
    }}

    access_log logs/{id}.access.log;
    error_log logs/{id}.error.log;
}}
"#,
        port = site.port,
        name = site.name,
        root = site.root,
    )
}

fn apply(text: &str, site: &Site) -> Result<String> {
    let names = site.domains().join(" ");
    let mut t = replace_first(text, NAMES, &format!("    server_name {names};"));
    t = replace_first(&t, ROOT, &format!("    root \"{}\";", slash(site.root.trim())));
    let php = if site.php.is_empty() {
        vec![]
    } else {
        vec![format!("include php/php-{}.conf;", site.php)]
    };
    t = set_block(&t, "php", &php)?;
    let meta = serde_json::to_string(&Meta {
        sync_hosts: site.sync_hosts,
        note: site.note.trim().into(),
    })?;
    Ok(replace_first(&t, META, &format!("# mserver: {meta}")))
}

fn parse(conf: &str, text: &str) -> Site {
    let names = capture(text, NAMES).unwrap_or_default();
    let mut names = names.split_whitespace();
    let meta: Meta = capture(text, META)
        .and_then(|m| serde_json::from_str(&m).ok())
        .unwrap_or_default();
    Site {
        conf: conf.into(),
        name: names.next().unwrap_or_default().into(),
        aliases: names.collect::<Vec<_>>().join(" "),
        port: capture(text, r"(?m)^\s*listen\s+(?:\S+:)?(\d+)")
            .and_then(|p| p.parse().ok())
            .unwrap_or(0),
        root: capture(text, ROOT).unwrap_or_default().trim().into(),
        php: capture(text, r"(?m)^\s*include\s+php/php-([^;]+)\.conf;").unwrap_or_default(),
        sync_hosts: meta.sync_hosts,
        note: meta.note,
    }
}

pub fn conf_path(paths: &Paths, conf: &str) -> PathBuf {
    paths.vhosts().join(conf)
}

pub fn rewrite_path(paths: &Paths, conf: &str) -> PathBuf {
    paths.vhosts().join("rewrite").join(conf)
}

pub fn access_log(paths: &Paths, conf: &str) -> PathBuf {
    paths.nginx_logs().join(conf.replace(".conf", ".access.log"))
}

pub fn error_log(paths: &Paths, conf: &str) -> PathBuf {
    paths.nginx_logs().join(conf.replace(".conf", ".error.log"))
}

fn read_conf(paths: &Paths, conf: &str) -> Result<String> {
    let p = conf_path(paths, conf);
    // Editors on Windows add CR; the marker search expects plain line ends.
    Ok(std::fs::read_to_string(&p)
        .with_context(|| p.display().to_string())?
        .replace("\r\n", "\n"))
}

pub fn site(paths: &Paths, conf: &str) -> Result<Site> {
    Ok(parse(conf, &read_conf(paths, conf)?))
}

/// MServer's default site, unless it was deleted.
pub fn localhost(paths: &Paths) -> Option<Site> {
    [LOCALHOST, OLD_LOCALHOST].iter().find_map(|c| site(paths, c).ok())
}

/// The port Nginx is expected to answer on.
pub fn default_port(paths: &Paths) -> u16 {
    localhost(paths)
        .map(|s| s.port)
        .filter(|p| *p != 0)
        .unwrap_or(DEFAULT_HTTP_PORT)
}

/// All websites, newest first.
pub fn sites(paths: &Paths) -> Vec<Site> {
    let mut found = vec![];
    for e in std::fs::read_dir(paths.vhosts()).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".conf") {
            continue;
        }
        if let Ok(s) = site(paths, &name) {
            let at = e.metadata().and_then(|m| m.created()).ok();
            found.push((at, s));
        }
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.conf.cmp(&b.1.conf)));
    found.into_iter().map(|f| f.1).collect()
}

fn check_free(paths: &Paths, site: &Site) -> Result<()> {
    let mine = site.domains();
    for other in sites(paths)
        .iter()
        .filter(|o| o.conf != site.conf && o.port == site.port)
    {
        if let Some(d) = other
            .domains()
            .iter()
            .find(|d| mine.iter().any(|m| m.eq_ignore_ascii_case(d)))
        {
            bail!(msg!(
                "{}:{} 已经存在，不能重复",
                "{}:{} already exists",
                "{}:{} existe déjà",
                d,
                site.port
            ));
        }
    }
    Ok(())
}

pub fn add(paths: &Paths, site: &Site) -> Result<Site> {
    let mut site = site.clone();
    site.name = site.name.trim().to_ascii_lowercase();
    site.root = slash(site.root.trim());
    site.check()?;
    site.conf = String::new();
    check_free(paths, &site)?;
    site.conf = format!("{}_{}.conf", site.name, site.port);
    let file = conf_path(paths, &site.conf);
    if file.exists() {
        bail!(
            "{} {}",
            file.display(),
            msg!("已经存在", "already exists", "existe déjà")
        );
    }
    std::fs::create_dir_all(&site.root).with_context(|| site.root.clone())?;
    let rewrite = rewrite_path(paths, &site.conf);
    if !rewrite.exists() {
        write_atomic(&rewrite, b"")?;
    }
    write_atomic(&file, apply(&new_site_text(&site), &site)?.as_bytes())?;
    Ok(site)
}

/// Saves everything except the main domain and the port, which name the file.
pub fn update(paths: &Paths, site: &Site) -> Result<()> {
    site.check()?;
    check_free(paths, site)?;
    std::fs::create_dir_all(site.root.trim()).with_context(|| site.root.clone())?;
    let text = apply(&read_conf(paths, &site.conf)?, site)?;
    write_atomic(&conf_path(paths, &site.conf), text.as_bytes())
}

/// Removes the site's configuration; its files stay where they are.
pub fn remove(paths: &Paths, conf: &str) -> Result<()> {
    std::fs::remove_file(conf_path(paths, conf)).with_context(|| conf.to_string())?;
    let _ = std::fs::remove_file(rewrite_path(paths, conf));
    Ok(())
}

/// Of `domains`, those no website uses any more.
pub fn unused(paths: &Paths, domains: &[String]) -> Vec<String> {
    let used: Vec<String> = sites(paths).iter().flat_map(|s| s.domains()).collect();
    domains
        .iter()
        .filter(|d| !used.iter().any(|u| u.eq_ignore_ascii_case(d)))
        .cloned()
        .collect()
}

/// PHP versions that websites use.
pub fn php_in_use(paths: &Paths) -> Vec<String> {
    let mut v: Vec<_> = sites(paths)
        .into_iter()
        .map(|s| s.php)
        .filter(|p| !p.is_empty())
        .collect();
    v.sort();
    v.dedup();
    v
}

// ---- TLS -----------------------------------------------------------------------------------

pub fn ssl(paths: &Paths, conf: &str) -> Result<Ssl> {
    let text = read_conf(paths, conf)?;
    let port = capture(&text, r"(?m)^\s*listen\s+(\d+)\s+ssl").and_then(|p| p.parse().ok());
    let path = |key: &str| capture(&text, &format!(r#"(?m)^\s*{key}\s+"?([^";]+)"?;"#)).unwrap_or_default();
    Ok(Ssl {
        enabled: port.is_some(),
        port: port.unwrap_or(DEFAULT_HTTPS_PORT),
        cert: path("ssl_certificate"),
        key: path("ssl_certificate_key"),
        force: get_block(&text, "ssl").contains("return 301"),
    })
}

pub fn set_ssl(paths: &Paths, conf: &str, ssl: &Ssl) -> Result<()> {
    let text = read_conf(paths, conf)?;
    let site = parse(conf, &text);
    let mut listen = vec![format!("listen {};", site.port)];
    let mut lines = vec![];
    if ssl.enabled {
        if ssl.port == 0 || ssl.port == site.port {
            bail!(msg!(
                "HTTPS 端口必须和 HTTP 端口不同",
                "The HTTPS port must differ from the HTTP port",
                "Le port HTTPS doit différer du port HTTP"
            ));
        }
        let dir = paths.vhosts().join("ssl").join(&site.name);
        let cert = keep_copy(&ssl.cert, &dir)?;
        let key = keep_copy(&ssl.key, &dir)?;
        listen.push(format!("listen {} ssl;", ssl.port));
        lines.push(format!("ssl_certificate \"{}\";", slash(cert)));
        lines.push(format!("ssl_certificate_key \"{}\";", slash(key)));
        lines.push("ssl_protocols TLSv1.2 TLSv1.3;".into());
        if ssl.force {
            let port = if ssl.port == 443 {
                String::new()
            } else {
                format!(":{}", ssl.port)
            };
            lines.push("if ($scheme = http) {".into());
            lines.push(format!("    return 301 https://$host{port}$request_uri;"));
            lines.push("}".into());
        }
    }
    let text = set_block(&text, "listen", &listen)?;
    let text = set_block(&text, "ssl", &lines)?;
    write_atomic(&conf_path(paths, conf), text.as_bytes())
}

fn keep_copy(file: &str, dir: &Path) -> Result<PathBuf> {
    check_path(file)?;
    let src = Path::new(file.trim());
    let dest = dir.join(src.file_name().context("file name")?);
    if !sys::same_path(Path::new(&slash(src)), Path::new(&slash(&dest))) {
        std::fs::create_dir_all(dir)?;
        std::fs::copy(src, &dest).with_context(|| src.display().to_string())?;
    }
    Ok(dest)
}

// ---- rewrite rules -------------------------------------------------------------------------

const REWRITES: &[(&str, &str)] = &[
    (
        "Laravel",
        "location / {\n    try_files $uri $uri/ /index.php?$query_string;\n}\n",
    ),
    (
        "ThinkPHP",
        "location / {\n    if (!-e $request_filename) {\n        rewrite ^(.*)$ /index.php?s=$1 last;\n    }\n}\n",
    ),
    (
        "WordPress",
        "location / {\n    try_files $uri $uri/ /index.php?$args;\n}\n",
    ),
    (
        "SPA (Vue / React)",
        "location / {\n    try_files $uri $uri/ /index.html;\n}\n",
    ),
];

/// Built-in rules plus `*.conf` files the user puts in `rewrite`.
pub fn rewrite_templates(paths: &Paths) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = REWRITES.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    for e in std::fs::read_dir(paths.nginx_conf().join("rewrite"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let name = e.file_name().to_string_lossy().into_owned();
        if let (Some(n), Ok(text)) = (name.strip_suffix(".conf"), std::fs::read_to_string(e.path())) {
            v.push((n.into(), text));
        }
    }
    v
}

pub fn rewrite(paths: &Paths, conf: &str) -> String {
    std::fs::read_to_string(rewrite_path(paths, conf)).unwrap_or_default()
}

pub fn set_rewrite(paths: &Paths, conf: &str, text: &str) -> Result<()> {
    write_atomic(&rewrite_path(paths, conf), text.as_bytes())
}

// ---- set-up --------------------------------------------------------------------------------

const NGINX_CONF: &str = r#"worker_processes 1;
error_log logs/error.log;
pid logs/nginx.pid;

events {
    worker_connections 1024;
}

http {
    include mime.types;
    default_type application/octet-stream;

    server_names_hash_bucket_size 128;
    client_max_body_size 256m;
    sendfile on;
    keepalive_timeout 60;

    fastcgi_connect_timeout 300;
    fastcgi_send_timeout 300;
    fastcgi_read_timeout 300;
    fastcgi_buffer_size 64k;
    fastcgi_buffers 8 64k;
    fastcgi_busy_buffers_size 128k;

    gzip on;
    gzip_min_length 1k;
    gzip_comp_level 2;
    gzip_vary on;
    gzip_types text/plain text/css text/xml application/json application/javascript application/xml image/svg+xml;

    access_log logs/access.log;

    include vhosts/*.conf;
}
"#;

pub fn php_conf(port: u16) -> String {
    format!(
        r#"location ~ [^/]\.php(/|$) {{
    fastcgi_split_path_info ^(.+?\.php)(/.*)$;
    if (!-f $document_root$fastcgi_script_name) {{
        return 404;
    }}
    fastcgi_pass 127.0.0.1:{port};
    fastcgi_index index.php;
    include fastcgi_params;
    fastcgi_param SCRIPT_FILENAME $document_root$fastcgi_script_name;
    fastcgi_param PATH_INFO $fastcgi_path_info;
}}
"#
    )
}

/// Creates whatever is missing; with `force`, resets the main config but never a website.
pub fn configure(paths: &Paths, install_dir: &Path, force: bool) -> Result<()> {
    let conf = paths.nginx_conf();
    for d in ["php", "rewrite", "vhosts/rewrite", "vhosts/ssl"] {
        std::fs::create_dir_all(conf.join(d))?;
    }
    for d in ["logs", "temp"] {
        std::fs::create_dir_all(paths.nginx_run().join(d))?;
    }
    let shipped = if cfg!(windows) {
        install_dir.join("conf")
    } else {
        sys::brew_prefix().join("etc/nginx")
    };
    for f in ["mime.types", "fastcgi_params"] {
        let dest = conf.join(f);
        if force || !dest.exists() {
            let src = shipped.join(f);
            std::fs::copy(&src, &dest).with_context(|| src.display().to_string())?;
        }
    }
    let main = conf.join("nginx.conf");
    if force || !main.exists() {
        write_atomic(&main, NGINX_CONF.as_bytes())?;
    }
    for series in catalog::php_series() {
        let f = conf.join("php").join(format!("php-{series}.conf"));
        if force || !f.exists() {
            write_atomic(&f, php_conf(catalog::php_port(series).unwrap()).as_bytes())?;
        }
    }
    let home = paths.www().join("localhost");
    let index = home.join("index.php");
    if !home.exists() {
        write_atomic(&index, b"<?php\nphpinfo();\n")?;
    }
    add_default(paths, &home)
}

/// MServer's default site, using the newest PHP there is.
fn add_default(paths: &Paths, root: &Path) -> Result<()> {
    let there = |conf| conf_path(paths, conf).exists();
    if !paths.nginx_conf().is_dir() || there(LOCALHOST) || there(OLD_LOCALHOST) {
        return Ok(());
    }
    let site = Site {
        name: "localhost".into(),
        port: DEFAULT_HTTP_PORT,
        root: slash(root),
        php: newest_php(paths).unwrap_or_default(),
        ..Default::default()
    };
    add(paths, &site).map(drop)
}

fn newest_php(paths: &Paths) -> Option<String> {
    catalog::all()
        .into_iter()
        .filter(|a| a.is_php() && a.installed(paths))
        .map(|a| a.series)
        .next_back()
}

/// Gives MServer's default site a PHP version when it has none, or one that is gone.
pub fn fill_default_php(paths: &Paths) -> Result<()> {
    let Some(php) = newest_php(paths) else { return Ok(()) };
    if let Some(mut s) = localhost(paths) {
        let gone = catalog::find(&format!("PHP-{}", s.php)).is_some_and(|a| !a.installed(paths));
        if s.php.is_empty() || gone {
            s.php = php;
            update(paths, &s)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> Paths {
        let dir = std::env::temp_dir().join(format!("mserver-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = Paths::new(dir);
        std::fs::create_dir_all(p.vhosts().join("rewrite")).unwrap();
        p
    }

    fn sample(p: &Paths) -> Site {
        Site {
            name: "A.test".into(),
            aliases: "www.a.test *.a.test".into(),
            port: 80,
            root: p.root().join("www dir").to_string_lossy().into_owned(),
            php: "8.4".into(),
            sync_hosts: true,
            note: "备注 \"x\" $1".into(),
            ..Default::default()
        }
    }

    #[test]
    fn site_round_trip_keeps_manual_edits() {
        let p = temp("round");
        let s = add(&p, &sample(&p)).unwrap();
        assert_eq!(s.conf, "a.test_80.conf");
        assert_eq!(site(&p, &s.conf).unwrap(), s);

        let f = conf_path(&p, &s.conf);
        let edited = std::fs::read_to_string(&f)
            .unwrap()
            .replace("index index.html", "autoindex on;\n    index index.html");
        std::fs::write(&f, edited.replace('\n', "\r\n")).unwrap();
        let changed = Site {
            php: String::new(),
            aliases: String::new(),
            note: String::new(),
            ..s.clone()
        };
        update(&p, &changed).unwrap();
        assert_eq!(site(&p, &s.conf).unwrap(), changed);
        assert!(std::fs::read_to_string(&f).unwrap().contains("autoindex on;"));

        remove(&p, &s.conf).unwrap();
        assert!(sites(&p).is_empty());
        assert_eq!(unused(&p, &s.domains()).len(), 3);
        std::fs::remove_dir_all(p.root()).unwrap();
    }

    #[test]
    fn the_default_site_and_its_port() {
        let p = temp("default");
        let home = p.www().join("localhost");
        assert!(localhost(&p).is_none());
        assert_eq!(default_port(&p), DEFAULT_HTTP_PORT);
        add_default(&p, &home).unwrap();
        let s = localhost(&p).unwrap();
        assert_eq!((s.conf.as_str(), s.port), (LOCALHOST, DEFAULT_HTTP_PORT));
        assert_eq!(ssl(&p, LOCALHOST).unwrap().port, DEFAULT_HTTPS_PORT);

        // The file has the last word, and one from before the port changed is still the default site.
        let text = std::fs::read_to_string(conf_path(&p, LOCALHOST)).unwrap();
        std::fs::remove_file(conf_path(&p, LOCALHOST)).unwrap();
        let text = text.replace(&format!("listen {DEFAULT_HTTP_PORT};"), "listen 8099;");
        std::fs::write(conf_path(&p, OLD_LOCALHOST), text).unwrap();
        assert_eq!(default_port(&p), 8099);
        add_default(&p, &home).unwrap();
        assert_eq!(sites(&p).len(), 1);
        std::fs::remove_dir_all(p.root()).unwrap();
    }

    #[test]
    fn rejects_duplicates_and_config_injection() {
        let p = temp("dup");
        let s = sample(&p);
        add(&p, &s).unwrap();
        assert!(add(&p, &s).is_err());
        assert!(add(
            &p,
            &Site {
                name: "www.a.test".into(),
                aliases: String::new(),
                ..s.clone()
            }
        )
        .is_err());
        assert!(add(&p, &Site { port: 81, ..s.clone() }).is_ok());
        for bad in ["a;b", "", "a b", "a/../b"] {
            assert!(
                add(
                    &p,
                    &Site {
                        name: bad.into(),
                        port: 82,
                        ..s.clone()
                    }
                )
                .is_err(),
                "{bad}"
            );
        }
        assert!(add(
            &p,
            &Site {
                root: "C:/x\"; }".into(),
                port: 83,
                ..s.clone()
            }
        )
        .is_err());
        std::fs::remove_dir_all(p.root()).unwrap();
    }

    #[test]
    fn ssl_on_and_off() {
        let p = temp("ssl");
        let s = add(&p, &sample(&p)).unwrap();
        let before = std::fs::read_to_string(conf_path(&p, &s.conf)).unwrap();
        for f in ["c.pem", "c.key"] {
            std::fs::write(p.root().join(f), "x").unwrap();
        }
        let file = |f: &str| p.root().join(f).to_string_lossy().into_owned();
        let on = Ssl {
            enabled: true,
            port: 443,
            cert: file("c.pem"),
            key: file("c.key"),
            force: true,
        };
        set_ssl(&p, &s.conf, &on).unwrap();
        let got = ssl(&p, &s.conf).unwrap();
        assert!(
            got.enabled && got.force && got.port == 443 && got.key.ends_with("ssl/a.test/c.key"),
            "{got:?}"
        );
        assert_eq!(site(&p, &s.conf).unwrap(), s);
        // Saving again with the stored copies must not truncate them.
        set_ssl(&p, &s.conf, &got).unwrap();
        assert_eq!(std::fs::read(&got.cert).unwrap(), b"x");
        set_ssl(&p, &s.conf, &Ssl::default()).unwrap();
        assert_eq!(std::fs::read_to_string(conf_path(&p, &s.conf)).unwrap(), before);
        std::fs::remove_dir_all(p.root()).unwrap();
    }
}
