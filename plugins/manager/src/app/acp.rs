use super::profiles::profile_for;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const TOOLBOX: &str = "kterm";
const RESTART_INTERVAL: Duration = Duration::from_secs(60);
#[cfg(not(test))]
const START_TIMEOUT: Duration = Duration::from_secs(60);
#[cfg(test)]
const START_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Clone)]
pub struct McpServer {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

impl McpServer {
    fn to_json(&self) -> Value {
        let env: Vec<Value> = self.env.iter().map(|(name, value)| json!({ "name": name, "value": value })).collect();
        json!({ "name": self.name, "command": self.command, "args": self.args, "env": env })
    }
}

#[derive(Debug, PartialEq)]
pub enum Event {
    Chunk { turn: u64, text: String },
    Done { turn: u64 },
    Exited,
}

#[derive(Debug, PartialEq)]
pub enum StartError {
    NotFound,
    Unsupported(String),
    NotSignedIn(String),
    Protocol(String),
}

type Reply = Result<Value, Value>;

struct Connection {
    stdin: Mutex<ChildStdin>,
    next_id: AtomicU64,
    pending: Mutex<HashMap<u64, Sender<Reply>>>,
    turns: Mutex<VecDeque<u64>>,
    live: AtomicBool,
}

impl Connection {
    fn send(&self, message: Value) {
        let mut stdin = self.stdin.lock().unwrap();
        let _ = writeln!(stdin, "{message}");
        let _ = stdin.flush();
    }

    fn request(&self, method: &str, params: Value) -> Reply {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = channel();
        self.pending.lock().unwrap().insert(id, tx);
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        rx.recv_timeout(START_TIMEOUT).unwrap_or_else(|e| {
            self.pending.lock().unwrap().remove(&id);
            let message = if e == RecvTimeoutError::Timeout { "timed out" } else { "agent exited" };
            Err(json!({ "message": message }))
        })
    }

    fn respond(&self, id: &Value, result: Reply) {
        let mut message = json!({ "jsonrpc": "2.0", "id": id });
        match result {
            Ok(value) => message["result"] = value,
            Err(error) => message["error"] = error,
        }
        self.send(message);
    }
}

fn is_toolbox(tool_call: &Value) -> bool {
    let tool = tool_call["_meta"]["claudeCode"]["toolName"].as_str();
    tool.is_some_and(|name| name.starts_with(&format!("mcp__{TOOLBOX}__")))
}

fn permission(params: &Value) -> Value {
    let kind = if is_toolbox(&params["toolCall"]) { "allow_once" } else { "reject_once" };
    let options = params["options"].as_array().into_iter().flatten();
    match options.into_iter().find(|option| option["kind"] == kind) {
        Some(option) => json!({ "outcome": { "outcome": "selected", "optionId": option["optionId"] } }),
        None => json!({ "outcome": { "outcome": "cancelled" } }),
    }
}

fn read(connection: Arc<Connection>, stdout: ChildStdout, on_event: impl Fn(Event)) {
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        match (message["method"].as_str(), message.get("id")) {
            (Some("session/update"), None) => {
                let update = &message["params"]["update"];
                let turn = connection.turns.lock().unwrap().front().copied();
                if let (Some("agent_message_chunk"), Some(turn), Some(text)) = (update["sessionUpdate"].as_str(), turn, update["content"]["text"].as_str()) {
                    on_event(Event::Chunk { turn, text: text.into() });
                }
            }
            (Some("session/request_permission"), Some(id)) => connection.respond(id, Ok(permission(&message["params"]))),
            (Some(_), Some(id)) => connection.respond(id, Err(json!({ "code": -32601, "message": "not supported" }))),
            (None, Some(id)) => {
                let Some(id) = id.as_u64() else { continue };
                let mut turns = connection.turns.lock().unwrap();
                if let Some(index) = turns.iter().position(|turn| *turn == id) {
                    turns.remove(index);
                    drop(turns);
                    on_event(Event::Done { turn: id });
                } else if let Some(tx) = connection.pending.lock().unwrap().remove(&id) {
                    let reply = message.get("error").cloned().map_or_else(|| Ok(message["result"].clone()), Err);
                    let _ = tx.send(reply);
                }
            }
            _ => {}
        }
    }
    connection.pending.lock().unwrap().clear();
    if connection.live.load(Ordering::SeqCst) {
        on_event(Event::Exited);
    }
}

fn protocol(error: Value) -> StartError {
    StartError::Protocol(error["message"].as_str().map_or_else(|| error.to_string(), String::from))
}

pub struct Session {
    child: Child,
    connection: Arc<Connection>,
    id: String,
    load: bool,
}

