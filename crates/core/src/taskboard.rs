//! TaskBoard, the board where coding assistants keep their tasks. Its source is in `taskboard/`;
//! `build.rs` takes the packed result along, so that installing it downloads nothing. It runs on
//! Node and is used in the browser.

use crate::install::unpack_to;
use crate::local::Found;
use crate::settings::write_atomic;
use crate::{catalog, local, node, service, Kind, Paths, Service};
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const BUNDLE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/taskboard.zip"));

pub const NAME: &str = "TaskBoard";
/// The oldest Node its SQLite module works with.
const NODE: u32 = 22;
const PORT: u16 = 3777;

/// Whether this build of MServer has it.
pub fn included() -> bool {
    !BUNDLE.is_empty()
}

/// Whether this is the TaskBoard that belongs to MServer.
pub fn is(s: &Service) -> bool {
    s.name == NAME && !s.custom
}

/// TaskBoard writes this itself when it starts for the first time.
fn conf_path(paths: &Paths) -> PathBuf {
    paths.taskboard().join("config.json")
}

fn conf(paths: &Paths) -> Option<serde_json::Value> {
    serde_json::from_str(&std::fs::read_to_string(conf_path(paths)).ok()?).ok()
}

fn port(conf: Option<&serde_json::Value>) -> u16 {
    let given = conf.and_then(|c| c["port"].as_u64()?.try_into().ok());
    given.unwrap_or(PORT)
}

pub(crate) fn service(paths: &Paths, dir: PathBuf) -> Service {
    let script: PathBuf = dir.join("server/dist/main.js").components().collect();
    let file = |p: PathBuf| (p.file_name().unwrap().to_string_lossy().into_owned(), p);
    Service {
        name: NAME.into(),
        label: NAME.into(),
        kind: Kind::Server,
        // Without a Node, `prepare` says what is missing.
        exe: node::at_least(paths, NODE).unwrap_or_else(|| node::choose::exe_name("node").into()),
        start_args: vec![script.display().to_string()],
        env: vec![
            ("TASKBOARD_HOME".into(), paths.taskboard().display().to_string()),
            // What it prints ends up in a log, and in the message when it does not start.
            ("TASKBOARD_HIDE_SECRETS".into(), "1".into()),
        ],
        port: Some(port(conf(paths).as_ref())),
        script: Some(script),
        files: vec![file(conf_path(paths)), file(service::output_log(paths, NAME))],
        cwd: dir,
        dir: paths.taskboard(),
        ..Default::default()
    }
}

/// Says which bundle was unpacked.
fn stamp_path(dir: &Path) -> PathBuf {
    dir.join(".bundle")
}

