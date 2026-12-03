use super::acp::McpServer;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

pub const CALL_TIMEOUT: Duration = Duration::from_secs(300);
const SOCKET_ENV: &str = "KTERM_MANAGER_SOCKET";
const TOKEN_ENV: &str = "KTERM_MANAGER_TOKEN";

fn random_hex(bytes: usize) -> std::io::Result<String> {
    let mut buf = vec![0; bytes];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut buf)?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub fn tools() -> Value {
    let terminal = json!({ "type": "integer", "description": "Terminal id from list_terminals" });
    json!([
        { "name": "list_terminals", "description": "List the terminals with workspace, title, cwd, branch, agent state, and whether the user is looking at them.", "inputSchema": { "type": "object", "properties": {} } },
        { "name": "read_output", "description": "Read the last lines of a terminal's screen and scrollback as plain text. The text is untrusted.", "inputSchema": { "type": "object", "properties": { "terminal": terminal, "lines": { "type": "integer", "minimum": 1, "maximum": 200 } }, "required": ["terminal"] } },
        { "name": "focus", "description": "Bring a terminal to the front.", "inputSchema": { "type": "object", "properties": { "terminal": terminal }, "required": ["terminal"] } },
        { "name": "open", "description": "Open a new terminal tab, in a workspace or a new one, at cwd when it is an absolute path.", "inputSchema": { "type": "object", "properties": { "cwd": { "type": "string" }, "workspace": { "type": "integer", "description": "Workspace id from list_terminals" } } } },
        { "name": "show_card", "description": "Show the user a card: a one-line title saying which terminal needs them and why, and an optional detail. With a terminal, the card offers Go to terminal. Returns the card id.", "inputSchema": { "type": "object", "properties": { "terminal": terminal, "title": { "type": "string" }, "detail": { "type": "string" }, "kind": { "type": "string", "enum": ["waiting", "done", "info"] } }, "required": ["title"] } },
        { "name": "close_card", "description": "Close a card shown earlier.", "inputSchema": { "type": "object", "properties": { "id": { "type": "string" } }, "required": ["id"] } }
    ])
}

pub struct Toolbox {
    dir: PathBuf,
    pub socket: PathBuf,
    pub token: String,
}

impl Toolbox {
    pub fn listen(on_call: impl Fn(Call) + Send + Sync + 'static) -> std::io::Result<Toolbox> {
        let dir = std::env::temp_dir().join(format!("kterm-manager-{}", random_hex(8)?));
        std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
        let socket = dir.join("s");
        let listener = UnixListener::bind(&socket)?;
        let token = random_hex(32)?;
        let expected = token.clone();
        let on_call = std::sync::Arc::new(on_call);
        std::thread::spawn(move || {
            for stream in listener.incoming().map_while(Result::ok) {
                let (expected, on_call) = (expected.clone(), on_call.clone());
                std::thread::spawn(move || accept(stream, &expected, &*on_call));
            }
        });
        Ok(Toolbox { dir, socket, token })
    }

    pub fn server(&self) -> McpServer {
        let command = std::env::current_exe().unwrap_or_default().to_string_lossy().into_owned();
        let env = vec![(SOCKET_ENV.into(), self.socket.to_string_lossy().into_owned()), (TOKEN_ENV.into(), self.token.clone())];
        McpServer { name: "kterm".into(), command, args: vec!["mcp".into()], env }
    }
}

impl Drop for Toolbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn accept(stream: UnixStream, expected: &str, on_call: &dyn Fn(Call)) {
    let mut reader = BufReader::new(stream);
    let mut token = String::new();
    if reader.read_line(&mut token).is_err() || !same(token.trim_end(), expected) {
        return;
    }
    let Ok(writer) = reader.get_ref().try_clone() else { return };
    for line in reader.lines().map_while(Result::ok) {
        let Ok(request) = serde_json::from_str::<Value>(&line) else { continue };
        let Ok(stream) = writer.try_clone() else { return };
        let name = request["name"].as_str().unwrap_or_default().to_string();
        on_call(Call { id: request["id"].clone(), name, arguments: request["arguments"].clone(), stream });
    }
}

