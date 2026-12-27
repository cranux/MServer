//! `mserver mcp`, `mserver call` and `mserver skill`: this program as a client of the MServer
//! that runs, which it starts when it does not.

use super::{http, mcp, tools, ENDPOINT};
use anyhow::{bail, Context, Result};
use mserver_core::{msg, sys, Paths, Settings};
use serde_json::{json, Value};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Speaks MCP on standard input and output, one message per line, until the agent hangs up.
pub fn stdio(paths: Paths) -> Result<()> {
    let out = Arc::new(Mutex::new(std::io::stdout()));
    let paths = Arc::new(paths);
    let mut calls: Vec<std::thread::JoinHandle<()>> = vec![];
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let msg: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
        let (paths, out) = (paths.clone(), out.clone());
        let job = move || {
            let reply = mcp::answer(line.as_bytes(), &|name, args| forward(&paths, name, args));
            if let Some(reply) = reply {
                let mut o = out.lock().unwrap_or_else(|e| e.into_inner());
                let _ = writeln!(o, "{reply}");
                let _ = o.flush();
            }
        };
        // Tools can take minutes; the agent may ask other things meanwhile.
        if mcp::is_tool_call(&msg) {
            calls.retain(|c| !c.is_finished());
            calls.push(std::thread::spawn(job));
        } else {
            job();
        }
    }
    // Input that ends, as from a script, still gets the answers it asked for.
    for c in calls {
        let _ = c.join();
    }
    Ok(())
}

/// Runs a tool in the MServer that runs, and returns its result; trouble getting there is the
/// tool's error.
fn forward(paths: &Paths, name: &str, args: &Value) -> Value {
    match call_running(paths, name, args) {
        Ok(v) => v,
        Err(e) => mcp::failure(&format!("{e:#}")),
    }
}

fn call_running(paths: &Paths, name: &str, args: &Value) -> Result<Value> {
    let body = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": { "name": name, "arguments": args },
    });
    let body = serde_json::to_vec(&body)?;
    let s = settings(paths)?;
    let sent = |s: &Settings| http::request(s.agent_port, "POST", ENDPOINT, Some(&s.agent_token), &body);
    let (status, reply) = match sent(&s) {
        Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused || e.kind() == std::io::ErrorKind::TimedOut => {
            start(paths)?;
            let s = wait_for_server(paths, Duration::from_secs(40))?;
            sent(&s).context("MServer")?
        }
        r => r.context("MServer")?,
    };
    match status {
        200 => {
            let v: Value = serde_json::from_slice(&reply).context("MServer")?;
            match v.get("result") {
                Some(r) => Ok(r.clone()),
                None => bail!("{}", v["error"]["message"].as_str().unwrap_or("?")),
            }
        }
        401 => bail!(msg!(
            "端口 {} 上的程序不认这个数据目录的令牌，可能是另一个程序占用了这个端口。请在 MServer 的「设置 → AI 助手」里换一个端口。",
            "The program on port {} does not accept this data folder's token; another program may use that port. Choose another port under Settings → AI agents in MServer.",
            "Le programme du port {} refuse le jeton de ce dossier de données ; un autre programme utilise peut-être ce port. Choisissez-en un autre dans Réglages → Agents IA de MServer.",
            s.agent_port
        )),
        other => bail!("HTTP {other}: {}", String::from_utf8_lossy(&reply)),
    }
}

fn settings(paths: &Paths) -> Result<Settings> {
    let s = Settings::load(paths)?;
    if !s.agent_enabled || s.agent_token.is_empty() {
        bail!(msg!(
            "MServer 没有允许 AI 助手控制。请打开 MServer，在「设置 → AI 助手」里打开「允许 AI 助手控制 MServer」，然后再试。",
            "MServer does not let AI agents in. In MServer, turn on “Let AI agents control MServer” under Settings → AI agents, then try again.",
            "MServer n'accepte pas les agents IA. Dans MServer, activez « Laisser les agents IA piloter MServer » dans Réglages → Agents IA, puis réessayez."
        ));
    }
    Ok(s)
}