impl Session {
    pub fn start(
        command: &[String],
        cwd: &Path,
        role: &str,
        toolbox: McpServer,
        resume: Option<&str>,
        on_event: impl Fn(Event) + Send + 'static,
    ) -> Result<Session, StartError> {
        let (program, args) = command.split_first().ok_or(StartError::NotFound)?;
        let mut process = Command::new(program);
        process.args(args).current_dir(cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit());
        for (name, _) in std::env::vars_os().filter(|(name, _)| name.to_string_lossy().starts_with("KTERM_")) {
            process.env_remove(name);
        }
        let mut child = process.spawn().map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => StartError::NotFound,
            _ => StartError::Protocol(e.to_string()),
        })?;
        let stdout = child.stdout.take().unwrap();
        let connection = Arc::new(Connection {
            stdin: Mutex::new(child.stdin.take().unwrap()),
            next_id: AtomicU64::new(0),
            pending: Mutex::default(),
            turns: Mutex::default(),
            live: AtomicBool::new(true),
        });
        let reader = connection.clone();
        std::thread::spawn(move || read(reader, stdout, on_event));
        let mut session = Session { child, connection, id: String::new(), load: false };
        let client = json!({ "fs": { "readTextFile": false, "writeTextFile": false }, "terminal": false });
        let init = session.connection.request("initialize", json!({ "protocolVersion": 1, "clientCapabilities": client })).map_err(protocol)?;
        let name = init["agentInfo"]["name"].as_str().unwrap_or_default();
        let profile = profile_for(name).ok_or_else(|| StartError::Unsupported(name.into()))?;
        session.load = init["agentCapabilities"]["loadSession"] == true;
        let mut meta = profile.meta;
        let user = std::fs::read_to_string(cwd.join(profile.instructions)).unwrap_or_default();
        let append = if user.trim().is_empty() { role.to_string() } else { format!("{}\n\n{user}", role.trim_end()) };
        meta["systemPrompt"] = json!({ "append": append });
        let params = json!({ "cwd": cwd, "mcpServers": [toolbox.to_json()], "_meta": meta });
        let loaded = resume.filter(|_| session.load).and_then(|id| {
            let mut load = params.clone();
            load["sessionId"] = json!(id);
            session.connection.request("session/load", load).ok().map(|_| id.to_string())
        });
        let created = match loaded {
            Some(id) => Ok(id),
            None => session.connection.request("session/new", params).map(|r| r["sessionId"].as_str().unwrap_or_default().into()),
        };
        session.id = created.map_err(|e| match e["code"].as_i64() {
            Some(-32000) => StartError::NotSignedIn(profile.agent.into()),
            _ => protocol(e),
        })?;
        session.connection.request("session/set_mode", json!({ "sessionId": session.id, "modeId": profile.mode })).map_err(protocol)?;
        Ok(session)
    }

    pub fn prompt(&self, text: &str) -> u64 {
        let id = self.connection.next_id.fetch_add(1, Ordering::SeqCst);
        self.connection.turns.lock().unwrap().push_back(id);
        let prompt = json!([{ "type": "text", "text": text }]);
        self.connection.send(json!({ "jsonrpc": "2.0", "id": id, "method": "session/prompt", "params": { "sessionId": self.id, "prompt": prompt } }));
        id
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn resume_id(&self) -> Option<String> {
        self.load.then(|| self.id.clone())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.connection.live.store(false, Ordering::SeqCst);
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Default)]
pub struct Restarts {
    last: Option<Instant>,
}

