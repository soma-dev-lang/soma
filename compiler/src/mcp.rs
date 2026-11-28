//! `soma mcp` (RFC 0009): the MCP server, in the binary. Its tools are the
//! commands of the agent, from the same table as the command line
//! (`front::AGENT`): a command added there appears here. Started in a role
//! it exposes the tools of that role and no other.
//!
//! JSON-RPC 2.0 over stdin/stdout, one message a line. A tool takes what
//! follows `soma <command>` on the command line and answers its `--json`.

use std::io::{BufRead, Write};
use serde_json::{json, Value};

use crate::front::{self, Ctx};

fn tools(ctx: &Ctx) -> Vec<(&'static str, &'static str)> {
    match &ctx.role {
        Some(r) => { let mine = front::role_card(r).2; front::AGENT.iter().filter(|(c, _)| mine.contains(c)).cloned().collect() }
        None => front::AGENT.to_vec(),
    }
}

fn call(ctx: &Ctx, name: &str, arguments: &Value) -> Value {
    let cmd = name.strip_prefix("soma_").unwrap_or(name);
    if !tools(ctx).iter().any(|(c, _)| *c == cmd) {
        return json!({"isError": true, "content": [{"type": "text", "text": format!("no tool `{}` here — the tools are {}", name, tools(ctx).iter().map(|(c, _)| format!("soma_{}", c)).collect::<Vec<_>>().join(", "))}]});
    }
    let mut args: Vec<String> = Vec::new();
    if let Some(r) = &ctx.role { args.push("--role".to_string()); args.push(r.clone()); }
    args.push(cmd.to_string());
    args.extend(arguments["args"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(|s| s.to_string())));
    if !args.iter().any(|a| a == "--json") && cmd != "fill" { args.push("--json".to_string()); }
    let Ok(me) = std::env::current_exe() else { return json!({"isError": true, "content": [{"type": "text", "text": "cannot locate the soma binary"}]}) };
    let mut child = std::process::Command::new(me);
    child.args(&args).env_remove("SOMA_ROLE").stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let Ok(mut running) = child.spawn() else { return json!({"isError": true, "content": [{"type": "text", "text": "cannot run soma"}]}) };
    if let Some(mut stdin) = running.stdin.take() { if let Some(text) = arguments["stdin"].as_str() { let _ = stdin.write_all(text.as_bytes()); } }
    let Ok(out) = running.wait_with_output() else { return json!({"isError": true, "content": [{"type": "text", "text": "soma did not finish"}]}) };
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let text = if stdout.trim().is_empty() { String::from_utf8_lossy(&out.stderr).to_string() } else { stdout };
    json!({"isError": out.status.code() == Some(2), "content": [{"type": "text", "text": text}]})
}

pub fn serve(ctx: &Ctx) -> ! {
    let stdin = std::io::stdin();
    let mut stdout = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() { continue; }
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            let _ = writeln!(stdout, "{}", json!({"jsonrpc": "2.0", "id": Value::Null, "error": {"code": -32700, "message": "parse error"}}));
            let _ = stdout.flush();
            continue;
        };
        let id = msg["id"].clone();
        // a notification has no id and gets no answer
        if id.is_null() { continue; }
        let result: Result<Value, (i64, String)> = match msg["method"].as_str().unwrap_or("") {
            "initialize" => Ok(json!({ "protocolVersion": msg["params"]["protocolVersion"].as_str().unwrap_or("2024-11-05"), "capabilities": {"tools": {}},
                "serverInfo": {"name": "soma", "version": env!("CARGO_PKG_VERSION")},
                "instructions": match &ctx.role { Some(r) => format!("Role \"{}\". Start with soma_next: it says the one thing to do, or that you stop. soma_docs with no argument is the page of your role.", r), None => "No role: every agent command. Start with soma_next.".to_string() } })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tools(ctx).iter().map(|(c, q)| json!({ "name": format!("soma_{}", c), "description": format!("{} (`soma {}` — its answer is the command's `--json`: verdict first, `next` last)", q, c),
                "inputSchema": { "type": "object", "properties": {
                    "args": {"type": "array", "items": {"type": "string"}, "description": format!("what follows `soma {}` on the command line: a target (`Cell.signal`, a rule's \"ID\", the name of a law) and options; the program is found from soma.toml", c)},
                    "stdin": {"type": "string", "description": "what the command reads on its standard input (the body, for soma_fill)"} } } })).collect::<Vec<_>>() })),
            "tools/call" => Ok(call(ctx, msg["params"]["name"].as_str().unwrap_or(""), &msg["params"]["arguments"])),
            other => Err((-32601, format!("no method `{}`", other))),
        };
        let answer = match result { Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}), Err((code, message)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}) };
        let _ = writeln!(stdout, "{}", answer);
        let _ = stdout.flush();
    }
    std::process::exit(0)
}