/// Starts MServer without its window. It is kept apart from the agent, which may end everything
/// it started once it is done, and the servers with it.
fn start(paths: &Paths) -> Result<()> {
    use std::process::{Command, Stdio};
    let exe = std::env::current_exe()?;
    let mut c = Command::new(exe);
    c.arg("--background")
        .arg("--data")
        .arg(paths.root())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    sys::own_group(&mut c);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        c.creation_flags(CREATE_BREAKAWAY_FROM_JOB);
        if c.spawn().is_ok() {
            return Ok(());
        }
        // The agent's job may not allow that.
        c.creation_flags(0);
    }
    c.spawn().context("MServer")?;
    Ok(())
}

fn wait_for_server(paths: &Paths, limit: Duration) -> Result<Settings> {
    let until = Instant::now() + limit;
    loop {
        let s = settings(paths)?;
        if http::request(s.agent_port, "GET", "/health", None, b"").is_ok_and(|(status, _)| status == 200) {
            return Ok(s);
        }
        if Instant::now() > until {
            bail!(msg!(
                "MServer 没有及时启动，或者端口 {} 无法使用",
                "MServer did not start in time, or port {} cannot be used",
                "MServer n'a pas démarré à temps, ou le port {} est inutilisable",
                s.agent_port
            ));
        }
        std::thread::sleep(Duration::from_millis(300));
    }
}

/// Lets a terminal see what this program prints, for a person who typed the command.
fn console() {
    if !sys::has_stdout() {
        sys::attach_console();
    }
}

/// `mserver call [tool [arguments]]`: runs one tool and prints its result, or lists them.
pub fn call(paths: Paths, args: &[String]) -> Result<()> {
    console();
    let Some(name) = args.first() else {
        out(usage().trim_end());
        return Ok(());
    };
    let tool = tools::find(name).with_context(|| {
        msg!(
            "没有工具 {}。不带参数运行 `mserver call` 可以列出全部工具。",
            "There is no tool {}. `mserver call` without arguments lists them.",
            "L'outil {} n'existe pas. `mserver call` sans argument les liste.",
            name
        )
    })?;
    if args.get(1).is_some_and(|a| a == "--help" || a == "-h") {
        out(&serde_json::to_string_pretty(&tools::definition(tool))?);
        return Ok(());
    }
    let input = arguments(&args[1..])?;
    let (text, failed) = mcp::text_of(&forward(&paths, tool.name, &input));
    if failed {
        bail!(text);
    }
    out(&text);
    Ok(())
}

/// Prints a line; a reader that left early, as `| head` does, is no error.
fn out(text: &str) {
    let mut o = std::io::stdout().lock();
    let _ = writeln!(o, "{text}").and_then(|()| o.flush());
}

/// One JSON object, `-` for one on standard input, or `key=value` pairs whose values are JSON
/// where they can be read as such.
fn arguments(args: &[String]) -> Result<Value> {
    let wrong = || {
        msg!(
            "参数要么是一个 JSON 对象，要么是 名称=值 的形式",
            "Arguments are one JSON object, or name=value pairs",
            "Les arguments sont un objet JSON, ou des paires nom=valeur"
        )
    };
    match args {
        [] => Ok(json!({})),
        [one] if one == "-" => {
            let mut text = String::new();
            std::io::stdin().read_to_string(&mut text)?;
            serde_json::from_str(&text).with_context(wrong)
        }
        [one] if one.trim_start().starts_with('{') => serde_json::from_str(one).with_context(wrong),
        pairs => {
            let mut map = serde_json::Map::new();
            for p in pairs {
                let (k, v) = p.split_once('=').with_context(wrong)?;
                let v = serde_json::from_str(v).unwrap_or_else(|_| Value::String(v.into()));
                map.insert(k.trim().into(), v);
            }
            Ok(Value::Object(map))
        }
    }
}

