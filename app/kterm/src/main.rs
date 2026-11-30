const USAGE: &str = r#"usage: kterm <command>

  plugins                  list plugins and whether they are enabled
  plugins enable <id>      enable a plugin (takes effect immediately)
  plugins disable <id>     disable a plugin (takes effect immediately)
  shortcuts                list keyboard shortcuts
  reload                   re-read config.json and plugins
  <plugin> [command]       run a plugin command, or list them (e.g. kterm claude setup)
  send <topic>             send JSON from stdin to plugins subscribed to <topic>
  completions <shell>      print Tab completion for bash, zsh or fish
  help                     show this help

Tab completion: add to your shell config, e.g. ~/.zshrc:
  command -v kterm >/dev/null && eval "$(kterm completions zsh)"
For fish (~/.config/fish/config.fish):
  command -q kterm; and kterm completions fish | source"#;

const COMMANDS: &[&str] = &["plugins", "shortcuts", "reload", "send", "completions", "help"];
const PLUGIN_COMMANDS: &[&str] = &["enable", "disable"];
const SHELLS: &[&str] = &["bash", "zsh", "fish"];

const BASH: &str = r#"_kterm() {
  local IFS=$'\n'
  COMPREPLY=($(compgen -W "$(kterm complete "${COMP_WORDS[@]:1:COMP_CWORD-1}")" -- "${COMP_WORDS[COMP_CWORD]}"))
}
complete -F _kterm kterm"#;

const ZSH: &str = r#"_kterm() {
  local -a candidates
  candidates=(${(f)"$(kterm complete ${words[2,CURRENT-1]})"})
  compadd -a candidates
}
(( $+functions[compdef] )) || { autoload -Uz compinit && compinit -i; }
compdef _kterm kterm"#;

const FISH: &str = r#"complete -c kterm -f -a '(kterm complete (commandline -opc)[2..-1])'"#;

fn completion_script(shell: &str) -> Option<&'static str> {
    match shell {
        "bash" => Some(BASH),
        "zsh" => Some(ZSH),
        "fish" => Some(FISH),
        _ => None,
    }
}

fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut previous = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let substitute = previous + usize::from(ca != *cb);
            previous = row[j + 1];
            row[j + 1] = substitute.min(row[j] + 1).min(previous + 1);
        }
    }
    row[b.len()]
}

fn suggest<'a>(word: &str, options: &[&'a str]) -> Option<&'a str> {
    options.iter().map(|o| (distance(word, o), *o)).filter(|(d, _)| *d <= 2).min_by_key(|(d, _)| *d).map(|(_, o)| o)
}

fn complete_static(words: &[String]) -> Option<Vec<String>> {
    let owned = |list: &[&str]| list.iter().map(|w| w.to_string()).collect();
    match words.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["plugins"] => Some(owned(PLUGIN_COMMANDS)),
        ["completions"] => Some(owned(SHELLS)),
        ["plugins", "enable" | "disable"] => None,
        _ => Some(Vec::new()),
    }
}

fn unknown(kind: &str, word: &str, options: &[&str]) -> i32 {
    let hint = suggest(word, options).map(|s| format!(" Did you mean '{s}'?")).unwrap_or_default();
    eprintln!("kterm: unknown {kind} '{word}'.{hint} Run 'kterm help' for usage.");
    2
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let as_send = args.first().is_some_and(|arg0| std::path::Path::new(arg0).file_stem().is_some_and(|name| name == "kterm-send"));
    let rest = args.get(1..).unwrap_or_default();
    match (as_send, rest.first().map(String::as_str)) {
        (true, Some(topic)) => forward(topic),
        (true, None) => {}
        (false, Some("send")) => match rest.get(1) {
            Some(topic) => forward(topic),
            None => {
                eprintln!("{USAGE}");
                std::process::exit(2);
            }
        },
        (false, None | Some("help" | "--help" | "-h")) => {
            println!("{USAGE}");
            let commands = plugin_commands();
            if !commands.is_empty() {
                println!("\nPlugin commands:");
                for (id, name, description) in commands {
                    println!("  {:<25}{description}", format!("{id} {name}"));
                }
            }
        }
        (false, Some("completions")) => match rest.get(1).and_then(|shell| completion_script(shell)) {
            Some(script) => println!("{script}"),
            None => {
                eprintln!("usage: kterm completions <bash|zsh|fish>");
                std::process::exit(2);
            }
        },
        (false, Some("complete")) => complete(&rest[1..]),
        (false, Some("plugins")) => match rest.get(1) {
            Some(sub) if !PLUGIN_COMMANDS.contains(&sub.as_str()) => std::process::exit(unknown("plugins command", sub, PLUGIN_COMMANDS)),
            _ => std::process::exit(command(rest)),
        },
        (false, Some(name)) if COMMANDS.contains(&name) => std::process::exit(command(rest)),
        (false, Some(name @ "commands")) => std::process::exit(unknown("command", name, COMMANDS)),
        (false, Some(name)) => std::process::exit(plugin_command(name, rest)),
    }
}