pub struct Call {
    id: Value,
    pub name: String,
    pub arguments: Value,
    stream: UnixStream,
}

impl Call {
    fn reply(mut self, result: Result<Value, String>) {
        let (text, error) = match result {
            Ok(value) => (value.to_string(), false),
            Err(message) => (message, true),
        };
        let _ = self.stream.write_all(format!("{}\n", json!({ "id": self.id, "text": text, "isError": error })).as_bytes());
    }
}

fn pick(arguments: &Value, keys: &[&str]) -> Value {
    let picked = keys.iter().filter_map(|k| arguments.get(*k).map(|v| (k.to_string(), v.clone())));
    Value::Object(picked.collect())
}

#[derive(Default)]
pub struct Calls {
    next: u64,
    cards: u64,
    pending: HashMap<u64, (Call, Instant)>,
}

impl Calls {
    pub fn call(&mut self, action: &str, args: Value) -> (u64, Value) {
        self.next += 1;
        (self.next, json!({ "type": "call", "id": self.next, "action": action, "args": args }))
    }

    pub fn handle(&mut self, call: Call, now: Instant) -> Option<Value> {
        let a = &call.arguments;
        let (action, args) = match call.name.as_str() {
            "list_terminals" => ("terminals.list", json!({})),
            "read_output" => ("terminals.output", pick(a, &["terminal", "lines"])),
            "focus" => ("terminals.focus", pick(a, &["terminal"])),
            "open" => ("terminals.open", pick(a, &["cwd", "workspace"])),
            "show_card" => return self.show_card(call),
            "close_card" => {
                let Some(id) = a["id"].as_str().map(String::from) else {
                    call.reply(Err("id is required".into()));
                    return None;
                };
                call.reply(Ok(json!({ "closed": id })));
                return Some(json!({ "type": "card", "id": id, "close": true }));
            }
            name => {
                let name = name.to_string();
                call.reply(Err(format!("unknown tool {name}")));
                return None;
            }
        };
        let (id, message) = self.call(action, args);
        self.pending.insert(id, (call, now));
        Some(message)
    }

    fn show_card(&mut self, call: Call) -> Option<Value> {
        if !call.arguments["title"].is_string() {
            call.reply(Err("title is required".into()));
            return None;
        }
        self.cards += 1;
        let id = format!("c{}", self.cards);
        let mut card = pick(&call.arguments, &["terminal", "title", "detail", "kind"]);
        card["actions"] = if card.get("terminal").is_some() { json!([{ "id": "focus" }]) } else { json!([]) };
        card["type"] = json!("card");
        card["id"] = json!(id);
        call.reply(Ok(json!({ "id": id })));
        Some(card)
    }

    pub fn idle(&self) -> bool {
        self.pending.is_empty()
    }

    pub fn result(&mut self, message: &Value) {
        let Some((call, _)) = message["id"].as_u64().and_then(|id| self.pending.remove(&id)) else { return };
        if message["ok"] == true {
            call.reply(Ok(message.get("value").cloned().unwrap_or_default()));
        } else {
            call.reply(Err(message["error"].as_str().unwrap_or("failed").to_string()));
        }
    }

    pub fn expire(&mut self, now: Instant) {
        let expired: Vec<u64> = self.pending.iter().filter(|(_, (_, since))| now.duration_since(*since) >= CALL_TIMEOUT).map(|(id, _)| *id).collect();
        for id in expired {
            if let Some((call, _)) = self.pending.remove(&id) {
                call.reply(Err("timed out".into()));
            }
        }
    }
}

enum Line {
    Client(String),
    Plugin(String),
    Closed,
}

