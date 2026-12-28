//! What agents can do. Each tool does what the window does for the same request, through the same
//! functions where there are any, and the window shows the result.

use super::{asked, on_ui, outcome, outcomes, wait};
use crate::app::{self, lock, Ctx};
use crate::{sites, store, winservice};
use anyhow::{bail, ensure, Context, Result};
use mserver_core::catalog::{self, App};
use mserver_core::local::{self, Action, Found};
use mserver_core::nginx::{self, Site, Ssl};
use mserver_core::paths::slash;
use mserver_core::python::choose::Python;
use mserver_core::{custom, install, java, mysql, node, php, python, service, sys, textfile, Kind, Service};
use serde_json::{json, Value};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

pub struct Tool {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub schema: fn() -> Value,
    /// Only looks.
    pub read_only: bool,
    /// Takes away something MServer cannot bring back.
    pub destructive: bool,
    /// Only on Windows.
    pub windows: bool,
    pub run: fn(&Ctx, &Args) -> Result<Value>,
}

impl Tool {
    /// Whether this system has it.
    pub fn here(&self) -> bool {
        cfg!(windows) || !self.windows
    }
}

pub fn find(name: &str) -> Option<&'static Tool> {
    LIST.iter().find(|t| t.name == name && t.here())
}

pub fn definition(t: &Tool) -> Value {
    json!({
        "name": t.name,
        "title": t.title,
        "description": t.description,
        "inputSchema": (t.schema)(),
        "annotations": {
            "title": t.title,
            "readOnlyHint": t.read_only,
            "destructiveHint": t.destructive,
            "openWorldHint": false,
        },
    })
}

pub fn definitions() -> Vec<Value> {
    LIST.iter().filter(|t| t.here()).map(definition).collect()
}

pub fn call(ctx: &Ctx, name: &str, args: &Value) -> Value {
    let Some(t) = find(name) else {
        return super::mcp::failure(&format!("Unknown tool: {name}"));
    };
    if let Err(e) = known_arguments(t, args) {
        return super::mcp::failure(&e);
    }
    match (t.run)(ctx, &Args(args)) {
        Ok(v) => super::mcp::success(v),
        Err(e) => super::mcp::failure(&format!("{e:#}")),
    }
}

/// A misspelt name would otherwise be left out quietly, and the tool complain about something else.
fn known_arguments(t: &Tool, args: &Value) -> Result<(), String> {
    let schema = (t.schema)();
    let (Some(given), Some(known)) = (args.as_object(), schema["properties"].as_object()) else {
        return Ok(());
    };
    let unknown: Vec<&str> = given.keys().filter(|k| !known.contains_key(*k)).map(String::as_str).collect();
    if unknown.is_empty() {
        return Ok(());
    }
    let names: Vec<&str> = known.keys().map(String::as_str).collect();
    Err(format!(
        "{} does not take {}. It takes: {}",
        t.name,
        unknown.join(", "),
        if names.is_empty() { "nothing".into() } else { names.join(", ") }
    ))
}

// ---- arguments -----------------------------------------------------------------------------

pub struct Args<'a>(pub &'a Value);

impl Args<'_> {
    fn get(&self, k: &str) -> Option<&Value> {
        self.0.get(k).filter(|v| !v.is_null())
    }

    fn has(&self, k: &str) -> bool {
        self.get(k).is_some()
    }

    fn str(&self, k: &str) -> Result<&str> {
        self.opt_str(k)?.with_context(|| format!("`{k}` is required"))
    }

    fn opt_str(&self, k: &str) -> Result<Option<&str>> {
        match self.get(k) {
            None => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.as_str())),
            Some(_) => bail!("`{k}` must be a string"),
        }
    }

    fn opt_bool(&self, k: &str) -> Result<Option<bool>> {
        match self.get(k) {
            None => Ok(None),
            Some(Value::Bool(b)) => Ok(Some(*b)),
            Some(Value::String(s)) if s == "true" || s == "false" => Ok(Some(s == "true")),
            Some(_) => bail!("`{k}` must be true or false"),
        }
    }

    fn opt_u64(&self, k: &str) -> Result<Option<u64>> {
        match self.get(k) {
            None => Ok(None),
            Some(Value::Number(n)) => n.as_u64().map(Some).with_context(|| format!("`{k}` must be a whole number")),
            Some(Value::String(s)) => s.trim().parse().map(Some).with_context(|| format!("`{k}` must be a whole number")),
            Some(_) => bail!("`{k}` must be a whole number"),
        }
    }

    fn port(&self, k: &str) -> Result<Option<u16>> {
        match self.opt_u64(k)? {
            None => Ok(None),
            Some(p) if (1..=65535).contains(&p) => Ok(Some(p as u16)),
            Some(p) => bail!("`{k}`: {p} is not a port"),
        }
    }

    /// A list of strings; one string with spaces or commas between them will do too.
    fn strings(&self, k: &str) -> Result<Option<Vec<String>>> {
        match self.get(k) {
            None => Ok(None),
            Some(Value::Array(a)) => a
                .iter()
                .map(|v| v.as_str().map(|s| s.trim().to_string()).with_context(|| format!("`{k}` must be strings")))
                .collect::<Result<Vec<_>>>()
                .map(|v| Some(v.into_iter().filter(|s| !s.is_empty()).collect())),
            Some(Value::String(s)) => Ok(Some(
                s.split([' ', ',']).filter(|x| !x.is_empty()).map(String::from).collect(),
            )),
            Some(_) => bail!("`{k}` must be a list of strings"),
        }
    }

    fn wait(&self) -> Result<u64> {
        Ok(self.opt_u64("wait_seconds")?.unwrap_or(45).min(1800))
    }
}

// ---- schemas -------------------------------------------------------------------------------

fn object(props: Value, required: &[&str]) -> Value {
    let mut o = json!({ "type": "object", "properties": props, "additionalProperties": false });
    if !required.is_empty() {
        o["required"] = json!(required);
    }
    o
}

fn nothing() -> Value {
    object(json!({}), &[])
}

fn text(d: &str) -> Value {
    json!({ "type": "string", "description": d })
}

fn flag(d: &str) -> Value {
    json!({ "type": "boolean", "description": d })
}

fn number(d: &str) -> Value {
    json!({ "type": "integer", "description": d })
}

fn one_of(values: &[&str], d: &str) -> Value {
    json!({ "type": "string", "enum": values, "description": d })
}

fn texts(d: &str) -> Value {
    json!({ "type": "array", "items": { "type": "string" }, "description": d })
}

fn waiting() -> Value {
    number("Seconds to wait for it to end: 45 if not given, at most 1800. If it is still running then, call `jobs` to wait more.")
}

const RUNTIMES: [&str; 3] = ["node", "python", "java"];

fn https() -> Value {
    json!({
        "type": "object",
        "description": "HTTPS for the site. Leave out to keep it as it is.",
        "properties": {
            "enabled": flag("Serve the site over HTTPS too."),
            "port": number("HTTPS port: 443 on Windows, 8443 on macOS if not given."),
            "cert": text("Certificate file (PEM); MServer keeps a copy."),
            "key": text("Its private key file (PEM); MServer keeps a copy."),
            "force": flag("Send plain HTTP visitors to HTTPS."),
        },
        "additionalProperties": false,
    })
}

fn site_fields(mut props: Value) -> Value {
    let more = json!({
        "aliases": texts("More domain names for the same site; replaces the old list. Wildcards such as *.shop.test work."),
        "root": text("The website's folder. For a new site: a folder named after the domain in the folder for new websites."),
        "php": text("PHP version such as \"8.4\", or \"static\" for none. For a new site: the newest PHP installed."),
        "sync_hosts": flag("Keep the site's domains in the hosts file, pointing to this computer (new sites: true)."),
        "note": text("A note for the user."),
        "rewrite": text("Nginx rewrite rules for the site, replacing what is there; \"\" for none."),
        "rewrite_template": text("Use the rules of one of the templates `site_list` names, such as \"Laravel\" or \"WordPress\"."),
        "https": https(),
    });
    for (k, v) in more.as_object().into_iter().flatten() {
        props[k] = v.clone();
    }
    props
}

// ---- the tools -----------------------------------------------------------------------------

