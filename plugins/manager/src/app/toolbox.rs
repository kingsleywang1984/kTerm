use super::acp::McpServer;
use super::tasks::Tasks;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

pub const CALL_TIMEOUT: Duration = Duration::from_secs(300);
pub const ACTION_TIMEOUT: Duration = Duration::from_secs(600);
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
        { "name": "send_to_worker", "description": "Type text into a terminal and submit it. The text must not contain control characters; newlines or tabs need a terminal with bracketed paste. May ask the user to confirm first. If it needs the user's confirmation, the reply says it is waiting (request N) and the outcome comes in a later message.", "inputSchema": { "type": "object", "properties": { "terminal": terminal, "text": { "type": "string" } }, "required": ["terminal", "text"] } },
        { "name": "interrupt", "description": "Send Ctrl-C to a terminal. May ask the user to confirm first. If it needs the user's confirmation, the reply says it is waiting (request N) and the outcome comes in a later message.", "inputSchema": { "type": "object", "properties": { "terminal": terminal }, "required": ["terminal"] } },
        { "name": "run", "description": "Open a new terminal tab and run command, which is one shell line without control characters, at cwd when it is an absolute path, in a workspace or a new one. Returns the new terminal's id and key. The user confirms first. If it needs the user's confirmation, the reply says it is waiting (request N) and the outcome comes in a later message.", "inputSchema": { "type": "object", "properties": { "command": { "type": "string" }, "cwd": { "type": "string" }, "workspace": { "type": "integer", "description": "Workspace id from list_terminals" } }, "required": ["command"] } },
        { "name": "close", "description": "Close a terminal tab. The user confirms first. If it needs the user's confirmation, the reply says it is waiting (request N) and the outcome comes in a later message.", "inputSchema": { "type": "object", "properties": { "terminal": terminal }, "required": ["terminal"] } },
        { "name": "show_card", "description": "Show the user a card: a one-line title saying which terminal needs them and why, and an optional detail. With a terminal, the card offers Go to terminal. Returns the card id.", "inputSchema": { "type": "object", "properties": { "terminal": terminal, "title": { "type": "string" }, "detail": { "type": "string" }, "kind": { "type": "string", "enum": ["waiting", "done", "info"] } }, "required": ["title"] } },
        { "name": "close_card", "description": "Close a card shown earlier.", "inputSchema": { "type": "object", "properties": { "id": { "type": "string" } }, "required": ["id"] } },
        { "name": "list_tasks", "description": "List the tasks the user gave workers through you, with their terminal, instruction, status, and result.", "inputSchema": { "type": "object", "properties": {} } },
        { "name": "finish_task", "description": "Mark an open task done with a one-line result.", "inputSchema": { "type": "object", "properties": { "id": { "type": "integer" }, "result": { "type": "string" } }, "required": ["id", "result"] } }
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
    fn reply(self, result: Result<Value, String>) {
        match result {
            Ok(value) => self.send(&value.to_string(), false),
            Err(message) => self.send(&message, true),
        }
    }

    fn send(mut self, text: &str, error: bool) {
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
    turns: VecDeque<(u64, bool)>,
    pending: HashMap<u64, (Call, Instant, bool)>,
    confirming: HashMap<u64, (String, Value, bool)>,
}

impl Calls {
    pub fn call(&mut self, action: &str, args: Value) -> (u64, Value) {
        self.message(action, args, self.direct())
    }

    fn message(&mut self, action: &str, args: Value, direct: bool) -> (u64, Value) {
        self.next += 1;
        let mut message = json!({ "type": "call", "id": self.next, "action": action, "args": args });
        if direct {
            message["direct"] = json!(true);
        }
        (self.next, message)
    }

    pub fn queued(&mut self, turn: u64, user: bool) {
        self.turns.push_back((turn, user));
    }

    pub fn ended(&mut self, turn: u64) {
        self.turns.retain(|(t, _)| *t != turn);
    }