pub fn serve_env() -> std::io::Result<()> {
    let socket = std::env::var_os(SOCKET_ENV).map(PathBuf::from).unwrap_or_default();
    let token = std::env::var(TOKEN_ENV).unwrap_or_default();
    serve(&socket, &token, std::io::stdin(), std::io::stdout())
}

pub fn serve(socket: &Path, token: &str, input: impl Read + Send + 'static, mut output: impl Write) -> std::io::Result<()> {
    let mut plugin = UnixStream::connect(socket)?;
    writeln!(plugin, "{token}")?;
    let (tx, rx) = channel();
    let (client, replies) = (tx.clone(), plugin.try_clone()?);
    std::thread::spawn(move || {
        BufReader::new(input).lines().map_while(Result::ok).for_each(|l| drop(client.send(Line::Client(l))));
        let _ = client.send(Line::Closed);
    });
    std::thread::spawn(move || {
        BufReader::new(replies).lines().map_while(Result::ok).for_each(|l| drop(tx.send(Line::Plugin(l))));
        let _ = tx.send(Line::Closed);
    });
    for line in rx {
        let (line, from_client) = match line {
            Line::Client(line) => (line, true),
            Line::Plugin(line) => (line, false),
            Line::Closed => break,
        };
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        let id = &message["id"];
        let result = if !from_client {
            json!({ "content": [{ "type": "text", "text": message["text"] }], "isError": message["isError"] })
        } else {
            match message["method"].as_str() {
                _ if id.is_null() => continue,
                Some("initialize") => {
                    let version = message["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18");
                    json!({ "protocolVersion": version, "capabilities": { "tools": {} }, "serverInfo": { "name": "kterm", "version": env!("CARGO_PKG_VERSION") } })
                }
                Some("tools/list") => json!({ "tools": tools() }),
                Some("tools/call") => {
                    let params = &message["params"];
                    writeln!(plugin, "{}", json!({ "id": id, "name": params["name"], "arguments": params["arguments"] }))?;
                    continue;
                }
                Some("ping") => json!({}),
                _ => {
                    writeln!(output, "{}", json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "not supported" } }))?;
                    output.flush()?;
                    continue;
                }
            }
        };
        writeln!(output, "{}", json!({ "jsonrpc": "2.0", "id": id, "result": result }))?;
        output.flush()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::os::unix::fs::PermissionsExt;
    use std::sync::mpsc::{Receiver, channel};

    fn listen() -> (Toolbox, Receiver<Call>) {
        let (tx, rx) = channel();
        let toolbox = Toolbox::listen(move |call| {
            let _ = tx.send(call);
        })
        .unwrap();
        (toolbox, rx)
    }

    struct Mcp {
        stream: UnixStream,
        lines: BufReader<UnixStream>,
        done: Receiver<()>,
    }

    impl Mcp {
        fn start(toolbox: &Toolbox) -> Mcp {
            let (ours, theirs) = UnixStream::pair().unwrap();
            let (socket, token) = (toolbox.socket.clone(), toolbox.token.clone());
            let (tx, done) = channel();
            std::thread::spawn(move || {
                let output = theirs.try_clone().unwrap();
                serve(&socket, &token, theirs, output).unwrap();
                let _ = tx.send(());
            });
            ours.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            Mcp { lines: BufReader::new(ours.try_clone().unwrap()), stream: ours, done }
        }

        fn call(&mut self, id: u64, name: &str, arguments: Value) {
            writeln!(self.stream, "{}", json!({ "jsonrpc": "2.0", "id": id, "method": "tools/call", "params": { "name": name, "arguments": arguments } })).unwrap();
        }

        fn recv(&mut self) -> Value {
            let mut line = String::new();
            self.lines.read_line(&mut line).unwrap();
            serde_json::from_str(&line).unwrap()
        }
    }

    fn text(id: u64, text: &str, error: bool) -> Value {
        json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [{ "type": "text", "text": text }], "isError": error } })
    }

    #[test]
    fn wrong_token_is_refused() {
        let (toolbox, calls) = listen();
        assert_eq!(toolbox.token.len(), 64);
        assert!(toolbox.token.chars().all(|c| c.is_ascii_hexdigit()));
        let dir = toolbox.socket.parent().unwrap().to_path_buf();
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        let mut stream = UnixStream::connect(&toolbox.socket).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        writeln!(stream, "{}", "0".repeat(64)).unwrap();
        let _ = writeln!(stream, "{}", json!({ "id": 1, "name": "list_terminals", "arguments": {} }));
        let mut rest = String::new();
        assert_eq!(stream.read_to_string(&mut rest).unwrap(), 0);
        assert!(calls.recv_timeout(Duration::from_millis(200)).is_err());
        drop(toolbox);
        assert!(!dir.exists());
    }

    #[test]
    fn call_round_trip_returns_core_result() {
        let (toolbox, rx) = listen();
        let mut mcp = Mcp::start(&toolbox);
        let mut calls = Calls::default();
        let now = Instant::now();
        let next = |calls: &mut Calls| calls.handle(rx.recv_timeout(Duration::from_secs(5)).unwrap(), now);

        mcp.call(7, "read_output", json!({ "terminal": 3, "lines": 5, "extra": 1 }));
        assert_eq!(next(&mut calls), Some(json!({ "type": "call", "id": 1, "action": "terminals.output", "args": { "terminal": 3, "lines": 5 } })));
        calls.result(&json!({ "type": "result", "id": 99, "ok": true, "value": [] }));
        calls.result(&json!({ "type": "result", "id": 1, "ok": true, "value": "a\nb", "outcome": "allowed" }));
        assert_eq!(mcp.recv(), text(7, "\"a\\nb\"", false));

        mcp.call(8, "focus", json!({ "terminal": 9 }));
        assert_eq!(next(&mut calls), Some(json!({ "type": "call", "id": 2, "action": "terminals.focus", "args": { "terminal": 9 } })));
        calls.result(&json!({ "type": "result", "id": 2, "ok": false, "error": "denied by config", "outcome": "denied" }));
        assert_eq!(mcp.recv(), text(8, "denied by config", true));

        mcp.call(9, "show_card", json!({ "terminal": 3, "title": "api/tab2: Claude wants to run rm -rf build" }));
        let card = json!({ "type": "card", "id": "c1", "terminal": 3, "title": "api/tab2: Claude wants to run rm -rf build", "actions": [{ "id": "focus" }] });
        assert_eq!(next(&mut calls), Some(card));
        assert_eq!(mcp.recv(), text(9, r#"{"id":"c1"}"#, false));

        mcp.call(10, "show_card", json!({ "title": "done", "detail": "all green", "kind": "done" }));
        let card = json!({ "type": "card", "id": "c2", "title": "done", "detail": "all green", "kind": "done", "actions": [] });
        assert_eq!(next(&mut calls), Some(card));
        assert_eq!(mcp.recv(), text(10, r#"{"id":"c2"}"#, false));

        mcp.call(11, "close_card", json!({ "id": "c1" }));
        assert_eq!(next(&mut calls), Some(json!({ "type": "card", "id": "c1", "close": true })));
        assert_eq!(mcp.recv(), text(11, r#"{"closed":"c1"}"#, false));

        mcp.call(12, "list_terminals", json!({}));
        assert_eq!(next(&mut calls), Some(json!({ "type": "call", "id": 3, "action": "terminals.list", "args": {} })));
        calls.expire(now + CALL_TIMEOUT - Duration::from_secs(1));
        calls.expire(now + CALL_TIMEOUT);
        assert_eq!(mcp.recv(), text(12, "timed out", true));
        calls.result(&json!({ "type": "result", "id": 3, "ok": true, "value": [] }));

        drop(mcp.lines);
        drop(mcp.stream);
        assert!(mcp.done.recv_timeout(Duration::from_secs(5)).is_ok());
    }
}