pub static LIST: &[Tool] = &[
    Tool {
        name: "status",
        title: "MServer status",
        description: "What MServer is like now: its version and data folder, every service with its port and whether it runs, how many websites there are, and the jobs under way. Start here.",
        schema: nothing,
        read_only: true,
        destructive: false,
        windows: false,
        run: status,
    },
    Tool {
        name: "service_list",
        title: "Services in detail",
        description: "The services MServer can start (installed servers, PHP versions and custom programs) with their program, folder, arguments, port, state, and configuration and log files. Read and change those files with `file_read` and `file_write`.",
        schema: || object(json!({ "name": text("Only this service, such as \"Nginx\", \"PHP-8.4\" or \"MySQL-8.4\".") }), &[]),
        read_only: true,
        destructive: false,
        windows: false,
        run: service_list,
    },
    Tool {
        name: "service_control",
        title: "Start, stop or restart services",
        description: "Starts, stops or restarts services, as their buttons in MServer do, and returns how each one went. Name them (see `status`; software found on this computer has ids starting with \"local:\", see `local_list`), or set `all` for the services of the Start all / Stop all buttons. A service whose port another program holds fails with that program's name and process id; with `free_port` that program is ended first, which loses its unsaved data, so ask the user.",
        schema: || {
            object(
                json!({
                    "action": one_of(&["start", "stop", "restart"], "What to do."),
                    "names": texts("The services, such as [\"Nginx\", \"PHP-8.4\"]."),
                    "all": flag("The services of Start all / Stop all instead."),
                    "free_port": flag("End whatever program holds a service's port, then start the service."),
                }),
                &["action"],
            )
        },
        read_only: false,
        destructive: false,
        windows: false,
        run: service_control,
    },
    Tool {
        name: "site_list",
        title: "Websites",
        description: "The Nginx websites with their domains, port, folder, PHP version, HTTPS and address; also the PHP versions and rewrite rule templates a site can use.",
        schema: || object(json!({ "search": text("Only sites whose domain, alias, note or port contain this.") }), &[]),
        read_only: true,
        destructive: false,
        windows: false,
        run: site_list,
    },
    Tool {
        name: "site_get",
        title: "One website",
        description: "One website in full: its settings, HTTPS, rewrite rules, and the paths of its Nginx configuration, rewrite file and access and error logs.",
        schema: || object(json!({ "site": text("Its configuration file name (`conf` in `site_list`) or domain.") }), &["site"]),
        read_only: true,
        destructive: false,
        windows: false,
        run: site_get,
    },
    Tool {
        name: "site_create",
        title: "Add a website",
        description: "Adds an Nginx website, as Add website does: creates its folder, writes its configuration, reloads Nginx and starts the PHP it uses if Nginx runs, and adds its domains to the hosts file (Windows may ask the user for administrator rights). Nginx must be installed. A `warning` in the answer tells why the site does not work yet, such as a PHP that did not start.",
        schema: || {
            object(
                site_fields(json!({
                    "domain": text("The main domain, such as \"shop.test\". It cannot change later."),
                    "port": number("HTTP port: 80 on Windows, 8080 on macOS if not given. It cannot change later."),
                })),
                &["domain"],
            )
        },
        read_only: false,
        destructive: false,
        windows: false,
        run: site_create,
    },
    Tool {
        name: "site_update",
        title: "Change a website",
        description: "Changes a website as its dialog in MServer does; only what is given changes. The main domain and the port name its file and cannot change: delete the site and add it again for that. Reloads Nginx and updates the hosts file. A `warning` in the answer tells why the site does not work yet, such as a PHP that did not start.",
        schema: || object(site_fields(json!({ "site": text("Its configuration file name or domain.") })), &["site"]),
        read_only: false,
        destructive: false,
        windows: false,
        run: site_update,
    },
    Tool {
        name: "site_delete",
        title: "Delete a website",
        description: "Deletes a website's Nginx configuration and rewrite rules, reloads Nginx, and takes its domains out of the hosts file. The files in its folder stay. Ask the user first.",
        schema: || object(json!({ "site": text("Its configuration file name or domain.") }), &["site"]),
        read_only: false,
        destructive: true,
        windows: false,
        run: site_delete,
    },
    Tool {
        name: "software_list",
        title: "Software MServer installs",
        description: "The software MServer can install (Nginx, PHP 5.6 to 8.5, MySQL, Redis, MongoDB, Memcached, Composer, uv, micromamba...) with its version, whether it is installed, and the job under way for it.",
        schema: || {
            object(
                json!({
                    "kind": one_of(&["server", "php", "tool"], "Only this kind."),
                    "installed": flag("Only what is installed (true) or not (false)."),
                }),
                &[],
            )
        },
        read_only: true,
        destructive: false,
        windows: false,
        run: software_list,
    },
    Tool {
        name: "software_install",
        title: "Install software",
        description: "Downloads and installs software from `software_list`, as its Install button does, and sets it up. A server is added to Start all unless another version of it is there.",
        schema: || object(json!({ "name": text("Its name in `software_list`, such as \"PHP-8.4\" or \"Redis\"."), "wait_seconds": waiting() }), &["name"]),
        read_only: false,
        destructive: false,
        windows: false,
        run: software_install,
    },
    Tool {
        name: "software_uninstall",
        title: "Uninstall software",
        description: "Uninstalls software MServer installed; it is stopped first. Its configuration and databases stay. Ask the user first; websites may use a PHP version.",
        schema: || object(json!({ "name": text("Its name in `software_list`."), "wait_seconds": waiting() }), &["name"]),
        read_only: false,
        destructive: true,
        windows: false,
        run: software_uninstall,
    },
    Tool {
        name: "php_extensions",
        title: "PHP extensions",
        description: "The extensions MServer can add to a PHP version (redis, mongodb, memcached, swoole, xdebug...), and which of them are there.",
        schema: || object(json!({ "php": text("The PHP: \"8.4\" or \"PHP-8.4\".") }), &["php"]),
        read_only: true,
        destructive: false,
        windows: false,
        run: php_extensions,
    },
    Tool {
        name: "php_extension_install",
        title: "Add a PHP extension",
        description: "Downloads a PHP extension, turns it on in php.ini, and restarts that PHP if it runs and changes apply at once.",
        schema: || {
            object(
                json!({
                    "php": text("The PHP: \"8.4\" or \"PHP-8.4\"."),
                    "extension": text("Its name in `php_extensions`."),
                    "wait_seconds": waiting(),
                }),
                &["php", "extension"],
            )
        },
        read_only: false,
        destructive: false,
        windows: false,
        run: php_extension_install,
    },
    Tool {
        name: "jobs",
        title: "Jobs under way",
        description: "Installations and other long jobs that run, with their progress, and how the recent ones ended. With `job` and `wait_seconds`, waits for that job to end.",
        schema: || object(json!({ "job": text("A job's name, as other tools give it."), "wait_seconds": number("Seconds to wait for `job` to end, at most 1800.") }), &[]),
        read_only: true,
        destructive: false,
        windows: false,
        run: jobs,
    },
    Tool {
        name: "job_cancel",
        title: "Cancel a job",
        description: "Cancels a download or installation that runs, where that is still possible.",
        schema: || object(json!({ "job": text("The job's name.") }), &["job"]),
        read_only: false,
        destructive: false,
        windows: false,
        run: job_cancel,
    },
    Tool {
        name: "file_read",
        title: "Read a configuration or log file",
        description: "Reads a text file of MServer's: anything in its data folder, the configuration and log files of services and websites, and the hosts file (path \"hosts\"). Long files give their end.",
        schema: || {
            object(
                json!({
                    "path": text("The file: a whole path as `service_list` or `site_get` give it, a path inside the data folder such as \"etc/nginx/conf/vhosts/shop.test.conf\", or \"hosts\"."),
                    "tail_lines": number("Only its last lines, as many as this."),
                }),
                &["path"],
            )
        },
        read_only: true,
        destructive: false,
        windows: false,
        run: file_read,
    },
    Tool {
        name: "file_write",
        title: "Change a configuration file",
        description: "Replaces the text of a configuration file of MServer's or the hosts file, keeping its encoding and line ends. Files only an administrator may change make the system ask the user. Logs cannot be written. Restart the service afterwards.",
        schema: || {
            object(
                json!({
                    "path": text("The file: a whole path as `service_list` or `site_get` give it, a path inside the data folder such as \"etc/nginx/conf/vhosts/shop.test.conf\", or \"hosts\"."),
                    "content": text("The whole new text."),
                }),
                &["path", "content"],
            )
        },
        read_only: false,
        destructive: false,
        windows: false,
        run: file_write,
    },
    Tool {
        name: "custom_list",
        title: "Custom programs",
        description: "Programs the user added to MServer: servers and PHP versions that then appear among the services, and tools.",
        schema: nothing,
        read_only: true,
        destructive: false,
        windows: false,
        run: custom_list,
    },
    Tool {
        name: "custom_save",
        title: "Add or change a custom program",
        description: "Adds a program to MServer, or changes one (give `old_name`; what is left out stays). A server or PHP appears among the services; a PHP must be named like \"PHP-8.4-mine\" to be offered to websites.",
        schema: || {
            object(
                json!({
                    "old_name": text("The name of the one to change."),
                    "name": text("A unique name."),
                    "label": text("What MServer shows."),
                    "kind": one_of(&["server", "php", "tool"], "What it is: server if not given."),
                    "exe": text("The program; its state is judged by it."),
                    "control": text("A separate program that starts and stops it, such as pg_ctl."),
                    "start_args": text("Arguments to start it, as on a command line."),
                    "stop_args": text("Arguments that stop it, for the control program."),
                    "port": number("Its port, to tell whether it is up and what holds it."),
                    "conf": text("Its configuration file."),
                    "desc": text("A description."),
                }),
                &["name"],
            )
        },
        read_only: false,
        destructive: false,
        windows: false,
        run: custom_save,
    },
    Tool {
        name: "custom_remove",
        title: "Remove a custom program",
        description: "Takes a program off MServer's list; the program itself is neither deleted nor stopped.",
        schema: || object(json!({ "name": text("Its name.") }), &["name"]),
        read_only: false,
        destructive: false,
        windows: false,
        run: custom_remove,
    },
    Tool {
        name: "mysql_reset_password",
        title: "Reset the MySQL root password",
        description: "Sets the password of MySQL's root user, as the tool in MServer does. MySQL restarts for it. Ask the user first: programs that use the old password stop working.",
        schema: || {
            object(
                json!({
                    "password": text("The new password."),
                    "version": text("The MySQL version, such as \"8.4\": the newest installed if not given."),
                }),
                &["password"],
            )
        },
        read_only: false,
        destructive: true,
        windows: false,
        run: mysql_reset_password,
    },
    Tool {
        name: "ports_list",
        title: "Ports in use",
        description: "The TCP ports programs on this computer listen on, with each program's process id and path.",
        schema: || object(json!({ "search": text("Only ports starting with this, that process id, or paths containing it.") }), &[]),
        read_only: true,
        destructive: false,
        windows: false,
        run: ports_list,
    },
    Tool {
        name: "process_kill",
        title: "End a program that holds a port",
        description: "Ends a program that listens on a port, and what it started, by force. Unsaved data is lost. Ask the user first.",
        schema: || object(json!({ "pid": number("Its process id, as `ports_list` gives it.") }), &["pid"]),
        read_only: false,
        destructive: true,
        windows: false,
        run: process_kill,
    },
    Tool {
        name: "settings_get",
        title: "MServer settings",
        description: "MServer's settings: language, look, the services of Start all, timed restarts, the command line (PHP, Composer, Node, Python and Java in terminals), the text editor and the folder for new websites, with what can be chosen.",
        schema: nothing,
        read_only: true,
        destructive: false,
        windows: false,
        run: settings_get,
    },
    Tool {
        name: "settings_update",
        title: "Change MServer settings",
        description: "Changes MServer's settings; only what is given changes. Turning `terminal` on adds MServer's bin folder to the user's PATH, so that new terminals use its php, composer, node, python and java.",
        schema: || {
            object(
                json!({
                    "language": one_of(&["", "zh", "en", "fr"], "\"\" follows the system."),
                    "theme_mode": one_of(&["system", "light", "dark"], "Light or dark."),
                    "theme_color": text("Accent colour as #rrggbb."),
                    "start_all": texts("The services of Start all / Stop all; \"PHP-FPM\" stands for every PHP that websites use."),
                    "auto_restart": flag("Reload Nginx when a website changes and restart PHP when an extension is added."),
                    "start_on_open": flag("Start the Start all services when MServer opens."),
                    "timer_enabled": flag("Restart some services regularly while MServer is open."),
                    "timer_minutes": number("Every so many minutes."),
                    "timer_services": texts("Which services."),
                    "terminal": flag("Use MServer's php, composer, node, python and java in terminals."),
                    "php_cli_version": text("The PHP of `php` in terminals, such as \"8.4\"; \"\" for none."),
                    "composer": flag("Offer `composer` in terminals; needs a PHP version."),
                    "text_editor": text("Program to open files with; \"\" for MServer's own."),
                    "website_dir": text("Folder for new websites; \"\" for `www` in the data folder."),
                }),
                &[],
            )
        },
        read_only: false,
        destructive: false,
        windows: false,
        run: settings_update,
    },
    Tool {
        name: "reset_configs",
        title: "Reset configuration files",
        description: "Restores the original configuration files of every installed program (php.ini, nginx.conf, my.ini...). Changes made to them are lost; websites and databases stay. Restart the services afterwards. Ask the user first.",
        schema: nothing,
        read_only: false,
        destructive: true,
        windows: false,
        run: reset_configs,
    },
    Tool {
        name: "windows_service",
        title: "MServer as a Windows service",
        description: "Installs or removes the Windows service that starts the Start all services with Windows, before anyone signs in, or stops it. Windows asks the user for administrator rights.",
        schema: || object(json!({ "action": one_of(&["install", "remove", "stop"], "What to do.") }), &["action"]),
        read_only: false,
        destructive: false,
        windows: true,
        run: windows_service,
    },
    Tool {
        name: "runtime_list",
        title: "Node, Python or Java versions",
        description: "The versions of Node, Python (installed by uv, and conda environments) or Java there are, the one used everywhere, the project folders with their own, and whether terminals use them.",
        schema: || object(json!({ "runtime": one_of(&RUNTIMES, "Which.") }), &["runtime"]),
        read_only: true,
        destructive: false,
        windows: false,
        run: runtime_list,
    },
    Tool {
        name: "runtime_releases",
        title: "Versions that can be installed",
        description: "Versions of Node (from nodejs.org), Python (from uv) or Java (from conda-forge) that can be installed: the newest of each line, or those matching `search`.",
        schema: || object(json!({ "runtime": one_of(&RUNTIMES, "Which."), "search": text("Such as \"22\", \"3.13\", \"21\" or \"lts\".") }), &["runtime"]),
        read_only: true,
        destructive: false,
        windows: false,
        run: runtime_releases,
    },
    Tool {
        name: "runtime_install",
        title: "Install a Node, Python or Java version",
        description: "Installs a version of Node, Python (with uv; install \"uv\" with `software_install` first if there is none) or Java (with conda; install \"micromamba\" first if there is none). A partial version such as \"22\" or \"3.13\" means its newest release.",
        schema: || object(json!({ "runtime": one_of(&RUNTIMES, "Which."), "version": text("Such as \"22.11.0\", \"22\", \"3.13\" or \"21\"."), "wait_seconds": waiting() }), &["runtime", "version"]),
        read_only: false,
        destructive: false,
        windows: false,
        run: runtime_install,
    },
    Tool {
        name: "runtime_uninstall",
        title: "Uninstall a Node, Python or Java version",
        description: "Uninstalls a version MServer, uv or conda installed. Node takes its global npm packages along. Ask the user first; projects may use it.",
        schema: || object(json!({ "runtime": one_of(&RUNTIMES, "Which."), "version": text("The version, as `runtime_list` gives it."), "wait_seconds": waiting() }), &["runtime", "version"]),
        read_only: false,
        destructive: true,
        windows: false,
        run: runtime_uninstall,
    },
    Tool {
        name: "runtime_use",
        title: "Choose a Node, Python or Java version",
        description: "Chooses the version used everywhere, or for one project folder and the folders in it. For Python, `version` can also name a conda environment. For a project, \"default\" makes it use the global one again, or for Python what `requires-python` in its pyproject.toml allows. Terminals use these once the setting `terminal` is on.",
        schema: || {
            object(
                json!({
                    "runtime": one_of(&RUNTIMES, "Which."),
                    "version": text("An installed version as `runtime_list` gives it (or a partial one like \"20\"), a conda environment for Python, or \"default\" for a project."),
                    "project_dir": text("The project folder; leave out to choose for everywhere."),
                }),
                &["runtime", "version"],
            )
        },
        read_only: false,
        destructive: false,
        windows: false,
        run: runtime_use,
    },
    Tool {
        name: "runtime_project_remove",
        title: "Forget a project folder",
        description: "Takes a project folder off the Node, Python or Java page. A .nvmrc, .node-version, .python-version or .java-version file in it still counts, and so does `requires-python` in a pyproject.toml.",
        schema: || object(json!({ "runtime": one_of(&RUNTIMES, "Which."), "project_dir": text("The folder.") }), &["runtime", "project_dir"]),
        read_only: false,
        destructive: false,
        windows: false,
        run: runtime_project_remove,
    },
    Tool {
        name: "conda_env_create",
        title: "New conda environment",
        description: "Creates a conda environment with Python and pip from conda-forge. Needs conda: install \"micromamba\" with `software_install` if there is none.",
        schema: || object(json!({ "name": text("Its name."), "python": text("Python version such as \"3.12\"."), "wait_seconds": waiting() }), &["name", "python"]),
        read_only: false,
        destructive: false,
        windows: false,
        run: conda_env_create,
    },
    Tool {
        name: "conda_env_remove",
        title: "Delete a conda environment",
        description: "Deletes a conda environment with every package in it. conda's base environment stays. Ask the user first.",
        schema: || object(json!({ "name": text("Its name, as `runtime_list` runtime=python gives it."), "wait_seconds": waiting() }), &["name"]),
        read_only: false,
        destructive: true,
        windows: false,
        run: conda_env_remove,
    },
    Tool {
        name: "local_list",
        title: "Software already on this computer",
        description: "Servers, languages and tools that were on this computer before MServer (other Nginx, MySQL, PostgreSQL, Redis, Node, Python, Go, Homebrew software...) with whether they run. Servers among them are started and stopped with `service_control` by their id.",
        schema: || object(json!({ "rescan": flag("Look around again first; takes a few seconds.") }), &[]),
        read_only: true,
        destructive: false,
        windows: false,
        run: local_list,
    },
    Tool {
        name: "local_upgrade",
        title: "Upgrade Homebrew software",
        description: "Upgrades software that Homebrew installed (macOS) to the newer version `local_list` names.",
        schema: || object(json!({ "id": text("Its id in `local_list`.") }), &["id"]),
        read_only: false,
        destructive: false,
        windows: false,
        run: local_upgrade,
    },
    Tool {
        name: "local_uninstall",
        title: "Uninstall software from this computer",
        description: "Uninstalls software that `local_list` found, the way it was installed. First call without `confirm` to learn what would happen, show that to the user, and only with their agreement call again with `confirm: true`.",
        schema: || object(json!({ "id": text("Its id in `local_list`."), "confirm": flag("Do it.") }), &["id"]),
        read_only: false,
        destructive: true,
        windows: false,
        run: local_uninstall,
    },
    Tool {
        name: "update_check",
        title: "Check for a new MServer",
        description: "Asks GitHub whether there is a newer MServer. Installing it is done in MServer's About page.",
        schema: nothing,
        read_only: true,
        destructive: false,
        windows: false,
        run: update_check,
    },
];