fn stamp() -> String {
    Sha256::digest(BUNDLE).iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn unpack(paths: &Paths, dir: &Path) -> Result<()> {
    let file = paths.downloads().join("taskboard.zip");
    write_atomic(&file, BUNDLE)?;
    let r = unpack_to(&file, dir);
    let _ = std::fs::remove_file(&file);
    r?;
    write_atomic(&stamp_path(dir), stamp().as_bytes())
}

/// The Node to run it with. If none is known, `look` looks around this computer: MServer may have
/// opened for the first time a moment ago, or somebody installed one since.
fn node_for(paths: &Paths, look: impl FnOnce() -> Vec<Found>) -> Result<PathBuf> {
    let known = || node::at_least(paths, NODE).filter(|n| n.is_file());
    if let Some(n) = known() {
        return Ok(n);
    }
    node::remember(paths, &look(), true)?;
    known().with_context(|| {
        msg!(
            "TaskBoard 需要 Node.js {} 或更高版本，请先在“Node.js”页安装一个",
            "TaskBoard needs Node.js {} or newer; install one on the Node.js page first",
            "TaskBoard a besoin de Node.js {} ou plus récent ; installez-en un depuis la page Node.js",
            NODE
        )
    })
}

/// Before it starts: brings the program up to date after MServer was, and finds its Node. Returns
/// the service as it is to be started.
pub(crate) fn prepare(paths: &Paths, s: &Service) -> Result<Service> {
    let exe = node_for(paths, || local::scan(paths, &local::load(paths).unwrap_or_default()))?;
    let app = catalog::find(NAME).context(NAME)?;
    let dir = app.install_dir(paths);
    if std::fs::read_to_string(stamp_path(&dir)).unwrap_or_default() != stamp() {
        unpack(paths, &dir)?;
    }
    std::fs::create_dir_all(paths.taskboard())?;
    Ok(Service { exe, ..s.clone() })
}

/// The address that opens the board without asking for its token, which the page then removes from
/// the address again.
pub fn page(paths: &Paths) -> Result<String> {
    let conf = conf(paths).with_context(|| conf_path(paths).display().to_string())?;
    let token = conf["token"].as_str().context("token")?;
    Ok(format!(
        "http://localhost:{}/?token={}",
        port(Some(&conf)),
        encoded(token)
    ))
}

fn mcp_url_from(conf: Option<&serde_json::Value>) -> String {
    let base = conf
        .and_then(|c| c["publicUrl"].as_str())
        .map(|s| s.trim().trim_end_matches('/'))
        .filter(|s| !s.is_empty());
    match base {
        Some(url) => format!("{url}/mcp"),
        None => format!("http://127.0.0.1:{}/mcp", port(conf)),
    }
}

/// Where MCP clients reach TaskBoard.
pub fn mcp_url(paths: &Paths) -> String {
    mcp_url_from(conf(paths).as_ref())
}

/// The `mcpServers` JSON for connecting an AI agent to TaskBoard.
pub fn mcp_config(paths: &Paths) -> Result<String> {
    let conf = conf(paths).with_context(|| {
        msg!(
            "请先启动一次 TaskBoard，生成令牌后再复制",
            "Start TaskBoard once first so it can create a token",
            "Démarrez TaskBoard une première fois pour créer un jeton"
        )
    })?;
    let token = ["mcpToken", "token"]
        .into_iter()
        .find_map(|k| conf[k].as_str().filter(|s| !s.is_empty()))
        .with_context(|| {
            msg!(
                "config.json 里没有找到 MCP 令牌，请重启 TaskBoard 后再试",
                "No MCP token was found in config.json; restart TaskBoard and try again",
                "Aucun jeton MCP trouvé dans config.json ; redémarrez TaskBoard puis réessayez"
            )
        })?;
    let url = mcp_url_from(Some(&conf));
    Ok(serde_json::to_string_pretty(&serde_json::json!({
        "mcpServers": { "taskboard": {
            "type": "http",
            "url": url,
            "headers": { "Authorization": format!("Bearer {token}") },
        } }
    }))?)
}

/// Somebody may have chosen a token of their own.
fn encoded(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(name: &str) -> Paths {
        let p = Paths::new(std::env::temp_dir().join(format!("mserver-taskboard-{name}-{}", std::process::id())));
        std::fs::create_dir_all(p.taskboard()).unwrap();
        p
    }

    #[test]
    fn address_and_port_follow_its_settings() {
        let p = place("page");
        let port = || service(&p, p.root().join("app")).port;
        assert!(page(&p).is_err(), "never started");
        assert_eq!(port(), Some(3777));

        std::fs::write(conf_path(&p), r#"{"token":"a-B_1","port":3999}"#).unwrap();
        assert_eq!(page(&p).unwrap(), "http://localhost:3999/?token=a-B_1");
        assert_eq!(port(), Some(3999));

        std::fs::write(conf_path(&p), r#"{"token":"a&b=ü","port":"x"}"#).unwrap();
        assert_eq!(page(&p).unwrap(), "http://localhost:3777/?token=a%26b%3D%C3%BC");
        std::fs::remove_dir_all(p.root()).unwrap();
    }

    #[test]
    fn mcp_config_follows_its_settings() {
        let p = place("mcp");
        assert_eq!(mcp_url(&p), "http://127.0.0.1:3777/mcp");
        assert!(mcp_config(&p).is_err(), "never started");

        std::fs::write(
            conf_path(&p),
            r#"{"token":"web-tok","mcpToken":"mcp-tok","port":3999}"#,
        )
        .unwrap();
        assert_eq!(mcp_url(&p), "http://127.0.0.1:3999/mcp");
        let parsed: serde_json::Value = serde_json::from_str(&mcp_config(&p).unwrap()).unwrap();
        assert_eq!(
            parsed,
            serde_json::json!({
                "mcpServers": {
                    "taskboard": {
                        "type": "http",
                        "url": "http://127.0.0.1:3999/mcp",
                        "headers": { "Authorization": "Bearer mcp-tok" },
                    }
                }
            })
        );

        std::fs::write(
            conf_path(&p),
            r#"{"token":"old-tok","publicUrl":" https://tb.example.com/// "}"#,
        )
        .unwrap();
        assert_eq!(mcp_url(&p), "https://tb.example.com/mcp");
        let parsed: serde_json::Value = serde_json::from_str(&mcp_config(&p).unwrap()).unwrap();
        assert_eq!(parsed["mcpServers"]["taskboard"]["url"], "https://tb.example.com/mcp");
        assert_eq!(
            parsed["mcpServers"]["taskboard"]["headers"]["Authorization"],
            "Bearer old-tok"
        );
        std::fs::remove_dir_all(p.root()).unwrap();
    }

    #[test]
    fn says_that_node_is_missing() {
        let p = place("node");
        let s = service(&p, p.root().join("app"));
        assert!(is(&s) && !s.exe.is_file());
        let e = node_for(&p, Vec::new).unwrap_err().to_string();
        assert!(e.contains("Node.js 22"), "{e}");
        std::fs::remove_dir_all(p.root()).unwrap();
    }

    /// Right after MServer opened for the first time, it has not looked around yet.
    #[test]
    fn looks_for_node_before_it_says_so() {
        let p = place("look");
        let exe = p.root().join("elsewhere").join(node::choose::exe_name("node"));
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, "").unwrap();
        let found = |version: &str| Found {
            id: format!("{}{}", local::PREFIX, exe.display()),
            kind: "node".into(),
            name: "Node.js".into(),
            version: version.into(),
            exe: exe.clone(),
            origin: local::Origin::Plain,
            server: false,
            latest: String::new(),
            launch: None,
            started: false,
            about: String::new(),
            dependency: false,
            category: Default::default(),
        };
        assert!(node_for(&p, || vec![found("20.9.0")]).is_err(), "too old");
        assert_eq!(node_for(&p, || vec![found("22.1.0")]).unwrap(), exe);
        assert_eq!(service(&p, p.root().join("app")).exe, exe, "remembered");
        let never = || panic!("one is known");
        assert_eq!(node_for(&p, never).unwrap(), exe);
        std::fs::remove_dir_all(p.root()).unwrap();
    }

    #[test]
    fn unpacks_what_this_build_has() {
        if !included() {
            return;
        }
        let p = place("unpack");
        std::fs::create_dir_all(p.downloads()).unwrap();
        let dir = catalog::find(NAME).unwrap().install_dir(&p);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("old"), "").unwrap();
        unpack(&p, &dir).unwrap();
        for f in ["package.json", "server/dist/main.js", "web/dist/index.html"] {
            assert!(dir.join(f).is_file(), "{f}");
        }
        assert!(!dir.join("old").exists());
        assert_eq!(std::fs::read_to_string(stamp_path(&dir)).unwrap(), stamp());
        assert!(std::fs::read_dir(p.downloads()).unwrap().next().is_none());
        std::fs::remove_dir_all(p.root()).unwrap();
    }
}