    fn direct(&self) -> bool {
        self.turns.front().is_some_and(|(_, user)| *user)
    }

    pub fn handle(&mut self, call: Call, now: Instant, tasks: &mut Tasks) -> Option<Value> {
        let a = &call.arguments;
        let (action, args) = match call.name.as_str() {
            "list_terminals" => ("terminals.list", json!({})),
            "read_output" => ("terminals.output", pick(a, &["terminal", "lines"])),
            "focus" => ("terminals.focus", pick(a, &["terminal"])),
            "open" => ("terminals.open", pick(a, &["cwd", "workspace"])),
            "send_to_worker" => ("terminals.send", pick(a, &["terminal", "text"])),
            "interrupt" => ("terminals.interrupt", pick(a, &["terminal"])),
            "run" => ("terminals.run", pick(a, &["command", "cwd", "workspace"])),
            "close" => ("terminals.close", pick(a, &["terminal"])),
            "show_card" => return self.show_card(call),
            "close_card" => {
                let Some(id) = a["id"].as_str().map(String::from) else {
                    call.reply(Err("id is required".into()));
                    return None;
                };
                call.reply(Ok(json!({ "closed": id })));
                return Some(json!({ "type": "card", "id": id, "close": true }));
            }
            "list_tasks" => {
                call.reply(Ok(json!(tasks.list())));
                return None;
            }
            "finish_task" => {
                let id = a["id"].as_u64().unwrap_or_default();
                let done = tasks.finish(id, a["result"].as_str().unwrap_or_default(), super::unix_now());
                call.reply(if done { Ok(json!({ "finished": id })) } else { Err(format!("no open task {id}")) });
                return None;
            }
            name => {
                let name = name.to_string();
                call.reply(Err(format!("unknown tool {name}")));
                return None;
            }
        };
        let deadline = now + if matches!(action, "terminals.send" | "terminals.interrupt" | "terminals.run" | "terminals.close") { ACTION_TIMEOUT } else { CALL_TIMEOUT };
        let direct = self.direct();
        let (id, message) = self.message(action, args, direct);
        self.pending.insert(id, (call, deadline, direct));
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

    pub fn pending(&mut self, id: u64) {
        let Some((call, _, direct)) = self.pending.remove(&id) else { return };
        self.confirming.insert(id, (call.name.clone(), call.arguments.clone(), direct));
        call.send(&format!("Waiting for the user's confirmation (request {id}). Do not retry; you will be told the outcome."), false);
    }

    pub fn result(&mut self, message: &Value, tasks: &mut Tasks) -> Option<String> {
        let id = message["id"].as_u64()?;
        if let Some((call, _, direct)) = self.pending.remove(&id) {
            let result = settle(&call.name, &call.arguments, direct, message, tasks);
            call.reply(result);
            return None;
        }
        let (name, arguments, direct) = self.confirming.remove(&id)?;
        let outcome = match settle(&name, &arguments, direct, message, tasks) {
            Ok(value) => format!("The user confirmed it. Result: {value}"),
            Err(_) if message["outcome"] == "cancelled" => "The user cancelled it.".to_string(),
            Err(error) => format!("It failed: {error}"),
        };
        Some(format!("Request {id}: {name} {arguments}\n{outcome}\nTell the user the outcome in one or two sentences in the conversation; do not retry a cancelled request."))
    }

    pub fn clear(&mut self) {
        for (_, (call, _, _)) in self.pending.drain() {
            call.reply(Err("agent exited".into()));
        }
    }

    pub fn expire(&mut self, now: Instant) {
        let expired: Vec<u64> = self.pending.iter().filter(|(_, (_, deadline, _))| now >= *deadline).map(|(id, _)| *id).collect();
        for id in expired {
            if let Some((call, _, _)) = self.pending.remove(&id) {
                call.reply(Err("timed out".into()));
            }
        }
    }
}

fn settle(name: &str, arguments: &Value, direct: bool, message: &Value, tasks: &mut Tasks) -> Result<Value, String> {
    if message["ok"] != true {
        return Err(message["error"].as_str().unwrap_or("failed").to_string());
    }
    let value = &message["value"];
    let instruction = match name {
        "list_terminals" => {
            tasks.remap(value, super::unix_now());
            None
        }
        "send_to_worker" if direct => arguments["text"].as_str(),
        "run" if direct => arguments["command"].as_str(),
        _ => None,
    };
    if let (Some(instruction), Some(key), Some(terminal)) = (instruction, value["key"].as_str(), super::terminal_id(&value["terminal"])) {
        tasks.open(key, terminal, instruction, super::unix_now());
    }
    Ok(message.get("value").cloned().unwrap_or_default())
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
    use super::super::tasks::Tasks;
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
        let mut tasks = Tasks::default();
        let now = Instant::now();
        let next = |calls: &mut Calls, tasks: &mut Tasks| calls.handle(rx.recv_timeout(Duration::from_secs(5)).unwrap(), now, tasks);

        mcp.call(7, "read_output", json!({ "terminal": 3, "lines": 5, "extra": 1 }));
        assert_eq!(next(&mut calls, &mut tasks), Some(json!({ "type": "call", "id": 1, "action": "terminals.output", "args": { "terminal": 3, "lines": 5 } })));
        calls.result(&json!({ "type": "result", "id": 99, "ok": true, "value": [] }), &mut tasks);
        calls.result(&json!({ "type": "result", "id": 1, "ok": true, "value": "a\nb", "outcome": "allowed" }), &mut tasks);
        assert_eq!(mcp.recv(), text(7, "\"a\\nb\"", false));

        mcp.call(8, "focus", json!({ "terminal": 9 }));
        assert_eq!(next(&mut calls, &mut tasks), Some(json!({ "type": "call", "id": 2, "action": "terminals.focus", "args": { "terminal": 9 } })));
        calls.result(&json!({ "type": "result", "id": 2, "ok": false, "error": "denied by config", "outcome": "denied" }), &mut tasks);
        assert_eq!(mcp.recv(), text(8, "denied by config", true));

        mcp.call(20, "send_to_worker", json!({ "terminal": 3, "text": "go", "extra": 1 }));
        assert_eq!(next(&mut calls, &mut tasks), Some(json!({ "type": "call", "id": 3, "action": "terminals.send", "args": { "terminal": 3, "text": "go" } })));
        mcp.call(21, "run", json!({ "command": "claude", "cwd": "/tmp", "extra": 1 }));
        assert_eq!(next(&mut calls, &mut tasks), Some(json!({ "type": "call", "id": 4, "action": "terminals.run", "args": { "command": "claude", "cwd": "/tmp" } })));
        mcp.call(22, "interrupt", json!({ "terminal": 3 }));
        assert_eq!(next(&mut calls, &mut tasks), Some(json!({ "type": "call", "id": 5, "action": "terminals.interrupt", "args": { "terminal": 3 } })));
        mcp.call(23, "close", json!({ "terminal": 3 }));
        assert_eq!(next(&mut calls, &mut tasks), Some(json!({ "type": "call", "id": 6, "action": "terminals.close", "args": { "terminal": 3 } })));

        let target = |terminal: u32| json!({ "terminal": terminal, "key": format!("k{terminal}") });
        for (id, call) in [(3, 20), (4, 21), (5, 22), (6, 23)] {
            calls.result(&json!({ "type": "result", "id": id, "ok": true, "value": target(3) }), &mut tasks);
            assert_eq!(mcp.recv(), text(call, &target(3).to_string(), false));
        }
        assert!(tasks.list().is_empty());

        mcp.call(9, "show_card", json!({ "terminal": 3, "title": "api/tab2: Claude wants to run rm -rf build" }));
        let card = json!({ "type": "card", "id": "c1", "terminal": 3, "title": "api/tab2: Claude wants to run rm -rf build", "actions": [{ "id": "focus" }] });
        assert_eq!(next(&mut calls, &mut tasks), Some(card));
        assert_eq!(mcp.recv(), text(9, r#"{"id":"c1"}"#, false));

        mcp.call(10, "show_card", json!({ "title": "done", "detail": "all green", "kind": "done" }));
        let card = json!({ "type": "card", "id": "c2", "title": "done", "detail": "all green", "kind": "done", "actions": [] });
        assert_eq!(next(&mut calls, &mut tasks), Some(card));
        assert_eq!(mcp.recv(), text(10, r#"{"id":"c2"}"#, false));

        mcp.call(11, "close_card", json!({ "id": "c1" }));
        assert_eq!(next(&mut calls, &mut tasks), Some(json!({ "type": "card", "id": "c1", "close": true })));
        assert_eq!(mcp.recv(), text(11, r#"{"closed":"c1"}"#, false));

        mcp.call(12, "list_terminals", json!({}));
        assert_eq!(next(&mut calls, &mut tasks), Some(json!({ "type": "call", "id": 7, "action": "terminals.list", "args": {} })));
        mcp.call(13, "send_to_worker", json!({ "terminal": 3, "text": "go" }));
        assert_eq!(next(&mut calls, &mut tasks), Some(json!({ "type": "call", "id": 8, "action": "terminals.send", "args": { "terminal": 3, "text": "go" } })));
        calls.expire(now + CALL_TIMEOUT - Duration::from_secs(1));
        calls.expire(now + CALL_TIMEOUT);
        assert_eq!(mcp.recv(), text(12, "timed out", true));
        calls.result(&json!({ "type": "result", "id": 7, "ok": true, "value": [] }), &mut tasks);
        calls.result(&json!({ "type": "result", "id": 8, "ok": true, "value": true }), &mut tasks);
        assert_eq!(mcp.recv(), text(13, "true", false));

        calls.queued(4, false);
        calls.queued(5, true);
        mcp.call(29, "send_to_worker", json!({ "terminal": 3, "text": "wake" }));
        assert_eq!(next(&mut calls, &mut tasks), Some(json!({ "type": "call", "id": 9, "action": "terminals.send", "args": { "terminal": 3, "text": "wake" } })));
        calls.ended(4);
        mcp.call(30, "send_to_worker", json!({ "terminal": 3, "text": "go" }));
        assert_eq!(next(&mut calls, &mut tasks), Some(json!({ "type": "call", "id": 10, "action": "terminals.send", "args": { "terminal": 3, "text": "go" }, "direct": true })));
        mcp.call(31, "run", json!({ "command": "claude" }));
        assert_eq!(next(&mut calls, &mut tasks), Some(json!({ "type": "call", "id": 11, "action": "terminals.run", "args": { "command": "claude" }, "direct": true })));
        calls.ended(5);
        calls.result(&json!({ "type": "result", "id": 9, "ok": true, "value": target(3) }), &mut tasks);
        assert_eq!(mcp.recv(), text(29, &target(3).to_string(), false));
        assert!(tasks.list().is_empty());
        calls.result(&json!({ "type": "result", "id": 10, "ok": true, "value": target(3) }), &mut tasks);
        assert_eq!(mcp.recv(), text(30, &target(3).to_string(), false));
        assert_eq!(tasks.for_terminal(3).unwrap().instruction, "go");
        calls.result(&json!({ "type": "result", "id": 11, "ok": true, "value": target(12) }), &mut tasks);
        assert_eq!(mcp.recv(), text(31, &target(12).to_string(), false));
        let task = tasks.for_terminal(12).unwrap();
        assert_eq!((task.key.as_str(), task.instruction.as_str()), ("k12", "claude"));

        let task = task.id;
        mcp.call(32, "finish_task", json!({ "id": task, "result": "started" }));
        assert_eq!(next(&mut calls, &mut tasks), None);
        assert_eq!(mcp.recv(), text(32, &json!({ "finished": task }).to_string(), false));
        assert!(tasks.for_terminal(12).is_none());

        mcp.call(33, "list_terminals", json!({}));
        assert_eq!(next(&mut calls, &mut tasks), Some(json!({ "type": "call", "id": 12, "action": "terminals.list", "args": {} })));
        calls.result(&json!({ "type": "result", "id": 12, "ok": true, "value": [target(5)] }), &mut tasks);
        assert_eq!(mcp.recv(), text(33, &json!([target(5)]).to_string(), false));
        assert!(tasks.for_terminal(3).is_none());

        mcp.call(34, "send_to_worker", json!({ "terminal": 3, "text": "go" }));
        assert!(next(&mut calls, &mut tasks).is_some());
        mcp.call(35, "read_output", json!({ "terminal": 3 }));
        assert!(next(&mut calls, &mut tasks).is_some());
        calls.expire(now + ACTION_TIMEOUT - Duration::from_secs(1));
        assert_eq!(mcp.recv(), text(35, "timed out", true));
        calls.expire(now + ACTION_TIMEOUT);
        assert_eq!(mcp.recv(), text(34, "timed out", true));
        mcp.call(36, "focus", json!({ "terminal": 3 }));
        assert!(next(&mut calls, &mut tasks).is_some());
        calls.clear();
        assert_eq!(mcp.recv(), text(36, "agent exited", true));
        assert!(calls.idle());

        calls.queued(6, true);
        mcp.call(37, "send_to_worker", json!({ "terminal": 4, "text": "fix" }));
        assert_eq!(next(&mut calls, &mut tasks), Some(json!({ "type": "call", "id": 16, "action": "terminals.send", "args": { "terminal": 4, "text": "fix" }, "direct": true })));
        calls.ended(6);
        mcp.call(38, "close", json!({ "terminal": 4 }));
        assert!(next(&mut calls, &mut tasks).is_some());
        let waiting = |n: u64| format!("Waiting for the user's confirmation (request {n}). Do not retry; you will be told the outcome.");
        calls.pending(99);
        calls.pending(16);
        assert_eq!(mcp.recv(), text(37, &waiting(16), false));
        calls.pending(17);
        assert_eq!(mcp.recv(), text(38, &waiting(17), false));
        calls.expire(now + ACTION_TIMEOUT * 10);
        calls.clear();
        assert!(calls.idle());
        let tell = "Tell the user the outcome in one or two sentences in the conversation; do not retry a cancelled request.";
        let confirmed = calls.result(&json!({ "type": "result", "id": 16, "ok": true, "value": target(4), "outcome": "confirmed" }), &mut tasks);
        assert_eq!(confirmed, Some(format!("Request 16: send_to_worker {{\"terminal\":4,\"text\":\"fix\"}}\nThe user confirmed it. Result: {}\n{tell}", target(4))));
        assert_eq!(tasks.for_terminal(4).unwrap().instruction, "fix");
        let cancelled = calls.result(&json!({ "type": "result", "id": 17, "ok": false, "error": "cancelled by user", "outcome": "cancelled" }), &mut tasks);
        assert_eq!(cancelled, Some(format!("Request 17: close {{\"terminal\":4}}\nThe user cancelled it.\n{tell}")));
        assert_eq!(calls.result(&json!({ "type": "result", "id": 17, "ok": true }), &mut tasks), None);
        mcp.call(39, "interrupt", json!({ "terminal": 4 }));
        assert!(next(&mut calls, &mut tasks).is_some());
        calls.pending(18);
        assert_eq!(mcp.recv(), text(39, &waiting(18), false));
        let failed = calls.result(&json!({ "type": "result", "id": 18, "ok": false, "error": "no such terminal", "outcome": "error" }), &mut tasks);
        assert_eq!(failed, Some(format!("Request 18: interrupt {{\"terminal\":4}}\nIt failed: no such terminal\n{tell}")));

        drop(mcp.lines);
        drop(mcp.stream);
        assert!(mcp.done.recv_timeout(Duration::from_secs(5)).is_ok());
    }
}