// ---- services ------------------------------------------------------------------------------

fn kind_name(k: Kind) -> &'static str {
    match k {
        Kind::Server => "server",
        Kind::Php => "php",
        Kind::Tool => "tool",
    }
}

/// Whether each runs, and its process. The Windows service runs them as another account, whose
/// programs only show by their ports.
fn states(list: &[Service]) -> Vec<(bool, Option<u32>)> {
    let pids = service::pids(list);
    if winservice::state() == winservice::State::Running {
        let ports = sys::listeners();
        return list
            .iter()
            .zip(pids)
            .map(|(s, p)| (p.is_some() || ports.iter().any(|l| Some(l.port) == s.port), p))
            .collect();
    }
    pids.into_iter().map(|p| (p.is_some(), p)).collect()
}

fn running_jobs(ctx: &Ctx) -> Vec<Value> {
    let jobs = lock(&ctx.jobs).clone();
    let mut v: Vec<Value> = jobs
        .iter()
        .map(|(name, j)| {
            json!({
                "job": name,
                "status": j.status,
                "progress": (j.progress >= 0.0).then_some((j.progress * 100.0).round()),
                "can_cancel": j.can_cancel,
            })
        })
        .collect();
    v.sort_by(|a, b| a["job"].as_str().cmp(&b["job"].as_str()));
    v
}

fn status(ctx: &Ctx, _: &Args) -> Result<Value> {
    let p = &ctx.paths;
    let s = ctx.settings();
    let list = service::all(p);
    let busy = lock(&ctx.busy).clone();
    let services: Vec<Value> = list
        .iter()
        .zip(states(&list))
        .map(|(x, (on, pid))| {
            json!({
                "name": x.name,
                "label": x.label,
                "kind": kind_name(x.kind),
                "port": x.port,
                "running": on,
                "pid": pid,
                "busy": busy.contains(&x.name),
                "custom": x.custom,
            })
        })
        .collect();
    let mut v = json!({
        "mserver": env!("CARGO_PKG_VERSION"),
        "system": std::env::consts::OS,
        "data_dir": slash(p.root()),
        "window_open": app::is_visible(ctx),
        "nginx_installed": p.vhosts().is_dir(),
        "websites": nginx::sites(p).len(),
        "services": services,
        "start_all": service::one_click(p, &s).into_iter().map(|x| x.name).collect::<Vec<_>>(),
        "terminal": s.enable_env,
        "auto_restart": s.auto_restart,
        "jobs": running_jobs(ctx),
    });
    if cfg!(windows) {
        v["windows_service"] = json!(match winservice::state() {
            winservice::State::Missing => "not installed",
            winservice::State::Stopped => "stopped",
            winservice::State::Running => "running",
        });
    }
    Ok(v)
}

fn service_list(ctx: &Ctx, a: &Args) -> Result<Value> {
    let mut list = service::all(&ctx.paths);
    if let Some(name) = a.opt_str("name")? {
        list.retain(|s| s.name.eq_ignore_ascii_case(name));
        ensure!(!list.is_empty(), "There is no service {name}; `status` lists them");
    }
    let busy = lock(&ctx.busy).clone();
    let out: Vec<Value> = list
        .iter()
        .zip(states(&list))
        .map(|(s, (on, pid))| {
            json!({
                "name": s.name,
                "label": s.label,
                "kind": kind_name(s.kind),
                "custom": s.custom,
                "running": on,
                "pid": pid,
                "busy": busy.contains(&s.name),
                "port": s.port,
                "program": slash(&s.exe),
                "control": s.control.as_ref().map(slash),
                "folder": slash(&s.dir),
                "start_args": s.start_args,
                "files": s.files.iter().map(|(name, path)| json!({
                    "name": name,
                    "path": slash(path),
                    "exists": path.exists(),
                })).collect::<Vec<_>>(),
                "output_log": slash(service::output_log(&ctx.paths, &s.name)),
            })
        })
        .collect();
    Ok(json!(out))
}

fn service_control(ctx: &Ctx, a: &Args) -> Result<Value> {
    let action = a.str("action")?;
    let what = Action::parse(action).context("`action` is start, stop or restart")?;
    let free = a.opt_bool("free_port")?.unwrap_or(false);
    let names = a.strings("names")?.unwrap_or_default();
    let all = a.opt_bool("all")?.unwrap_or(false);
    ensure!(all || !names.is_empty(), "Give `names`, or `all: true`");
    let p = &ctx.paths;
    let known = service::all(p);
    let mut list: Vec<Service> = if all { service::one_click(p, &ctx.settings()) } else { vec![] };
    let mut found_here = vec![];
    for n in &names {
        if n.starts_with(local::PREFIX) {
            found_here.push(n.clone());
            continue;
        }
        let s = known.iter().find(|s| s.name.eq_ignore_ascii_case(n));
        let s = s.with_context(|| format!("There is no service {n}; `status` lists them"))?;
        if !list.contains(s) {
            list.push(s.clone());
        }
    }
    let busy = lock(&ctx.busy).clone();
    if let Some(b) = list.iter().map(|s| &s.name).chain(&found_here).find(|n| busy.contains(*n)) {
        bail!("{b} is busy with something else; try again in a moment");
    }
    let mut results = vec![];
    if !list.is_empty() {
        let names: Vec<String> = list.iter().map(|s| s.name.clone()).collect();
        lock(&ctx.busy).extend(names.iter().cloned());
        ctx.wake();
        let errors = service::each(&list, |s| {
            if what != Action::Start {
                service::stop(s)?;
            }
            if what == Action::Stop {
                return Ok(());
            }
            match service::start(p, s) {
                Err(e) if free => match e.downcast_ref::<service::PortInUse>() {
                    Some(taken) => {
                        service::free_port(taken)?;
                        service::start(p, s)
                    }
                    None => Err(e),
                },
                r => r,
            }
        });
        lock(&ctx.busy).retain(|n| !names.contains(n));
        ctx.wake();
        let now = states(&list);
        for (s, (on, pid)) in list.iter().zip(now) {
            let mut r = json!({ "name": s.name, "running": on, "pid": pid, "ok": true });
            if let Some((_, e)) = errors.iter().find(|(x, _)| x.name == s.name) {
                r["ok"] = json!(false);
                r["error"] = json!(format!("{e:#}"));
                if let Some(taken) = e.downcast_ref::<service::PortInUse>() {
                    r["port_in_use"] = json!({ "port": taken.port, "pid": taken.pid, "program": taken.program });
                }
            }
            results.push(r);
        }
    }
    for id in found_here {
        let r = crate::local::control_now(ctx, &id, what);
        let state = lock(&ctx.local).iter().find(|f| f.id == id).cloned();
        let running = state.map(|f| local::states(std::slice::from_ref(&f))[0].running);
        results.push(match r {
            Ok(()) => json!({ "name": id, "ok": true, "running": running }),
            Err(e) => json!({ "name": id, "ok": false, "running": running, "error": format!("{e:#}") }),
        });
    }
    Ok(json!(results))
}