impl Restarts {
    pub fn allow(&mut self, now: Instant, automatic: bool) -> bool {
        if automatic && self.last.is_some_and(|last| now.duration_since(last) < RESTART_INTERVAL) {
            return false;
        }
        self.last = Some(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{Receiver, channel};

    fn fake(mode: &str) -> (Vec<String>, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("kterm-manager-{}-{mode}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("CLAUDE.md"), "role text").unwrap();
        let log = dir.join("sent.jsonl");
        let _ = std::fs::remove_file(&log);
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fake_agent.py");
        let command = ["python3", script, mode, log.to_str().unwrap()].map(String::from).to_vec();
        (command, log)
    }

    fn toolbox() -> McpServer {
        McpServer { name: "kterm".into(), command: "/bin/kterm-manager".into(), args: vec!["mcp".into()], env: vec![("KTERM_MANAGER_TOKEN".into(), "t".into())] }
    }

    fn start(mode: &str) -> (Result<Session, StartError>, Receiver<Event>, std::path::PathBuf) {
        let (command, log) = fake(mode);
        let (tx, rx) = channel();
        let session = Session::start(&command, log.parent().unwrap(), "built-in", toolbox(), None, move |e| {
            let _ = tx.send(e);
        });
        (session, rx, log)
    }

    fn sent(log: &Path, method: &str) -> Value {
        std::fs::read_to_string(log)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str::<Value>(l).unwrap())
            .find(|m| m["method"] == method)
            .unwrap_or_else(|| panic!("{method} not sent"))
    }

    fn recv(rx: &Receiver<Event>) -> Event {
        rx.recv_timeout(Duration::from_secs(10)).unwrap()
    }

    #[test]
    fn unknown_agent_is_refused() {
        let (session, _, log) = start("unknown");
        assert_eq!(session.err(), Some(StartError::Unsupported("@example/other-acp".into())));
        assert!(!std::fs::read_to_string(log).unwrap().contains("session/new"));
    }

    #[test]
    fn session_new_carries_profile_meta_mode_and_toolbox() {
        let (session, rx, log) = start("normal");
        let session = session.unwrap();
        let init = sent(&log, "initialize");
        assert_eq!(init["params"], json!({"protocolVersion":1,"clientCapabilities":{"fs":{"readTextFile":false,"writeTextFile":false},"terminal":false}}));
        let new = sent(&log, "session/new");
        assert_eq!(new["params"]["cwd"], json!(log.parent().unwrap()));
        assert_eq!(new["params"]["mcpServers"], json!([{"name":"kterm","command":"/bin/kterm-manager","args":["mcp"],"env":[{"name":"KTERM_MANAGER_TOKEN","value":"t"}]}]));
        assert_eq!(
            new["params"]["_meta"],
            json!({"claudeCode":{"options":{"settingSources":[],"tools":["Read","Glob","Grep"],"strictMcpConfig":true}},"systemPrompt":{"append":"built-in\n\nrole text"}})
        );
        assert_eq!(sent(&log, "session/set_mode")["params"], json!({"sessionId":"s1","modeId":"default"}));
        let turn = session.prompt("hi");
        assert_eq!(recv(&rx), Event::Chunk { turn, text: "hello".into() });
        assert_eq!(recv(&rx), Event::Done { turn });
        assert_eq!(sent(&log, "session/prompt")["params"], json!({"sessionId":"s1","prompt":[{"type":"text","text":"hi"}]}));
    }

    #[test]
    fn built_in_role_alone_when_user_file_is_blank() {
        let (command, log) = fake("blank");
        std::fs::write(log.parent().unwrap().join("CLAUDE.md"), " \n").unwrap();
        Session::start(&command, log.parent().unwrap(), "built-in", toolbox(), None, |_| {}).unwrap();
        assert_eq!(sent(&log, "session/new")["params"]["_meta"]["systemPrompt"], json!({"append":"built-in"}));
    }

    #[test]
    fn only_toolbox_permissions_are_granted() {
        let (session, rx, _) = start("permissions");
        let session = session.unwrap();
        let turn = session.prompt("go");
        let Event::Chunk { text, .. } = recv(&rx) else { panic!() };
        let mut answers: Vec<&str> = text.split(' ').collect();
        answers.sort();
        assert_eq!(answers, ["no-claude-user-mcp", "no-shell-named-kterm", "yes-claude-toolbox"]);
        assert_eq!(recv(&rx), Event::Done { turn });
    }

    #[test]
    fn missing_command_reports_not_found() {
        let result = Session::start(&["/nonexistent/acp-agent".into()], Path::new("/tmp"), "built-in", toolbox(), None, |_| {});
        assert_eq!(result.err(), Some(StartError::NotFound));
    }

    #[test]
    fn auth_required_reports_sign_in() {
        let (session, _, _) = start("auth");
        assert_eq!(session.err(), Some(StartError::NotSignedIn("Claude".into())));
    }

    #[test]
    fn adapter_exit_restarts_at_most_once_a_minute() {
        let (session, rx, _) = start("exit");
        let session = session.unwrap();
        session.prompt("go");
        assert_eq!(recv(&rx), Event::Exited);
        let resume = session.resume_id();
        assert_eq!(resume, Some("s1".into()));
        let (command, log) = fake("resume");
        let _resumed = Session::start(&command, log.parent().unwrap(), "built-in", toolbox(), resume.as_deref(), |_| {}).unwrap();
        let load = sent(&log, "session/load")["params"].clone();
        assert_eq!(load["sessionId"], "s1");
        assert_eq!(load["_meta"]["systemPrompt"], json!({"append":"built-in\n\nrole text"}));
        let (command, log) = fake("lost");
        let fresh = Session::start(&command, log.parent().unwrap(), "built-in", toolbox(), Some("gone"), |_| {}).unwrap();
        assert_eq!(sent(&log, "session/load")["params"]["sessionId"], "gone");
        assert!(sent(&log, "session/new")["params"].get("sessionId").is_none());
        assert_eq!(fresh.id(), "s1");
        let (command, log) = fake("noload");
        assert_eq!(Session::start(&command, log.parent().unwrap(), "built-in", toolbox(), Some("s1"), |_| {}).unwrap().resume_id(), None);
        let mut restarts = Restarts::default();
        let t0 = Instant::now();
        assert!(restarts.allow(t0, true));
        assert!(!restarts.allow(t0 + Duration::from_secs(59), true));
        assert!(restarts.allow(t0 + Duration::from_secs(60), true));
    }

    #[test]
    fn user_starts_are_not_throttled() {
        let mut restarts = Restarts::default();
        let t0 = Instant::now();
        assert!(restarts.allow(t0, false));
        assert!(restarts.allow(t0 + Duration::from_secs(1), false));
        assert!(!restarts.allow(t0 + Duration::from_secs(2), true));
        assert!(restarts.allow(t0 + Duration::from_secs(61), true));
    }

    #[test]
    fn unanswered_start_times_out() {
        let (session, _, _) = start("silent");
        assert_eq!(session.err(), Some(StartError::Protocol("timed out".into())));
    }
}
