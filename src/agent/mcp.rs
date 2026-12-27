//! The JSON-RPC messages of the Model Context Protocol. Only tools are offered; every answer goes
//! with its request, so the server never has to speak first.

use super::tools;
use serde_json::{json, Value};

/// Newest first. An agent that asks for another one is offered the newest.
pub const VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const INSTRUCTIONS: &str = "MServer manages a local web development stack: Nginx websites, PHP, MySQL, \
Redis, MongoDB, Memcached, custom servers, and the Node, Python and Java versions that terminals use. \
Start with `status`. Services are started and stopped with `service_control`; websites live in Nginx and \
are changed with the `site_*` tools, which reload Nginx and keep the hosts file in step. Configuration and \
log files are listed by `service_list` and `site_get`, and read or changed with `file_read` and \
`file_write`; restart the service after changing its configuration. Installing takes a while: such tools \
wait up to `wait_seconds` and otherwise tell you to call `jobs`. Removing software, deleting websites, \
ending programs and resetting configuration cannot be undone by MServer: say what will happen and make \
sure the user wants it first.";

/// Answers one message or a batch of them; `None` when nothing goes back, as for notifications.
/// `call` runs a tool that exists and returns its result.
pub fn answer(body: &[u8], call: &dyn Fn(&str, &Value) -> Value) -> Option<Value> {
    let msg: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => return Some(error(Value::Null, -32700, &format!("Parse error: {e}"))),
    };
    match msg {
        Value::Array(list) if list.is_empty() => Some(error(Value::Null, -32600, "Invalid Request")),
        Value::Array(list) => {
            let out: Vec<Value> = list.iter().filter_map(|m| one(m, call)).collect();
            (!out.is_empty()).then_some(Value::Array(out))
        }
        m => one(&m, call),
    }
}

/// Whether this message wants a tool to run, which can take a while.
pub fn is_tool_call(msg: &Value) -> bool {
    msg.get("method").and_then(Value::as_str) == Some("tools/call")
}

pub fn one(msg: &Value, call: &dyn Fn(&str, &Value) -> Value) -> Option<Value> {
    let id = msg.get("id").cloned();
    let Some(method) = msg.get("method").and_then(Value::as_str) else {
        // An answer to a question the server never asks, or nonsense.
        let answer = msg.get("result").is_some() || msg.get("error").is_some();
        return id.filter(|_| !answer).map(|id| error(id, -32600, "Invalid Request"));
    };
    // Notifications want no answer.
    let id = id?;
    let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
    let result = match method {
        "initialize" => Ok(initialize(&params)),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools::definitions() })),
        "tools/call" => tool_call(&params, call),
        _ => Err((-32601, format!("Method not found: {method}"))),
    };
    Some(match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err((code, text)) => error(id, code, &text),
    })
}

fn tool_call(params: &Value, call: &dyn Fn(&str, &Value) -> Value) -> Result<Value, (i64, String)> {
    let name = params.get("name").and_then(Value::as_str);
    let name = name.ok_or((-32602, "params.name is missing".to_string()))?;
    if tools::find(name).is_none() {
        return Err((-32602, format!("Unknown tool: {name}")));
    }
    let args = params.get("arguments").filter(|a| !a.is_null()).cloned();
    let args = args.unwrap_or_else(|| json!({}));
    if !args.is_object() {
        return Err((-32602, "arguments must be an object".into()));
    }
    Ok(call(name, &args))
}

fn initialize(params: &Value) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    let version = asked.filter(|v| VERSIONS.contains(v)).unwrap_or(VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "mserver", "title": "MServer", "version": env!("CARGO_PKG_VERSION") },
        "instructions": INSTRUCTIONS,
    })
}

pub fn error(id: Value, code: i64, text: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": text } })
}

/// What a tool says, as text; data goes as JSON.
pub fn success(v: Value) -> Value {
    let text = match v {
        Value::String(s) => s,
        v => serde_json::to_string_pretty(&v).unwrap_or_default(),
    };
    json!({ "content": [{ "type": "text", "text": text }], "isError": false })
}

pub fn failure(text: &str) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": true })
}

/// The text of a tool's result, and whether it failed.
pub fn text_of(result: &Value) -> (String, bool) {
    let text = result["content"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    (text, result["isError"].as_bool().unwrap_or(false))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(body: &str) -> Option<Value> {
        answer(body.as_bytes(), &|name, args| success(json!({ "ran": name, "with": args })))
    }

    #[test]
    fn the_handshake() {
        let r = ask(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"t","version":"1"}}}"#).unwrap();
        assert_eq!(r["id"], 1);
        assert_eq!(r["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(r["result"]["serverInfo"]["name"], "mserver");
        assert!(r["result"]["capabilities"]["tools"].is_object());
        // One it does not know gets the newest.
        let r = ask(r#"{"jsonrpc":"2.0","id":"a","method":"initialize","params":{"protocolVersion":"2099-01-01"}}"#).unwrap();
        assert_eq!(r["result"]["protocolVersion"], VERSIONS[0]);
        assert_eq!(ask(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#), None);
        assert_eq!(ask(r#"{"jsonrpc":"2.0","id":2,"method":"ping"}"#).unwrap()["result"], json!({}));
    }

    #[test]
    fn tools_are_listed_and_called() {
        let r = ask(r#"{"jsonrpc":"2.0","id":3,"method":"tools/list"}"#).unwrap();
        let tools = r["result"]["tools"].as_array().unwrap();
        assert!(tools.iter().any(|t| t["name"] == "status"));
        for t in tools {
            assert_eq!(t["inputSchema"]["type"], "object", "{}", t["name"]);
            assert!(!t["description"].as_str().unwrap().is_empty());
        }
        let r = ask(r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"status"}}"#).unwrap();
        let (text, failed) = text_of(&r["result"]);
        assert!(!failed);
        assert!(text.contains("\"ran\": \"status\""), "{text}");
        let r = ask(r#"{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"nope"}}"#).unwrap();
        assert_eq!(r["error"]["code"], -32602);
        let r = ask(r#"{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"status","arguments":[1]}}"#).unwrap();
        assert_eq!(r["error"]["code"], -32602);
    }

    #[test]
    fn odd_messages() {
        assert_eq!(ask("{").unwrap()["error"]["code"], -32700);
        assert_eq!(ask("[]").unwrap()["error"]["code"], -32600);
        assert_eq!(ask(r#"{"jsonrpc":"2.0","id":7,"method":"resources/list"}"#).unwrap()["error"]["code"], -32601);
        // Answers to the server, which never asks, are dropped.
        assert_eq!(ask(r#"{"jsonrpc":"2.0","id":8,"result":{}}"#), None);
        let r = ask(r#"[{"jsonrpc":"2.0","id":9,"method":"ping"},{"jsonrpc":"2.0","method":"notifications/x"}]"#).unwrap();
        assert_eq!(r.as_array().unwrap().len(), 1);
    }
}