// ---- websites ------------------------------------------------------------------------------

fn site_json(ctx: &Ctx, s: &Site) -> Value {
    let ssl = nginx::ssl(&ctx.paths, &s.conf).unwrap_or_default();
    json!({
        "conf": s.conf,
        "domain": s.name,
        "aliases": s.aliases.split_whitespace().collect::<Vec<_>>(),
        "port": s.port,
        "root": s.root,
        "php": if s.php.is_empty() { "static" } else { s.php.as_str() },
        "sync_hosts": s.sync_hosts,
        "note": s.note,
        "https": ssl.enabled,
        "url": sites::url(s, &ssl),
    })
}

fn find_site(ctx: &Ctx, key: &str) -> Result<Site> {
    let all = nginx::sites(&ctx.paths);
    let key = key.trim();
    if let Some(s) = all.iter().find(|s| s.conf == key || s.conf == format!("{key}.conf")) {
        return Ok(s.clone());
    }
    let hits: Vec<&Site> = all
        .iter()
        .filter(|s| s.domains().iter().any(|d| d.eq_ignore_ascii_case(key)))
        .collect();
    match hits.as_slice() {
        [one] => Ok((*one).clone()),
        [] => bail!("There is no website {key}; `site_list` lists them"),
        many => bail!(
            "Several websites answer to {key}: {}. Name one by its `conf`.",
            many.iter().map(|s| s.conf.as_str()).collect::<Vec<_>>().join(", ")
        ),
    }
}

/// `None` keeps what there is; `Some("")` means no PHP.
fn php_arg(ctx: &Ctx, a: &Args) -> Result<Option<String>> {
    let Some(v) = a.opt_str("php")? else { return Ok(None) };
    let v = v.trim();
    if v.is_empty() || ["static", "none"].contains(&v.to_ascii_lowercase().as_str()) {
        return Ok(Some(String::new()));
    }
    let wanted = custom::php_version(v).unwrap_or_else(|| v.to_string());
    let have = app::php_versions(ctx);
    ensure!(
        have.contains(&wanted),
        "PHP {wanted} is not installed. Installed: {}. Install it with software_install name=PHP-{wanted}",
        if have.is_empty() { "none".to_string() } else { have.join(", ") }
    );
    Ok(Some(wanted))
}

fn rewrite_arg(ctx: &Ctx, a: &Args) -> Result<Option<String>> {
    match (a.opt_str("rewrite")?, a.opt_str("rewrite_template")?) {
        (Some(_), Some(_)) => bail!("Give `rewrite` or `rewrite_template`, not both"),
        (Some(text), None) => Ok(Some(text.replace("\r\n", "\n"))),
        (None, Some(name)) => {
            let all = nginx::rewrite_templates(&ctx.paths);
            let t = all.iter().find(|t| t.0.eq_ignore_ascii_case(name.trim()));
            let names: Vec<&str> = all.iter().map(|t| t.0.as_str()).collect();
            let t = t.with_context(|| format!("There is no template {name}; there are {}", names.join(", ")))?;
            Ok(Some(t.1.clone()))
        }
        (None, None) => Ok(None),
    }
}

fn https_arg(a: &Args, now: Ssl) -> Result<Option<Ssl>> {
    let Some(h) = a.get("https") else { return Ok(None) };
    ensure!(h.is_object(), "`https` must be an object");
    let h = Args(h);
    let mut ssl = now;
    if let Some(on) = h.opt_bool("enabled")? {
        ssl.enabled = on;
    }
    if let Some(port) = h.port("port")? {
        ssl.port = port;
    }
    if let Some(c) = h.opt_str("cert")? {
        ssl.cert = c.trim().into();
    }
    if let Some(k) = h.opt_str("key")? {
        ssl.key = k.trim().into();
    }
    if let Some(f) = h.opt_bool("force")? {
        ssl.force = f;
    }
    if ssl.enabled {
        ensure!(
            !ssl.cert.is_empty() && !ssl.key.is_empty(),
            "HTTPS needs `cert` and `key`: the certificate and key files"
        );
    }
    Ok(Some(ssl))
}

fn aliases(a: &Args) -> Result<Option<String>> {
    Ok(a.strings("aliases")?.map(|v| v.join(" ")))
}

fn site_list(ctx: &Ctx, a: &Args) -> Result<Value> {
    let p = &ctx.paths;
    let search = a.opt_str("search")?.unwrap_or_default().trim().to_lowercase();
    let list: Vec<Value> = nginx::sites(p)
        .iter()
        .filter(|s| {
            search.is_empty()
                || s.port.to_string() == search
                || [&s.name, &s.aliases, &s.note].iter().any(|t| t.to_lowercase().contains(&search))
        })
        .map(|s| site_json(ctx, s))
        .collect();
    Ok(json!({
        "nginx_installed": p.vhosts().is_dir(),
        "sites": list,
        "php_versions": app::php_versions(ctx),
        "rewrite_templates": nginx::rewrite_templates(p).into_iter().map(|t| t.0).collect::<Vec<_>>(),
        "folder_for_new_sites": slash(ctx.settings().website_dir(p)),
        "default_port": nginx::DEFAULT_HTTP_PORT,
    }))
}

fn site_details(ctx: &Ctx, s: &Site) -> Result<Value> {
    let p = &ctx.paths;
    let ssl = nginx::ssl(p, &s.conf)?;
    let mut v = site_json(ctx, s);
    v["https_settings"] = json!({
        "enabled": ssl.enabled,
        "port": ssl.port,
        "cert": ssl.cert,
        "key": ssl.key,
        "force": ssl.force,
    });
    v["rewrite"] = json!(nginx::rewrite(p, &s.conf));
    v["files"] = json!({
        "config": slash(nginx::conf_path(p, &s.conf)),
        "rewrite": slash(nginx::rewrite_path(p, &s.conf)),
        "access_log": slash(nginx::access_log(p, &s.conf)),
        "error_log": slash(nginx::error_log(p, &s.conf)),
    });
    Ok(v)
}

fn site_get(ctx: &Ctx, a: &Args) -> Result<Value> {
    site_details(ctx, &find_site(ctx, a.str("site")?)?)
}

fn site_create(ctx: &Ctx, a: &Args) -> Result<Value> {
    ensure!(
        ctx.paths.vhosts().is_dir(),
        "Nginx is not installed. Install it first: software_install name=Nginx"
    );
    let name = a.str("domain")?.trim().to_string();
    let php = match php_arg(ctx, a)? {
        Some(v) => v,
        // As the dialog suggests.
        None => app::php_versions(ctx).last().cloned().unwrap_or_default(),
    };
    let site = Site {
        conf: String::new(),
        root: match a.opt_str("root")? {
            Some(r) => r.trim().into(),
            None => sites::folder(ctx, &name),
        },
        name,
        aliases: aliases(a)?.unwrap_or_default(),
        port: a.port("port")?.unwrap_or(nginx::DEFAULT_HTTP_PORT),
        php,
        sync_hosts: a.opt_bool("sync_hosts")?.unwrap_or(true),
        note: a.opt_str("note")?.unwrap_or_default().trim().into(),
    };
    let fresh = Ssl {
        port: nginx::DEFAULT_HTTPS_PORT,
        ..Default::default()
    };
    let input = sites::SiteInput {
        rewrite: rewrite_arg(ctx, a)?,
        ssl: https_arg(a, fresh)?,
        site,
    };
    saved_site(ctx, input)
}

/// Saves the website and returns it, with a `warning` if it is there but cannot work yet.
fn saved_site(ctx: &Ctx, input: sites::SiteInput) -> Result<Value> {
    let (site, php_error) = sites::save_site(ctx, input)?;
    let mut v = site_details(ctx, &site)?;
    if let Some(e) = php_error {
        v["warning"] = json!(format!(
            "The website is saved, but PHP-{} did not start, so its PHP pages answer 502 Bad Gateway: {e}",
            site.php
        ));
    }
    Ok(v)
}

fn site_update(ctx: &Ctx, a: &Args) -> Result<Value> {
    for fixed in ["domain", "port"] {
        ensure!(
            !a.has(fixed),
            "The domain and the port of a website cannot change; delete it with site_delete and add it again"
        );
    }
    let mut site = find_site(ctx, a.str("site")?)?;
    if let Some(v) = aliases(a)? {
        site.aliases = v;
    }
    if let Some(v) = a.opt_str("root")? {
        site.root = v.trim().into();
    }
    if let Some(v) = php_arg(ctx, a)? {
        site.php = v;
    }
    if let Some(v) = a.opt_bool("sync_hosts")? {
        site.sync_hosts = v;
    }
    if let Some(v) = a.opt_str("note")? {
        site.note = v.trim().into();
    }
    let now = nginx::ssl(&ctx.paths, &site.conf)?;
    let input = sites::SiteInput {
        rewrite: rewrite_arg(ctx, a)?,
        ssl: https_arg(a, now)?,
        site,
    };
    saved_site(ctx, input)
}

fn site_delete(ctx: &Ctx, a: &Args) -> Result<Value> {
    let site = find_site(ctx, a.str("site")?)?;
    sites::delete_site(ctx, &site.conf)?;
    Ok(json!({ "deleted": site.conf, "kept_folder": site.root }))
}

// ---- software ------------------------------------------------------------------------------

fn find_app(name: &str) -> Result<App> {
    let all = catalog::all();
    let name = name.trim();
    let hit = all.iter().find(|a| a.name.eq_ignore_ascii_case(name)).cloned();
    hit.with_context(|| {
        let names: Vec<&str> = all.iter().map(|a| a.name.as_str()).collect();
        format!("MServer cannot install {name}. It can install {}", names.join(", "))
    })
}

/// Runs a job the way the window does, and waits for it a while.
fn run_job(ctx: &Ctx, job: &str, seconds: u64, start: impl FnOnce(&Ctx) + Send + 'static) -> Result<Value> {
    let already = lock(&ctx.jobs).contains_key(job);
    if !already {
        asked(job);
        on_ui(ctx, start)?;
        ensure!(
            lock(&ctx.jobs).contains_key(job) || outcome(job).is_some(),
            "{job} did not start"
        );
    }
    match wait(ctx, job, seconds) {
        Some(o) if o.ok => Ok(json!({ "job": job, "state": "done" })),
        Some(o) => bail!("{}", o.text),
        None => {
            let jobs = lock(&ctx.jobs);
            let j = jobs.get(job);
            Ok(json!({
                "job": job,
                "state": "running",
                "status": j.map(|j| j.status.clone()),
                "progress": j.filter(|j| j.progress >= 0.0).map(|j| (j.progress * 100.0).round()),
                "next": format!("It goes on. Call jobs with job={job:?} and wait_seconds to wait for it."),
            }))
        }
    }
}