fn usage() -> String {
    let mut out = String::from(
        "mserver call <tool> [JSON object | - | name=value ...]\nmserver call <tool> --help\n\n",
    );
    for t in tools::LIST.iter().filter(|t| t.here()) {
        let first = t.description.split(". ").next().unwrap_or(t.description);
        out.push_str(&format!("{}\n    {}\n", t.name, first.trim_end_matches('.')));
        let schema = (t.schema)();
        let required: Vec<&str> = schema["required"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if let Some(props) = schema["properties"].as_object() {
            let names: Vec<String> = props
                .keys()
                .map(|k| if required.contains(&k.as_str()) { format!("{k}*") } else { k.clone() })
                .collect();
            if !names.is_empty() {
                out.push_str(&format!("    {}\n", names.join(" ")));
            }
        }
    }
    out
}

/// `MServer.com` for terminals; see `console/main.rs`.
#[cfg(windows)]
const CONSOLE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/console.bin"));

/// Puts `MServer.com` beside the program, or brings it up to date. Where that folder cannot be
/// written, `MServer.exe` answers all the same, only PowerShell does not wait for it.
pub fn place_console() {
    #[cfg(windows)]
    if let Ok(exe) = std::env::current_exe() {
        let com = exe.with_extension("com");
        if !CONSOLE.is_empty() && std::fs::read(&com).ok().as_deref() != Some(CONSOLE) {
            // One that runs keeps the old copy, which works as well.
            let _ = std::fs::write(&com, CONSOLE);
        }
    }
}

/// The program to type in a terminal: `MServer.com` where it is there.
fn console_program() -> PathBuf {
    let exe = std::env::current_exe().unwrap_or_default();
    match exe.with_extension("com") {
        com if cfg!(windows) && com.is_file() => com,
        _ => exe,
    }
}

/// The skill: how an agent best uses MServer, with the way to reach this one written in.
pub fn skill(paths: &Paths) -> String {
    let mut call = format!("\"{}\"", console_program().display());
    if Paths::detect().ok().is_none_or(|u| !sys::same_path(u.root(), paths.root())) {
        call += &format!(" --data \"{}\"", paths.root().display());
    }
    include_str!("SKILL.md").replace("{{CALL}}", &format!("{call} call"))
}

/// Writes the skill to `<dir>/mserver/SKILL.md`.
pub fn write_skill(paths: &Paths, dir: &Path) -> Result<PathBuf> {
    place_console();
    let file = dir.join("mserver").join("SKILL.md");
    mserver_core::settings::write_atomic(&file, skill(paths).as_bytes())?;
    Ok(file)
}

/// Where Claude Code looks for the skills of the user.
pub fn claude_skills() -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    Some(Path::new(&home).join(".claude").join("skills"))
}

/// `mserver skill [folder]`
pub fn skill_command(paths: Paths, args: &[String]) -> Result<()> {
    console();
    let dir = match args.first() {
        Some(d) => std::path::absolute(d)?,
        None => claude_skills().context("HOME")?,
    };
    out(&write_skill(&paths, &dir)?.display().to_string());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_from_a_shell() {
        let a = |v: &[&str]| arguments(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap();
        assert_eq!(a(&[]), json!({}));
        assert_eq!(a(&[r#"{"names":["Nginx"]}"#]), json!({ "names": ["Nginx"] }));
        assert_eq!(
            a(&["action=start", "names=[\"Nginx\",\"PHP-8.4\"]", "free_port=true", "domain=a.test"]),
            json!({ "action": "start", "names": ["Nginx", "PHP-8.4"], "free_port": true, "domain": "a.test" })
        );
        assert!(arguments(&["nonsense".into()]).is_err());
    }

    #[test]
    fn the_skill_names_this_program() {
        let p = Paths::new("C:/somewhere/else");
        let text = skill(&p);
        assert!(text.starts_with("---\nname: mserver\n"));
        assert!(text.contains("--data \"C:/somewhere/else\" call"), "{text}");
        assert!(!text.contains("{{"));
        assert!(usage().contains("service_control"));
    }
}
