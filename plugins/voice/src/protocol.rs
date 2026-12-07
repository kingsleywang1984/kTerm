use serde::{Deserialize, Serialize};

#[derive(Debug, PartialEq, Eq)]
pub enum Input {
    Command(String),
    Focus(bool),
    Mode(bool),
    Reply { turn: String, text: String, done: bool },
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum RawInput {
    Command { name: String },
    Focus { focused: bool },
    Event { topic: String, #[serde(default)] data: serde_json::Value },
}

impl Input {
    pub fn parse(line: &str) -> Option<Self> {
        Some(match serde_json::from_str::<RawInput>(line).ok()? {
            RawInput::Command { name } => Input::Command(name),
            RawInput::Focus { focused } => Input::Focus(focused),
            RawInput::Event { topic, data } => match topic.as_str() {
                "assistant.mode" => Input::Mode(data["active"].as_bool()?),
                "assistant.reply" => Input::Reply {
                    turn: data["turn"].to_string(),
                    text: data["text"].as_str().unwrap_or_default().to_string(),
                    done: data["done"].as_bool().unwrap_or(false),
                },
                _ => return None,
            },
        })
    }
}

pub enum Output {
    Status(String),
    InsertText(String),
    Notice(String),
    Speaking(bool),
}

#[derive(Serialize)]
struct Line<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    text: &'a str,
}

impl Output {
    pub fn to_line(&self) -> String {
        let (kind, text) = match self {
            Output::Status(text) => ("status", text),
            Output::InsertText(text) => ("insertText", text),
            Output::Notice(text) => ("notice", text),
            Output::Speaking(active) => return format!(r#"{{"type":"speaking","active":{active}}}"#),
        };
        serde_json::to_string(&Line { kind, text }).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Copy)]
pub enum State {
    Downloading,
    Loading,
    Listening,
    Transcribing,
    Paused,
    Error,
}

pub fn status_text(state: State, detail: &str) -> String {
    let label = match state {
        State::Downloading => "⬇",
        State::Loading => "⏳ loading",
        State::Listening => "🎙 listening",
        State::Transcribing => "✍ transcribing",
        State::Paused => "⏸ paused",
        State::Error => "⚠",
    };
    format!("{label} {detail}").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_inputs() {
        assert_eq!(Input::parse(r#"{"type":"command","name":"toggle"}"#), Some(Input::Command("toggle".into())));
        assert_eq!(Input::parse(r#"{"type":"focus","focused":false}"#), Some(Input::Focus(false)));
        assert_eq!(Input::parse(r#"{"type":"event","topic":"assistant.mode","terminal":0,"data":{"active":true}}"#), Some(Input::Mode(true)));
        assert_eq!(
            Input::parse(r#"{"type":"event","topic":"assistant.reply","terminal":0,"data":{"turn":"7","text":"好。","done":false}}"#),
            Some(Input::Reply { turn: r#""7""#.into(), text: "好。".into(), done: false })
        );
        assert_eq!(Input::parse(r#"{"type":"event","topic":"other","terminal":0,"data":{}}"#), None);
        assert_eq!(Input::parse(r#"{"type":"x"}"#), None);
        assert_eq!(Input::parse("junk"), None);
    }

    #[test]
    fn outputs_serialise() {
        assert_eq!(Output::Status("🎙 listening".into()).to_line(), r#"{"type":"status","text":"🎙 listening"}"#);
        assert_eq!(Output::InsertText("hi".into()).to_line(), r#"{"type":"insertText","text":"hi"}"#);
        assert_eq!(Output::Speaking(true).to_line(), r#"{"type":"speaking","active":true}"#);
    }

    #[test]
    fn status_texts() {
        assert_eq!(status_text(State::Downloading, "42%"), "⬇ 42%");
        assert_eq!(status_text(State::Error, "no mic"), "⚠ no mic");
        assert_eq!(status_text(State::Listening, ""), "🎙 listening");
    }
}