fn software_list(ctx: &Ctx, a: &Args) -> Result<Value> {
    let kind = a.opt_str("kind")?;
    let only = a.opt_bool("installed")?;
    let jobs = lock(&ctx.jobs).clone();
    let found = lock(&ctx.local).clone();
    let list: Vec<Value> = catalog::all()
        .into_iter()
        .filter(|x| kind.is_none_or(|k| kind_name(x.kind) == k))
        .map(|x| (x.installed(&ctx.paths), x))
        .filter(|(on, _)| only.is_none_or(|o| o == *on))
        .map(|(installed, x)| {
            let brew = installed.then(|| found.iter().find(|f| f.matches_app(&ctx.paths, &x))).flatten();
            let version = if x.version.is_empty() {
                brew.map(|f| f.version.clone()).unwrap_or_default()
            } else {
                x.version.clone()
            };
            let job = jobs.get(&x.name);
            json!({
                "name": x.name,
                "kind": kind_name(x.kind),
                "version": version,
                "installed": installed,
                "newer": brew.map(|f| f.latest.clone()).filter(|l| !l.is_empty()),
                "job": job.map(|j| j.status.clone()),
            })
        })
        .collect();
    Ok(json!(list))
}

fn software_install(ctx: &Ctx, a: &Args) -> Result<Value> {
    let x = find_app(a.str("name")?)?;
    if x.installed(&ctx.paths) && !lock(&ctx.jobs).contains_key(&x.name) {
        return Ok(json!({ "job": x.name, "state": "installed already" }));
    }
    let job = x.name.clone();
    run_job(ctx, &job, a.wait()?, move |ctx| store::start_install(ctx, x))
}

fn software_uninstall(ctx: &Ctx, a: &Args) -> Result<Value> {
    let x = find_app(a.str("name")?)?;
    ensure!(x.installed(&ctx.paths), "{} is not installed", x.name);
    let job = x.name.clone();
    let note = store::uninstall_text(ctx, &x);
    let mut v = run_job(ctx, &job, a.wait()?, move |ctx| store::uninstall(ctx, x))?;
    v["note"] = json!(note);
    Ok(v)
}

/// The service of a PHP version: "8.4", "PHP-8.4", or a custom one by its name.
fn php_service(ctx: &Ctx, name: &str) -> Result<(String, String)> {
    let name = name.trim();
    let all = service::all(&ctx.paths);
    let php = all.iter().filter(|s| s.kind == Kind::Php);
    let wanted = format!("PHP-{name}");
    let hit = php
        .clone()
        .find(|s| s.name.eq_ignore_ascii_case(name) || s.name.eq_ignore_ascii_case(&wanted));
    let s = hit.with_context(|| {
        let names: Vec<&str> = php.map(|s| s.name.as_str()).collect();
        format!("There is no PHP {name}; there are {}", names.join(", "))
    })?;
    let series = custom::php_version(&s.name).context("PHP")?;
    Ok((s.name.clone(), series))
}

fn php_extensions(ctx: &Ctx, a: &Args) -> Result<Value> {
    let (name, series) = php_service(ctx, a.str("php")?)?;
    let list: Vec<Value> = php::extensions()
        .iter()
        .map(|e| json!({ "name": e.name, "installed": php::ext_installed(&ctx.paths, &series, e) }))
        .collect();
    Ok(json!({ "php": name, "folder": php::ext_dir(&ctx.paths, &series).ok().map(slash), "extensions": list }))
}

fn php_extension_install(ctx: &Ctx, a: &Args) -> Result<Value> {
    let (name, series) = php_service(ctx, a.str("php")?)?;
    let ext = a.str("extension")?.trim().to_ascii_lowercase();
    let e = php::extensions().iter().find(|e| e.name == ext);
    let e = e.with_context(|| format!("MServer cannot add the extension {ext}; `php_extensions` lists those it can"))?;
    if php::ext_installed(&ctx.paths, &series, e) {
        return Ok(json!({ "state": "there already" }));
    }
    let job = format!("{name} {ext}");
    let j = job.clone();
    run_job(ctx, &job, a.wait()?, move |ctx| store::start_extension(ctx, j, name, ext))
}

fn jobs(ctx: &Ctx, a: &Args) -> Result<Value> {
    if let (Some(job), Some(seconds)) = (a.opt_str("job")?, a.opt_u64("wait_seconds")?) {
        wait(ctx, job, seconds.min(1800));
    }
    let finished: Vec<Value> = outcomes()
        .into_iter()
        .rev()
        .map(|(job, o)| {
            json!({
                "job": job,
                "ok": o.ok,
                "error": (!o.ok).then_some(o.text),
                "seconds_ago": o.at.elapsed().as_secs(),
            })
        })
        .collect();
    Ok(json!({ "running": running_jobs(ctx), "finished": finished }))
}

fn job_cancel(ctx: &Ctx, a: &Args) -> Result<Value> {
    let job = a.str("job")?;
    let jobs = lock(&ctx.jobs);
    let j = jobs.get(job).with_context(|| format!("No job {job} runs"))?;
    ensure!(j.can_cancel, "{job} cannot be cancelled at this point");
    j.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    Ok(json!({ "job": job, "state": "cancelling" }))
}

// ---- files ---------------------------------------------------------------------------------

/// The real path, with links resolved where it exists.
fn real(p: &Path) -> PathBuf {
    let plain = |p: PathBuf| match p.to_string_lossy().strip_prefix(r"\\?\") {
        Some(s) => PathBuf::from(s),
        None => p,
    };
    if let Ok(c) = p.canonicalize() {
        return plain(c);
    }
    match (p.parent().and_then(|d| d.canonicalize().ok()), p.file_name()) {
        (Some(d), Some(n)) => plain(d.join(n)),
        _ => p.to_path_buf(),
    }
}

/// Files of MServer's that agents may read and change: its data folder, the files of services and
/// of software on this computer, and the hosts file. Website folders are the agent's business.
fn allowed_file(ctx: &Ctx, given: &str) -> Result<PathBuf> {
    let given = given.trim();
    if given.eq_ignore_ascii_case("hosts") {
        return Ok(sys::hosts_path());
    }
    let p = PathBuf::from(given);
    // A missing folder is not resolved, so `..` could lead out unseen.
    ensure!(
        !p.components().any(|c| c == Component::ParentDir),
        "Give the path without \"..\""
    );
    let p = if p.is_absolute() { p } else { ctx.paths.root().join(p) };
    let r = real(&p);
    let same = |q: &Path| sys::same_path(&real(q), &r);
    let inside = r.starts_with(real(ctx.paths.root()))
        || same(&sys::hosts_path())
        || service::all(&ctx.paths).iter().any(|s| s.files.iter().any(|f| same(&f.1)))
        || lock(&ctx.local).iter().filter_map(Found::conf).any(|c| same(&c));
    ensure!(
        inside,
        "Only MServer's own files can be read and changed here: its data folder, the files `service_list` and `site_get` give, and \"hosts\""
    );
    Ok(p)
}

fn file_read(ctx: &Ctx, a: &Args) -> Result<Value> {
    let path = allowed_file(ctx, a.str("path")?)?;
    ensure!(
        path.is_file(),
        "{} does not exist (yet); logs only exist once something was written to them",
        path.display()
    );
    let loaded = textfile::read(&path)?;
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or_default();
    let mut text = loaded.text;
    let mut cut = loaded.cut.is_some();
    if let Some(n) = a.opt_u64("tail_lines")? {
        let lines: Vec<&str> = text.lines().collect();
        if lines.len() > n as usize {
            text = lines[lines.len() - n as usize..].join("\n");
            cut = true;
        }
    }
    const LIMIT: usize = 200_000;
    if text.len() > LIMIT {
        let from = (text.len() - LIMIT..text.len()).find(|i| text.is_char_boundary(*i)).unwrap_or(0);
        text = text[from..].to_string();
        cut = true;
    }
    Ok(json!({
        "path": slash(&path),
        "size": size,
        "encoding": loaded.encoding.label(),
        "crlf": loaded.crlf,
        "only_the_end": cut,
        "text": text,
    }))
}

fn file_write(ctx: &Ctx, a: &Args) -> Result<Value> {
    let path = allowed_file(ctx, a.str("path")?)?;
    ensure!(!textfile::is_log(&path), "Logs are not written");
    let content = a.str("content")?.replace("\r\n", "\n");
    let (encoding, crlf) = if path.exists() {
        let old = textfile::read(&path)?;
        ensure!(
            !old.read_only(),
            "{} is too long or not text; MServer does not change it",
            path.display()
        );
        (old.encoding, old.crlf)
    } else {
        let dir = path.parent().context("no folder")?;
        if !dir.is_dir() {
            // New folders only in the data folder; elsewhere a typo is likelier than a wish.
            ensure!(
                real(dir).starts_with(real(ctx.paths.root())),
                "The folder of {} does not exist",
                path.display()
            );
            std::fs::create_dir_all(dir).with_context(|| dir.display().to_string())?;
        }
        (textfile::Encoding::Utf8, false)
    };
    let bytes = textfile::encode(&content, encoding, crlf)
        .or_else(|_| textfile::encode(&content, textfile::Encoding::Utf8, crlf))
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    match textfile::write(&path, &bytes) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => textfile::write_elevated(&path, &bytes)?,
        Err(e) => return Err(anyhow::Error::from(e).context(path.display().to_string())),
    }
    Ok(json!({ "path": slash(&path), "bytes": bytes.len() }))
}

// ---- custom programs, tools ----------------------------------------------------------------

fn custom_json(c: &custom::Custom) -> Value {
    json!({
        "name": c.name,
        "label": c.label,
        "kind": kind_name(c.kind),
        "exe": c.exe,
        "control": c.control,
        "start_args": c.start_args,
        "stop_args": c.stop_args,
        "port": (c.port != 0).then_some(c.port),
        "conf": c.conf,
        "desc": c.desc,
    })
}

fn custom_list(ctx: &Ctx, _: &Args) -> Result<Value> {
    Ok(json!(custom::load(&ctx.paths)?.iter().map(custom_json).collect::<Vec<_>>()))
}

fn custom_save(ctx: &Ctx, a: &Args) -> Result<Value> {
    let all = custom::load(&ctx.paths)?;
    let old = a.opt_str("old_name")?;
    let mut item = match old {
        Some(o) => all.iter().find(|c| c.name == o).cloned().with_context(|| format!("There is no custom program {o}"))?,
        None => custom::Custom {
            name: String::new(),
            label: String::new(),
            kind: Kind::Server,
            exe: String::new(),
            control: String::new(),
            start_args: String::new(),
            stop_args: String::new(),
            port: 0,
            conf: String::new(),
            desc: String::new(),
        },
    };
    item.name = a.str("name")?.trim().into();
    for (k, field) in [
        ("label", &mut item.label),
        ("exe", &mut item.exe),
        ("control", &mut item.control),
        ("start_args", &mut item.start_args),
        ("stop_args", &mut item.stop_args),
        ("conf", &mut item.conf),
        ("desc", &mut item.desc),
    ] {
        if let Some(v) = a.opt_str(k)? {
            *field = v.trim().into();
        }
    }
    if let Some(k) = a.opt_str("kind")? {
        item.kind = match k {
            "server" => Kind::Server,
            "php" => Kind::Php,
            "tool" => Kind::Tool,
            _ => bail!("`kind` is server, php or tool"),
        };
    }
    if a.has("port") {
        item.port = a.opt_u64("port")?.unwrap_or(0).min(65535) as u16;
    }
    custom::put(&ctx.paths, old, &item)?;
    on_ui(ctx, crate::customs::changed)?;
    Ok(custom_json(&item))
}