#[cfg(unix)]
fn read_stdin() -> Vec<u8> {
    use std::io::Read;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        let mut body = Vec::new();
        if !std::io::IsTerminal::is_terminal(&stdin) && stdin.take(1 << 20).read_to_end(&mut body).is_ok() {
            let _ = tx.send(body);
        }
    });
    let body = rx.recv_timeout(std::time::Duration::from_secs(1)).unwrap_or_default();
    if body.is_empty() { b"{}".to_vec() } else { body }
}

#[cfg(unix)]
fn forward(topic: &str) {
    let (Some(socket), Ok(terminal)) = (std::env::var_os("KTERM_SOCKET"), std::env::var("KTERM_TERMINAL_ID")) else {
        return;
    };
    let _ = send_event(std::path::Path::new(&socket), topic, &terminal, &read_stdin());
}

#[cfg(unix)]
fn command(args: &[String]) -> i32 {
    match std::env::var_os("KTERM_SOCKET").map(|socket| request(std::path::Path::new(&socket), args)) {
        Some(Ok(reply)) => report(reply),
        _ => {
            eprintln!("kterm: not running inside kTerm");
            1
        }
    }
}

fn report((code, text): (i32, String)) -> i32 {
    if code == 0 {
        println!("{text}");
    } else {
        eprintln!("{text}");
    }
    code
}

#[cfg(unix)]
fn plugin_command(name: &str, args: &[String]) -> i32 {
    let Some(socket) = std::env::var_os("KTERM_SOCKET") else { return unknown("command", name, COMMANDS) };
    match request(std::path::Path::new(&socket), args) {
        Ok((2, text)) if text.starts_with("kterm: unknown command") => {
            let ids = plugin_ids(&plugin_commands());
            let options: Vec<&str> = COMMANDS.iter().copied().chain(ids.iter().map(String::as_str)).collect();
            unknown("command", name, &options)
        }
        Ok(reply) => report(reply),
        Err(_) => unknown("command", name, COMMANDS),
    }
}

#[cfg(not(unix))]
fn plugin_command(name: &str, _args: &[String]) -> i32 {
    unknown("command", name, COMMANDS)
}

fn plugin_ids(commands: &[(String, String, String)]) -> Vec<String> {
    let mut ids: Vec<String> = commands.iter().map(|(id, _, _)| id.clone()).collect();
    ids.dedup();
    ids
}

fn plugin_commands() -> Vec<(String, String, String)> {
    let text = ask(&["commands".to_string()]).unwrap_or_default();
    text.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, '\t');
            Some((parts.next()?.to_string(), parts.next()?.to_string(), parts.next().unwrap_or_default().to_string()))
        })
        .collect()
}

fn complete(words: &[String]) {
    let candidates: Vec<String> = match words {
        [] => COMMANDS.iter().map(|c| c.to_string()).chain(plugin_ids(&plugin_commands())).collect(),
        [id] if !COMMANDS.contains(&id.as_str()) => {
            plugin_commands().into_iter().filter(|(plugin, _, _)| plugin == id).map(|(_, name, _)| name).collect()
        }
        _ => complete_static(words).unwrap_or_else(|| {
            let text = ask(&["plugins".to_string(), "choices".into(), words[1].clone()]).unwrap_or_default();
            text.lines().map(String::from).collect()
        }),
    };
    for candidate in candidates {
        println!("{candidate}");
    }
}

