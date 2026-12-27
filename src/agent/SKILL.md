---
name: mserver
description: Manage the local web stack of MServer on this computer - start, stop and restart Nginx, PHP, MySQL, Redis, MongoDB and Memcached; add or change Nginx websites (domains, PHP version, HTTPS, rewrite rules, hosts file); install software and PHP extensions; read logs and edit configuration files; choose the Node, Python and Java versions of terminals and projects. Use it whenever the user asks about local websites, local servers or development runtimes that MServer manages, or when a local site shows 502, 404 or will not start.
---

# MServer

MServer is a desktop program that runs a local web development stack. Everything it can do in its
window, an agent can do through its tools. They act on the running MServer, so the window shows
the result at once.

## How to reach it

- **MCP**: when the `mserver` MCP server is connected, call its tools directly (`status`,
  `service_control`, `site_create`, ...).
- **Command line**, for agents without MCP:

  ```sh
  # every tool and its arguments
  {{CALL}}
  # the full schema of one tool
  {{CALL}} <tool> --help
  # examples
  {{CALL}} status
  {{CALL}} service_control action=restart names='["Nginx"]'
  {{CALL}} site_create '{"domain":"shop.test","php":"8.4"}'
  ```

  Arguments are one JSON object, `-` to read it from standard input, or `name=value` pairs whose
  values are read as JSON when they can be (`true`, `8080`, `["a","b"]`). The result is printed
  as JSON; on failure the message goes to standard error and the exit code is 1. In PowerShell,
  prefer `-` with a here-string, as PowerShell may change quotes inside arguments.

If a call answers that MServer does not let AI agents in, ask the user to turn on
"Let AI agents control MServer" in MServer under Settings → AI agents. MServer starts by itself
in the background when it is not running.

## First steps

1. `status`: what is installed and running, the data folder, jobs under way.
2. Before changing a website, `site_list` (it also lists the PHP versions and rewrite templates
   there are) and `site_get` for the one in question.
3. Before changing a service's configuration, `service_list` to find its files.

## Facts worth knowing

- Ports: Nginx 80 on Windows and 8080 on macOS (HTTPS 443 / 8443); PHP x.y listens on 90xy for
  FastCGI (8.4 → 9084); MySQL 3306 with user `root`, password `root` unless changed; Redis 6379;
  MongoDB 27017; Memcached 11211.
- A website is one Nginx file in the data folder's `etc/nginx/conf/vhosts`. Its domain and port name the
  file and cannot change; to change them, delete the site and create it again (its files stay).
- `sync_hosts` (on by default) writes the site's domains to the hosts file, which asks the user for
  administrator rights on Windows. Domains ending in `.test` or `.localhost` are good choices.
- With "Apply changes at once" on (the default), saving a website reloads Nginx and starts the PHP it
  needs; installing a PHP extension restarts that PHP. Otherwise restart them yourself. If that PHP
  does not start, the website is saved all the same and the answer has a `warning` that says why.
- After `file_write` to a configuration file, restart its service with `service_control`.
- Installing takes from seconds to many minutes. Tools that install wait `wait_seconds` (45 by
  default); if the job is still running, call `jobs` with `wait_seconds` until it ends.
- Node, Python and Java versions apply in terminals only after the setting `terminal` is on
  (`settings_update {"terminal": true}`); new terminals pick them up.

## Recipes

- **A site shows 502 Bad Gateway**: its PHP is not running. `site_get` shows which PHP it uses;
  start `PHP-x.y` with `service_control`, then read the site's error log with `file_read`.
- **A service will not start**: the error says why. "Port ... is in use by ..." names the program; ask
  the user before calling `service_control` again with `free_port: true` or `process_kill`. Otherwise
  read the service's log (`service_list` lists it) with `file_read` and `tail_lines`.
- **New PHP project**: `software_install` PHP-8.4 if needed, `site_create` with `domain`, `root` and
  `php`, a `rewrite_template` such as Laravel or WordPress, then open `url` from the answer.
- **Change php.ini**: `service_list` name=PHP-8.4 gives its path; `file_read`, `file_write`, then
  `service_control` restart.
- **Project needs Node 20**: `runtime_install` runtime=node version=20, then
  `runtime_use` runtime=node version=20 project_dir=<folder>.

## Be careful

Uninstalling software, deleting websites or conda environments, ending programs, resetting
configuration files and changing MySQL passwords cannot be undone by MServer. Tell the user what
will happen and get their agreement first. Databases and website files are never deleted by these
tools, but services stop while they are being changed.