fn custom_remove(ctx: &Ctx, a: &Args) -> Result<Value> {
    let name = a.str("name")?;
    ensure!(
        custom::load(&ctx.paths)?.iter().any(|c| c.name == name),
        "There is no custom program {name}"
    );
    custom::remove(&ctx.paths, name)?;
    on_ui(ctx, crate::customs::changed)?;
    Ok(json!({ "removed": name }))
}

fn mysql_reset_password(ctx: &Ctx, a: &Args) -> Result<Value> {
    let password = a.str("password")?;
    ensure!(!password.is_empty(), "The password must not be empty");
    let installed = crate::tools::installed_mysql(ctx);
    ensure!(!installed.is_empty(), "MySQL is not installed");
    let series = match a.opt_str("version")? {
        Some(v) => {
            let v = v.trim().trim_start_matches("MySQL-").to_string();
            ensure!(installed.contains(&v), "MySQL {v} is not installed; there is {}", installed.join(", "));
            v
        }
        None => installed.last().cloned().unwrap_or_default(),
    };
    let r = mysql::reset_password(&ctx.paths, &series, password);
    ctx.wake();
    r?;
    Ok(json!({ "mysql": series, "user": "root", "changed": true }))
}

fn ports_list(_: &Ctx, a: &Args) -> Result<Value> {
    let search = a.opt_str("search")?.unwrap_or_default().trim().to_lowercase();
    let mut list = sys::listeners();
    list.sort_by(|a, b| (a.port, a.pid, &a.addr).cmp(&(b.port, b.pid, &b.addr)));
    list.dedup_by(|b, a| a.port == b.port && a.pid == b.pid);
    let mut paths = std::collections::HashMap::new();
    let out: Vec<Value> = list
        .into_iter()
        .map(|l| {
            let path = paths
                .entry(l.pid)
                .or_insert_with(|| sys::path_of(l.pid).map(slash).unwrap_or_default())
                .clone();
            (l, path)
        })
        .filter(|(l, path)| {
            search.is_empty()
                || l.port.to_string().starts_with(&search)
                || l.pid.to_string() == search
                || path.to_lowercase().contains(&search)
        })
        .map(|(l, path)| json!({ "port": l.port, "address": l.addr, "pid": l.pid, "program": path }))
        .collect();
    Ok(json!(out))
}

fn process_kill(ctx: &Ctx, a: &Args) -> Result<Value> {
    let pid = a.opt_u64("pid")?.context("`pid` is required")? as u32;
    let ports: Vec<u16> = sys::listeners().iter().filter(|l| l.pid == pid).map(|l| l.port).collect();
    ensure!(
        !ports.is_empty(),
        "Process {pid} listens on no port; only such programs are ended here"
    );
    let program = sys::path_of(pid).map(slash).unwrap_or_default();
    service::kill(pid)?;
    std::thread::sleep(Duration::from_millis(300));
    ctx.wake();
    Ok(json!({ "ended": pid, "program": program, "ports": ports }))
}

// ---- settings ------------------------------------------------------------------------------

fn settings_get(ctx: &Ctx, _: &Args) -> Result<Value> {
    let s = ctx.settings();
    let services = service::all(&ctx.paths);
    let mut start_all = vec![json!({ "name": app::SITE_PHP, "label": "PHP used by websites" })];
    start_all.extend(services.iter().map(|x| json!({ "name": x.name, "label": x.label })));
    Ok(json!({
        "language": crate::prefs::language(&s),
        "theme_mode": s.theme_mode,
        "theme_color": s.theme_color,
        "colors": crate::prefs::COLORS,
        "start_all": s.one_click,
        "start_all_choices": start_all,
        "auto_restart": s.auto_restart,
        "start_on_open": s.start_on_open,
        "timer_enabled": s.timer_enabled,
        "timer_minutes": s.timer_seconds / 60,
        "timer_services": s.timer_services,
        "terminal": s.enable_env,
        "php_cli_version": s.php_cli_version,
        "php_cli_choices": crate::prefs::cli_versions(ctx),
        "composer": s.enable_composer,
        "text_editor": s.text_editor,
        "website_dir": slash(s.website_dir(&ctx.paths)),
        "agents": { "enabled": s.agent_enabled, "port": s.agent_port },
    }))
}

fn settings_update(ctx: &Ctx, a: &Args) -> Result<Value> {
    let before = ctx.settings();
    let mut new = before.clone();
    if let Some(v) = a.opt_str("language")? {
        ensure!(["", "zh", "en", "fr"].contains(&v), "`language` is \"\", zh, en or fr");
        new.language = v.into();
    }
    if let Some(v) = a.opt_str("theme_mode")? {
        ensure!(["system", "light", "dark"].contains(&v), "`theme_mode` is system, light or dark");
        new.theme_mode = v.into();
    }
    if let Some(v) = a.opt_str("theme_color")? {
        let hex = v.trim().trim_start_matches('#');
        ensure!(
            hex.len() == 6 && u32::from_str_radix(hex, 16).is_ok(),
            "`theme_color` is #rrggbb"
        );
        new.theme_color = format!("#{}", hex.to_ascii_lowercase());
    }
    let names: Vec<String> = service::all(&ctx.paths).into_iter().map(|s| s.name).collect();
    let check = |list: &[String], k: &str, site_php: bool| -> Result<()> {
        for n in list {
            ensure!(
                names.contains(n) || (site_php && n == app::SITE_PHP),
                "`{k}`: there is no service {n}"
            );
        }
        Ok(())
    };
    if let Some(v) = a.strings("start_all")? {
        check(&v, "start_all", true)?;
        new.one_click = v;
    }
    if let Some(v) = a.strings("timer_services")? {
        check(&v, "timer_services", false)?;
        new.timer_services = v;
    }
    if let Some(v) = a.opt_bool("auto_restart")? {
        new.auto_restart = v;
    }
    if let Some(v) = a.opt_bool("start_on_open")? {
        new.start_on_open = v;
    }
    if let Some(v) = a.opt_bool("timer_enabled")? {
        new.timer_enabled = v;
    }
    if let Some(m) = a.opt_u64("timer_minutes")? {
        ensure!((1..=525_600).contains(&m), "`timer_minutes` is from 1 to 525600");
        new.timer_seconds = m * 60;
    }
    if let Some(v) = a.opt_str("text_editor")? {
        new.text_editor = v.trim().into();
    }
    if let Some(v) = a.opt_str("website_dir")? {
        new.website_dir = v.trim().into();
    }
    if let Some(v) = a.opt_bool("terminal")? {
        new.enable_env = v;
    }
    if let Some(v) = a.opt_str("php_cli_version")? {
        let v = custom::php_version(v.trim()).unwrap_or_else(|| v.trim().to_string());
        let choices = crate::prefs::cli_versions(ctx);
        ensure!(
            v.is_empty() || choices.contains(&v),
            "`php_cli_version`: PHP {v} is not installed; there is {}",
            choices.join(", ")
        );
        new.php_cli_version = v;
    }
    if let Some(v) = a.opt_bool("composer")? {
        new.enable_composer = v;
    }
    // As on the settings page: turned on without a version, the switch would do nothing.
    if new.enable_env && !before.enable_env && new.php_cli_version.is_empty() && !a.has("php_cli_version") {
        new.php_cli_version = crate::prefs::cli_versions(ctx).last().cloned().unwrap_or_default();
    }
    new.enable_composer = new.enable_composer && !new.php_cli_version.is_empty();
    let env = |s: &mserver_core::Settings| (s.enable_env, s.php_cli_version.clone(), s.enable_composer);
    let env_changed = env(&new) != env(&before);
    let (enable_env, php_cli_version, enable_composer) = env(&before);
    app::try_change_settings(ctx, |s| {
        *s = mserver_core::Settings {
            enable_env,
            php_cli_version,
            enable_composer,
            ..new.clone()
        }
    })?;
    if env_changed {
        crate::prefs::set_env_now(ctx, new)?;
    }
    on_ui(ctx, move |ctx| crate::prefs::after_change(ctx, &before))?;
    settings_get(ctx, a)
}

fn reset_configs(ctx: &Ctx, _: &Args) -> Result<Value> {
    install::configure_all(&ctx.paths)?;
    ctx.wake();
    Ok(json!({ "reset": true, "next": "Restart the services that run to use the reset configuration" }))
}

#[cfg(windows)]
fn windows_service(ctx: &Ctx, a: &Args) -> Result<Value> {
    let action = a.str("action")?;
    let data = ctx.paths.root().to_string_lossy().into_owned();
    let r = match action {
        "install" => sys::run_elevated(&["--install-service", "--data", &data]),
        "remove" => sys::run_elevated(&["--remove-service", "--data", &data]),
        "stop" => sys::run_elevated(&["--stop-service"]),
        _ => bail!("`action` is install, remove or stop"),
    };
    ctx.wake();
    let _ = on_ui(ctx, crate::prefs::show);
    r?;
    status(ctx, a).map(|s| json!({ "windows_service": s["windows_service"] }))
}

#[cfg(not(windows))]
fn windows_service(_: &Ctx, _: &Args) -> Result<Value> {
    bail!("Only on Windows")
}

// ---- Node, Python, Java --------------------------------------------------------------------

fn dir_arg(a: &Args) -> Result<Option<PathBuf>> {
    let Some(d) = a.opt_str("project_dir")? else { return Ok(None) };
    let d = PathBuf::from(d.trim());
    ensure!(d.is_absolute(), "`project_dir` must be a whole path");
    ensure!(d.is_dir(), "{} is not a folder", d.display());
    Ok(Some(d))
}

fn runtime<'a>(a: &'a Args<'_>) -> Result<&'a str> {
    let r = a.str("runtime")?;
    ensure!(RUNTIMES.contains(&r), "`runtime` is node, python or java");
    Ok(r)
}

fn runtime_list(ctx: &Ctx, a: &Args) -> Result<Value> {
    let s = ctx.settings();
    let mut v = match runtime(a)? {
        "node" => node_list(ctx)?,
        "python" => python_list(ctx)?,
        _ => java_list(ctx)?,
    };
    v["terminal"] = json!(s.enable_env);
    if !s.enable_env {
        v["note"] = json!("Terminals do not use these yet: settings_update terminal=true turns that on.");
    }
    Ok(v)
}

fn runtime_releases(ctx: &Ctx, a: &Args) -> Result<Value> {
    let search = a.opt_str("search")?.unwrap_or_default();
    match runtime(a)? {
        "node" => {
            let installed = node::installed(&ctx.paths);
            let list: Vec<Value> = node_releases(ctx, search)?
                .into_iter()
                .take(60)
                .map(|r| {
                    json!({
                        "version": r.version,
                        "lts": (!r.lts.is_empty()).then_some(&r.lts),
                        "date": r.date,
                        "installed": installed.contains(&r.version),
                    })
                })
                .collect();
            Ok(json!(list))
        }
        "python" => {
            let installed = python_installed(ctx);
            let list: Vec<Value> = python_releases(ctx, search)?
                .iter()
                .take(60)
                .map(|p| python_json(p, installed.contains(p)))
                .collect();
            Ok(json!(list))
        }
        _ => {
            let all = java_releases(ctx)?;
            let there: Vec<String> = lock(&ctx.java)
                .all
                .iter()
                .filter(|j| j.own_env().is_some())
                .map(|j| j.version.clone())
                .collect();
            let list: Vec<Value> = crate::java::offered(&all, search)
                .into_iter()
                .take(60)
                .map(|v| json!({ "version": v, "lts": java::long_term(v), "installed": there.contains(v) }))
                .collect();
            Ok(json!(list))
        }
    }
}