#[cfg(unix)]
fn ask(args: &[String]) -> Option<String> {
    let socket = std::env::var_os("KTERM_SOCKET")?;
    request(std::path::Path::new(&socket), args).ok().filter(|(code, _)| *code == 0).map(|(_, text)| text)
}

#[cfg(not(unix))]
fn ask(_args: &[String]) -> Option<String> {
    None
}

#[cfg(not(unix))]
fn forward(_topic: &str) {}

#[cfg(not(unix))]
fn command(_args: &[String]) -> i32 {
    eprintln!("kterm: not supported on this platform yet");
    1
}

#[cfg(unix)]
fn connect(socket: &std::path::Path) -> std::io::Result<std::os::unix::net::UnixStream> {
    let stream = std::os::unix::net::UnixStream::connect(socket)?;
    stream.set_write_timeout(Some(std::time::Duration::from_millis(500)))?;
    Ok(stream)
}

#[cfg(unix)]
fn send_event(socket: &std::path::Path, topic: &str, terminal: &str, body: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut stream = connect(socket)?;
    stream.write_all(format!("event\t{topic}\t{terminal}\n").as_bytes())?;
    stream.write_all(body)
}

#[cfg(unix)]
fn request(socket: &std::path::Path, args: &[String]) -> std::io::Result<(i32, String)> {
    use std::io::{Read, Write};
    let mut stream = connect(socket)?;
    stream.set_read_timeout(Some(std::time::Duration::from_secs(10)))?;
    stream.write_all(format!("command\t{}", args.join("\t")).as_bytes())?;
    stream.shutdown(std::net::Shutdown::Write)?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply)?;
    let (code, text) = reply.split_once('\n').unwrap_or((&reply, ""));
    Ok((code.parse().unwrap_or(1), text.to_string()))
}

#[cfg(test)]
mod checks {
    use super::*;

    #[test]
    fn suggests_close_commands() {
        assert_eq!(suggest("plgins", COMMANDS), Some("plugins"));
        assert_eq!(suggest("shortcut", COMMANDS), Some("shortcuts"));
        assert_eq!(suggest("enabel", PLUGIN_COMMANDS), Some("enable"));
        assert_eq!(suggest("zzzzzz", COMMANDS), None);
    }

    #[test]
    fn completes_static_words() {
        assert_eq!(complete_static(&["plugins".into()]), Some(vec!["enable".to_string(), "disable".into()]));
        assert_eq!(complete_static(&["completions".into()]), Some(vec!["bash".to_string(), "zsh".into(), "fish".into()]));
        assert_eq!(complete_static(&["plugins".into(), "enable".into()]), None);
        assert_eq!(complete_static(&["reload".into()]), Some(vec![]));
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    fn listener(name: &str) -> (std::path::PathBuf, std::os::unix::net::UnixListener) {
        let dir = std::env::temp_dir().join(format!("kterm-cli-test-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.sock");
        let _ = std::fs::remove_file(&path);
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        (path, listener)
    }

    #[test]
    fn sends_event_header_and_body() {
        let (path, listener) = listener("event");
        let reader = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            listener.accept().unwrap().0.read_to_end(&mut bytes).unwrap();
            bytes
        });
        send_event(&path, "tool.statusline", "7", b"{\"a\":1}").unwrap();
        assert_eq!(reader.join().unwrap(), b"event\ttool.statusline\t7\n{\"a\":1}");
        assert!(send_event(&path.with_file_name("missing.sock"), "t", "7", b"{}").is_err());
    }

    #[test]
    fn sends_command_and_reads_reply() {
        let (path, listener) = listener("command");
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            stream.read_to_end(&mut request).unwrap();
            assert_eq!(request, b"command\tplugins\tenable\tvoice");
            stream.write_all(b"0\nEnabled Voice input.").unwrap();
        });
        let args = ["plugins".to_string(), "enable".into(), "voice".into()];
        assert_eq!(request(&path, &args).unwrap(), (0, "Enabled Voice input.".to_string()));
    }
}