fn runtime_install(ctx: &Ctx, a: &Args) -> Result<Value> {
    let version = a.str("version")?.trim();
    let wait = a.wait()?;
    match runtime(a)? {
        "node" => {
            let v = node_releases(ctx, version)?
                .into_iter()
                .next()
                .with_context(|| format!("There is no Node {version}"))?
                .version;
            if node::installed(&ctx.paths).contains(&v) {
                return Ok(json!({ "version": v, "state": "installed already" }));
            }
            let job = format!("node {v}");
            run_job(ctx, &job, wait, move |ctx| crate::node::install(ctx, v))
        }
        "python" => {
            let p = python_releases(ctx, version)?
                .into_iter()
                .next()
                .with_context(|| format!("uv offers no Python {version}"))?;
            if python_installed(ctx).contains(&p) {
                return Ok(json!({ "version": p.key, "state": "installed already" }));
            }
            let job = format!("python {}", p.key);
            run_job(ctx, &job, wait, move |ctx| crate::python::install(ctx, p.key))
        }
        _ => {
            let all = java_releases(ctx)?;
            let v = crate::java::offered(&all, version).first().map(|v| v.to_string());
            let v = v.with_context(|| format!("conda-forge has no Java {version}"))?;
            let job = format!("java {v}");
            run_job(ctx, &job, wait, move |ctx| crate::java::install(ctx, v))
        }
    }
}

fn runtime_uninstall(ctx: &Ctx, a: &Args) -> Result<Value> {
    let version = a.str("version")?.trim();
    match runtime(a)? {
        "node" => {
            let v = node_installed_match(ctx, version)?;
            let used: Vec<String> = node::projects(&ctx.paths)
                .unwrap_or_default()
                .iter()
                .filter(|p| p.choice == v)
                .map(|p| slash(&p.dir))
                .collect();
            let r = node::uninstall(&ctx.paths, &v);
            let _ = on_ui(ctx, crate::node::show);
            r?;
            Ok(json!({ "uninstalled": format!("Node {v}"), "projects_that_used_it": used }))
        }
        "python" => {
            let uv = python_uv(ctx)?;
            let p = python_installed_match(ctx, version)?;
            let note = python::removal_text(&ctx.paths, &uv, &p.key);
            let r = python::uninstall(&ctx.paths, &uv, &p.key);
            crate::python::show_again(ctx);
            crate::local::scan(ctx);
            r?;
            Ok(json!({ "uninstalled": p.key, "note": note }))
        }
        _ => {
            let j = java_match(ctx, version)?;
            ensure!(
                j.own_env().is_some(),
                "Java {} at {} was not installed by MServer; uninstall it with local_uninstall",
                j.version,
                j.home.display()
            );
            let note = java::removal_text(&ctx.paths, &j);
            let job = format!("java {}", j.version);
            let mut r = run_job(ctx, &job, a.wait()?, move |ctx| crate::java::uninstall(ctx, j))?;
            r["note"] = json!(note);
            Ok(r)
        }
    }
}

fn runtime_use(ctx: &Ctx, a: &Args) -> Result<Value> {
    let version = a.str("version")?.trim().to_string();
    let dir = dir_arg(a)?;
    let default = version.eq_ignore_ascii_case("default");
    ensure!(!default || dir.is_some(), "\"default\" is for a project: give `project_dir`");
    let p = ctx.paths.clone();
    match runtime(a)? {
        "node" => {
            crate::node::remember(ctx);
            match (&dir, default) {
                (Some(d), true) => node::remove_project(&p, d)?,
                _ => {
                    let choice = node_choice(ctx, &version)?;
                    match &dir {
                        Some(d) => node::set_project(&p, d, &choice)?,
                        None => node::set_global(&p, &choice)?,
                    }
                }
            }
            on_ui(ctx, crate::node::show)?;
            node_list(ctx)
        }
        "python" => {
            crate::python::look_now(ctx)?;
            let env = lock(&ctx.conda).envs.iter().find(|e| e.python.is_some() && e.name == version).cloned();
            let uv = python_uv(ctx).ok();
            if let Some(d) = &dir {
                python::add_project(&p, uv.as_ref(), d)?;
            }
            match (&dir, env, default) {
                (Some(d), _, true) => python::reset_project(&p, d)?,
                (Some(d), Some(e), _) => python::set_project_env(&p, d, Some(&e.dir))?,
                (None, Some(e), _) => python::set_global_env(&p, &e.dir)?,
                (dir, None, _) => {
                    let uv = python_uv(ctx)?;
                    let key = python_installed_match(ctx, &version)?.key;
                    match dir {
                        Some(d) => {
                            // A conda environment chosen before would still come first.
                            python::set_project_env(&p, d, None)?;
                            python::set_project(&p, &uv, d, &key)?
                        }
                        None => python::set_global(&p, &uv, &key)?,
                    }
                }
            }
            on_ui(ctx, crate::python::show)?;
            python_list(ctx)
        }
        _ => {
            java_fresh(ctx)?;
            let home = if default { None } else { Some(java_match(ctx, &version)?.home) };
            let all = lock(&ctx.java).all.clone();
            java::take_over(&p, &all)?;
            match (&dir, home) {
                (Some(d), home) => {
                    java::add_project(&p, d)?;
                    java::set_project(&p, d, home.as_deref())?;
                }
                (None, Some(h)) => java::set_global(&p, &h)?,
                (None, None) => unreachable!(),
            }
            java_fresh(ctx)?;
            on_ui(ctx, crate::java::show)?;
            java_list(ctx)
        }
    }
}

fn runtime_project_remove(ctx: &Ctx, a: &Args) -> Result<Value> {
    let d = a.str("project_dir")?;
    let d = Path::new(d.trim());
    match runtime(a)? {
        "node" => {
            node::remove_project(&ctx.paths, d)?;
            on_ui(ctx, crate::node::show)?;
        }
        "python" => {
            python::remove_project(&ctx.paths, d)?;
            on_ui(ctx, crate::python::show)?;
        }
        _ => {
            java::remove_project(&ctx.paths, d)?;
            on_ui(ctx, crate::java::show)?;
        }
    }
    Ok(json!({ "removed": slash(d) }))
}

// Node

fn node_releases(ctx: &Ctx, search: &str) -> Result<Vec<node::Release>> {
    if lock(&ctx.releases).is_empty() {
        let list = node::releases()?;
        *lock(&ctx.releases) = list;
    }
    let all = lock(&ctx.releases).clone();
    let search = search.trim().trim_start_matches('v').to_lowercase();
    if search == "lts" {
        return Ok(newest_of_each(all.into_iter().filter(|r| !r.lts.is_empty()).collect()));
    }
    if search.is_empty() {
        return Ok(newest_of_each(all));
    }
    // "22" is 22.x, not 220.
    let fits = |v: &str| v == search || v.starts_with(&format!("{search}."));
    Ok(all
        .into_iter()
        .filter(|r| fits(&r.version) || r.lts.to_lowercase() == search)
        .collect())
}

fn newest_of_each(all: Vec<node::Release>) -> Vec<node::Release> {
    let mut last = None;
    all.into_iter()
        .filter(|r| {
            let major = node::choose::parse_version(&r.version).map(|v| v[0]);
            std::mem::replace(&mut last, major) != major
        })
        .collect()
}

fn node_installed_match(ctx: &Ctx, version: &str) -> Result<String> {
    let v = version.trim().trim_start_matches('v');
    let mut installed = node::installed(&ctx.paths);
    installed.sort_by_key(|v| std::cmp::Reverse(node::choose::parse_version(v)));
    let hit = installed.iter().find(|i| *i == v || i.starts_with(&format!("{v}.")));
    hit.cloned().with_context(|| {
        format!(
            "Node {v} is not installed by MServer; installed: {}",
            if installed.is_empty() { "none".into() } else { installed.join(", ") }
        )
    })
}

/// A version of MServer's, or the folder of a Node found on this computer.
fn node_choice(ctx: &Ctx, version: &str) -> Result<String> {
    if let Ok(v) = node_installed_match(ctx, version) {
        return Ok(v);
    }
    let found = lock(&ctx.local).clone();
    let v = version.trim().trim_start_matches('v');
    let other = local::nodes(&found).into_iter().find(|f| {
        let plain = node::plain_version(&f.version);
        plain == v || plain.starts_with(&format!("{v}.")) || sys::same_path(&f.node_folder(), Path::new(version))
    });
    let other = other.with_context(|| {
        format!("Node {v} is neither installed by MServer nor found on this computer; install it with runtime_install")
    })?;
    Ok(other.node_folder().display().to_string())
}

fn node_list(ctx: &Ctx) -> Result<Value> {
    let config = node::config(&ctx.paths)?;
    let found = lock(&ctx.local).clone();
    let others: Vec<Value> = local::nodes(&found)
        .iter()
        .map(|f| json!({ "version": node::plain_version(&f.version), "folder": slash(f.node_folder()), "id": f.id }))
        .collect();
    let mut installed = node::installed(&ctx.paths);
    installed.sort_by_key(|v| std::cmp::Reverse(node::choose::parse_version(v)));
    Ok(json!({
        "installed": installed,
        "on_this_computer": others,
        "global": config.global,
        "projects": config.projects.iter().map(|(d, c)| json!({ "dir": slash(d), "version": c })).collect::<Vec<_>>(),
        "jobs": running_jobs(ctx).into_iter().filter(|j| j["job"].as_str().is_some_and(|n| n.starts_with("node "))).collect::<Vec<_>>(),
    }))
}

// Python

fn python_uv(ctx: &Ctx) -> Result<python::Uv> {
    crate::python::look_now(ctx)?;
    lock(&ctx.python).uv.clone().context("There is no uv (0.8 or newer). Install it with software_install name=uv")
}

fn python_installed(ctx: &Ctx) -> Vec<Python> {
    crate::python::folder(ctx).map(|d| python::choose::installed(&d)).unwrap_or_default()
}

fn python_json(p: &Python, installed: bool) -> Value {
    json!({
        "key": p.key,
        "version": p.version,
        "name": crate::python::name_of(p),
        "installed": installed,
    })
}

fn python_releases(ctx: &Ctx, search: &str) -> Result<Vec<Python>> {
    let uv = python_uv(ctx)?;
    if lock(&ctx.python).releases.is_empty() {
        let list = python::releases(&ctx.paths, &uv)?;
        lock(&ctx.python).releases = list;
    }
    let all = lock(&ctx.python).releases.clone();
    Ok(crate::python::offered(&all, search).into_iter().cloned().collect())
}

fn python_installed_match(ctx: &Ctx, version: &str) -> Result<Python> {
    let installed = python_installed(ctx);
    let v = version.trim();
    let hit = installed
        .iter()
        .find(|p| p.key == v)
        .or_else(|| installed.iter().find(|p| p.version == v && p.usual()))
        .or_else(|| installed.iter().find(|p| p.usual() && p.version.starts_with(&format!("{v}."))))
        .or_else(|| installed.iter().find(|p| p.version.starts_with(v)));
    hit.cloned().with_context(|| {
        let names: Vec<String> = installed.iter().map(|p| p.key.clone()).collect();
        format!(
            "Python {v} is not installed by uv; installed: {}",
            if names.is_empty() { "none".into() } else { names.join(", ") }
        )
    })
}

fn python_list(ctx: &Ctx) -> Result<Value> {
    crate::python::look_now(ctx)?;
    let uv = lock(&ctx.python).uv.clone();
    let installed = python_installed(ctx);
    let spec = python::global_spec();
    let global_env = python::global_env(&ctx.paths);
    let global = spec.as_deref().and_then(|s| python::choose::matching(s, &installed)).map(|p| p.key.clone());
    let envs: Vec<Value> = crate::conda::with_python(ctx)
        .iter()
        .map(|e| {
            json!({
                "name": e.name,
                "dir": slash(&e.dir),
                "python": e.python,
                "base": e.base,
                "global": global_env.as_ref().is_some_and(|g| sys::same_path(g, &e.dir)),
            })
        })
        .collect();
    let picks = lock(&ctx.python).picks.clone();
    let projects: Vec<Value> = python::projects(&ctx.paths)?
        .iter()
        .map(|p| {
            json!({
                "dir": slash(&p.dir),
                "python_version_file": p.spec,
                "conda_env": p.env.as_ref().map(slash),
                "requires_python": p.requires,
                "version_by_requires_python": picks.iter().find(|x| x.dir == p.dir).map(|x| &x.version),
            })
        })
        .collect();
    let conda = lock(&ctx.conda).conda.clone();
    Ok(json!({
        "uv": uv.as_ref().map(|u| json!({ "version": u.version, "path": slash(&u.exe), "installed_by_mserver": u.own })),
        "conda": conda.as_ref().map(|c| json!({ "version": c.label(), "path": slash(&c.exe), "installed_by_mserver": c.own })),
        "installed": installed.iter().map(|p| python_json(p, true)).collect::<Vec<_>>(),
        "global": match &global_env {
            Some(e) => json!({ "conda_env": slash(e) }),
            None => json!({ "uv_pin": spec, "key": global }),
        },
        "conda_envs": envs,
        "projects": projects,
        "jobs": running_jobs(ctx).into_iter().filter(|j| j["job"].as_str().is_some_and(|n| n.starts_with("python ") || n.starts_with("conda "))).collect::<Vec<_>>(),
    }))
}

// Java

/// conda, its environments and the Javas, as they are now.
fn java_fresh(ctx: &Ctx) -> Result<()> {
    crate::conda::refresh(ctx)
}

fn java_releases(ctx: &Ctx) -> Result<Vec<String>> {
    java_fresh(ctx)?;
    let conda = crate::conda::conda(ctx)
        .context("There is no conda. Install micromamba first: software_install name=micromamba")?;
    if lock(&ctx.java).releases.is_empty() {
        let list = java::releases(&ctx.paths, &conda)?;
        lock(&ctx.java).releases = list;
    }
    Ok(lock(&ctx.java).releases.clone())
}

fn java_match(ctx: &Ctx, version: &str) -> Result<java::Java> {
    java_fresh(ctx)?;
    let all = lock(&ctx.java).all.clone();
    let v = version.trim();
    let hit = all
        .iter()
        .find(|j| j.version == v || sys::same_path(&j.home, Path::new(v)))
        .or_else(|| all.iter().find(|j| j.version.starts_with(&format!("{v}."))));
    hit.cloned().with_context(|| {
        let names: Vec<&str> = all.iter().map(|j| j.version.as_str()).collect();
        format!(
            "There is no Java {v}; there is {}",
            if names.is_empty() { "none".into() } else { names.join(", ") }
        )
    })
}

fn java_list(ctx: &Ctx) -> Result<Value> {
    java_fresh(ctx)?;
    let all = lock(&ctx.java).all.clone();
    let config = java::config(&ctx.paths)?.unwrap_or_default();
    let list: Vec<Value> = all
        .iter()
        .map(|j| {
            json!({
                "version": j.version,
                "vendor": j.vendor,
                "home": slash(&j.home),
                "installed_by_mserver": j.own_env().is_some(),
                "global": !config.global.as_os_str().is_empty() && sys::same_path(&config.global, &j.home),
                "used_by": java::used_for(&ctx.paths, &j.home),
            })
        })
        .collect();
    let conda = lock(&ctx.conda).conda.clone();
    Ok(json!({
        "conda": conda.as_ref().map(|c| json!({ "version": c.label(), "path": slash(&c.exe) })),
        "javas": list,
        "global": (!config.global.as_os_str().is_empty()).then(|| slash(&config.global)),
        "projects": config.projects.iter().map(|(d, h)| json!({
            "dir": slash(d),
            "java_home": (!h.as_os_str().is_empty()).then(|| slash(h)),
        })).collect::<Vec<_>>(),
        "java_home_elsewhere": java::other_home(&ctx.paths).map(slash),
    }))
}

// conda

fn conda_env_create(ctx: &Ctx, a: &Args) -> Result<Value> {
    let name = a.str("name")?.trim().to_string();
    let want = a.str("python")?.trim().to_string();
    java_fresh(ctx)?;
    let conda = crate::conda::conda(ctx)
        .context("There is no conda. Install micromamba first: software_install name=micromamba")?;
    mserver_core::conda::check_name(&name, &lock(&ctx.conda).envs)?;
    let versions = python::versions_of_conda(&ctx.paths, &conda)?;
    let version = versions
        .iter()
        .find(|v| **v == want)
        .or_else(|| versions.iter().find(|v| v.starts_with(&format!("{want}."))))
        .cloned()
        .with_context(|| format!("conda-forge has no Python {want}; it has {}", versions.join(", ")))?;
    let job = format!("conda {name}");
    let mut r = run_job(ctx, &job, a.wait()?, move |ctx| crate::conda::create_env(ctx, name, version.clone()))?;
    r["python"] = json!(a.str("python")?);
    Ok(r)
}

fn conda_env_remove(ctx: &Ctx, a: &Args) -> Result<Value> {
    let name = a.str("name")?.trim().to_string();
    java_fresh(ctx)?;
    let env = lock(&ctx.conda).envs.iter().find(|e| e.name == name).cloned();
    let env = env.with_context(|| format!("There is no conda environment {name}"))?;
    ensure!(!env.base, "conda's base environment is not deleted");
    let note = python::env_removal_text(&ctx.paths, &env);
    let job = format!("conda {name}");
    let mut r = run_job(ctx, &job, a.wait()?, move |ctx| crate::conda::remove_env(ctx, env))?;
    r["note"] = json!(note);
    Ok(r)
}

// ---- software already here -----------------------------------------------------------------

fn local_list(ctx: &Ctx, a: &Args) -> Result<Value> {
    let never = lock(&ctx.scanned).is_none() && lock(&ctx.local).is_empty();
    if a.opt_bool("rescan")?.unwrap_or(false) || never {
        crate::local::scan(ctx);
        std::thread::sleep(Duration::from_millis(200));
        let until = std::time::Instant::now() + Duration::from_secs(120);
        while ctx.scanning.load(std::sync::atomic::Ordering::Relaxed) && std::time::Instant::now() < until {
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    let list = lock(&ctx.local).clone();
    let states = local::states(&list);
    let busy = lock(&ctx.busy).clone();
    let out: Vec<Value> = list
        .iter()
        .zip(states)
        .map(|(f, s)| {
            json!({
                "id": f.id,
                "name": f.name,
                "version": f.version,
                "server": f.server,
                "running": s.running,
                "port": s.port,
                "program": slash(&f.exe),
                "config": f.conf().map(slash),
                "origin": match &f.origin {
                    local::Origin::Plain => "files".to_string(),
                    local::Origin::WinService(n) => format!("Windows service {n}"),
                    local::Origin::Brew { formula, .. } => format!("Homebrew {formula}"),
                },
                "newer": (!f.latest.is_empty()).then_some(&f.latest),
                "busy": busy.contains(&f.id),
            })
        })
        .collect();
    Ok(json!(out))
}

fn local_found(ctx: &Ctx, id: &str) -> Result<Found> {
    let list = lock(&ctx.local);
    let f = list.iter().find(|f| f.id == id).cloned();
    f.with_context(|| format!("Nothing with the id {id} was found; `local_list` lists what there is"))
}

fn local_upgrade(ctx: &Ctx, a: &Args) -> Result<Value> {
    let f = local_found(ctx, a.str("id")?)?;
    ensure!(
        matches!(f.origin, local::Origin::Brew { .. }),
        "Only software from Homebrew is upgraded by MServer"
    );
    ensure!(!f.latest.is_empty(), "{} is up to date", f.name);
    crate::local::upgrade_now(ctx, &f.id)?;
    Ok(json!({ "upgraded": f.name, "to": f.latest }))
}

fn local_uninstall(ctx: &Ctx, a: &Args) -> Result<Value> {
    let f = local_found(ctx, a.str("id")?)?;
    let list = lock(&ctx.local).clone();
    let plan = mserver_core::removal::plan(&ctx.paths, &f, &list)?;
    let text = plan.text(&ctx.paths);
    if !a.opt_bool("confirm")?.unwrap_or(false) {
        return Ok(json!({
            "plan": text,
            "next": "Show this to the user. Only if they agree, call local_uninstall again with confirm=true.",
        }));
    }
    let said = crate::local::uninstall_now(ctx, plan)?;
    Ok(json!({ "result": said }))
}

fn update_check(_: &Ctx, _: &Args) -> Result<Value> {
    let current = env!("CARGO_PKG_VERSION");
    Ok(match mserver_core::update::check(current)? {
        Some(r) => json!({ "current": current, "newer": r.version, "page": r.page }),
        None => json!({ "current": current, "newer": null }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_is_described() {
        let mut names: Vec<&str> = LIST.iter().map(|t| t.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), LIST.len(), "names are unique");
        for t in LIST {
            let s = (t.schema)();
            assert_eq!(s["type"], "object");
            for r in s["required"].as_array().into_iter().flatten() {
                assert!(s["properties"].get(r.as_str().unwrap()).is_some(), "{}: {r}", t.name);
            }
            assert!(t.description.len() > 30, "{}", t.name);
            assert!(!(t.read_only && t.destructive), "{}", t.name);
        }
    }

    #[test]
    fn arguments_are_read_kindly() {
        let v = json!({ "a": "x y,z", "b": ["p", " q "], "n": "42", "t": "true", "nil": null });
        let a = Args(&v);
        assert_eq!(a.strings("a").unwrap().unwrap(), ["x", "y", "z"]);
        assert_eq!(a.strings("b").unwrap().unwrap(), ["p", "q"]);
        assert_eq!(a.opt_u64("n").unwrap(), Some(42));
        assert_eq!(a.opt_bool("t").unwrap(), Some(true));
        assert_eq!(a.opt_str("nil").unwrap(), None);
        assert!(a.str("missing").is_err());
        assert!(a.opt_bool("a").is_err());
        assert_eq!(a.wait().unwrap(), 45);
    }

    #[test]
    fn misspelt_arguments_are_named() {
        let t = find("site_get").unwrap();
        assert!(known_arguments(t, &json!({ "site": "shop.test" })).is_ok());
        let e = known_arguments(t, &json!({ "domain": "shop.test" })).unwrap_err();
        assert!(e.contains("does not take domain") && e.contains("It takes: site"), "{e}");
        let e = known_arguments(find("status").unwrap(), &json!({ "x": 1 })).unwrap_err();
        assert!(e.ends_with("It takes: nothing"), "{e}");
    }
}
