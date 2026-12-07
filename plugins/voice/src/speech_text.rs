use serde::de::DeserializeOwned;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct SpeechSettings {
    pub enabled: bool,
    pub voice: String,
    pub speed: f32,
    pub guard_ms: u64,
}

impl Default for SpeechSettings {
    fn default() -> Self {
        Self { enabled: true, voice: "zf_001".to_string(), speed: 1.0, guard_ms: 300 }
    }
}

fn field<T: DeserializeOwned>(speech: &Value, name: &str) -> Option<T> {
    serde_json::from_value(speech.get(name)?.clone()).ok()
}

impl SpeechSettings {
    pub fn from_config(json: &str) -> Self {
        let config = serde_json::from_str::<Value>(json).unwrap_or_default();
        let speech = &config["speech"];
        let default = Self::default();
        Self {
            enabled: field(speech, "enabled").unwrap_or(default.enabled),
            voice: field(speech, "voice").unwrap_or(default.voice),
            speed: field(speech, "speed").unwrap_or(default.speed).clamp(0.5, 2.0),
            guard_ms: field(speech, "guardMs").unwrap_or(default.guard_ms).min(5000),
        }
    }

    pub fn from_env() -> Self {
        Self::from_config(&std::env::var("KTERM_PLUGIN_CONFIG").unwrap_or_default())
    }
}

const FENCE: &str = "```";

#[derive(Default)]
pub struct Sentences {
    pending: String,
    text: String,
    in_code: bool,
}

impl Sentences {
    pub fn push(&mut self, chunk: &str) -> Vec<String> {
        self.pending.push_str(chunk);
        self.absorb();
        self.take_sentences()
    }

    pub fn finish(&mut self) -> Option<String> {
        if !self.in_code {
            self.text.push_str(&std::mem::take(&mut self.pending));
        }
        self.pending.clear();
        self.in_code = false;
        let rest = std::mem::take(&mut self.text);
        let rest = rest.trim();
        rest.chars().any(char::is_alphanumeric).then(|| rest.to_string())
    }

    fn absorb(&mut self) {
        loop {
            match self.pending.find(FENCE) {
                Some(at) => {
                    if !self.in_code {
                        self.text.push_str(&self.pending[..at]);
                    }
                    self.pending.drain(..at + FENCE.len());
                    self.in_code = !self.in_code;
                }
                None => {
                    let held = self.pending.chars().rev().take(2).take_while(|&c| c == '`').count();
                    let ready = self.pending.len() - held;
                    if !self.in_code {
                        self.text.push_str(&self.pending[..ready]);
                    }
                    self.pending.drain(..ready);
                    return;
                }
            }
        }
    }

    fn take_sentences(&mut self) -> Vec<String> {
        let mut sentences = Vec::new();
        let mut current = String::new();
        let mut chars = self.text.chars().peekable();
        while let Some(c) = chars.next() {
            current.push(c);
            let ends = match c {
                '。' | '！' | '？' | '；' | '!' | '?' | ';' | '\n' => true,
                '.' => chars.peek().is_some_and(|next| next.is_whitespace()),
                _ => false,
            };
            let in_url = matches!(c, '!' | '?' | ';')
                && chars.peek().is_none_or(|next| next.is_ascii() && !next.is_whitespace())
                && current.rsplit(char::is_whitespace).next().is_some_and(|token| token.contains("://"));
            if ends && !in_url {
                let sentence = std::mem::take(&mut current);
                let sentence = sentence.trim();
                if sentence.chars().any(char::is_alphanumeric) {
                    sentences.push(sentence.to_string());
                }
            }
        }
        self.text = current;
        sentences
    }
}

pub fn clean(sentence: &str, known: &dyn Fn(&str) -> bool) -> String {
    sentence
        .chars()
        .filter(|&c| c != '`')
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .map(|token| clean_token(token, known))
        .collect::<Vec<_>>()
        .join(" ")
}

fn clean_token(token: &str, known: &dyn Fn(&str) -> bool) -> String {
    let mut out = String::new();
    let mut rest = token;
    while let Some(c) = rest.chars().next() {
        let end = rest.find(|ch: char| ch.is_ascii() != c.is_ascii()).unwrap_or(rest.len());
        let (run, tail) = rest.split_at(end);
        out.push_str(&if c.is_ascii() { clean_ascii(run, known) } else { run.to_string() });
        rest = tail;
    }
    out
}

fn clean_ascii(run: &str, known: &dyn Fn(&str) -> bool) -> String {
    if let Some(at) = run.find("://") {
        let start = run[..at].trim_end_matches(|c: char| c.is_ascii_alphabetic()).len();
        return format!("{}链接", speak_words(&run[..start], known));
    }
    let run = if is_path(run) { run.rsplit('/').find(|part| !part.is_empty()).unwrap_or(run) } else { run };
    let flag = run.trim_start_matches('-');
    let run = if flag.starts_with(|c: char| c.is_ascii_alphabetic()) { flag } else { run };
    speak_words(run, known)
}

fn is_path(run: &str) -> bool {
    let has_extension = || {
        let last = run.rsplit('/').next().unwrap_or("");
        last.split_once('.').is_some_and(|(stem, ext)| !stem.is_empty() && ext.starts_with(|c: char| c.is_ascii_alphabetic()))
    };
    run.contains("~/") || run.starts_with('/') || run.starts_with("./") || (run.contains('/') && has_extension())
}

fn is_joiner(c: char) -> bool {
    matches!(c, '-' | '.' | '_')
}

fn speak_words(text: &str, known: &dyn Fn(&str) -> bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_alphanumeric() {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        while i < chars.len()
            && (chars[i].is_ascii_alphanumeric()
                || ((is_joiner(chars[i]) || chars[i] == '\'')
                    && chars.get(i + 1).is_some_and(char::is_ascii_alphanumeric)))
        {
            i += 1;
        }
        out.push_str(&speak_word(&chars[start..i].iter().collect::<String>(), known));
    }
    out
}

fn speak_word(word: &str, known: &dyn Fn(&str) -> bool) -> String {
    if word.chars().all(|c| c.is_ascii_digit() || is_joiner(c)) || known(&word.to_lowercase()) {
        return word.to_string();
    }
    if word.contains(is_joiner) {
        return word.split(is_joiner).map(|part| speak_word(part, known)).collect::<Vec<_>>().join(" ");
    }
    word.chars().filter(|&c| c != '\'').map(String::from).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lexicon(word: &str) -> bool {
        matches!(word, "rm" | "build" | "clients" | "main" | "app" | "see" | "now" | "is" | "didn't")
    }

    #[test]
    fn sentences_split_across_chunks_and_skip_code_blocks() {
        let mut sentences = Sentences::default();
        let mut spoken = sentences.push("好的。先运行 build, then ``");
        spoken.extend(sentences.push("`sh\nrm -rf x。\n``"));
        spoken.extend(sentences.push("`\n完成了! Version 3.5 is out. Done"));
        assert_eq!(spoken, ["好的。", "先运行 build, then", "完成了!", "Version 3.5 is out."]);
        assert_eq!(sentences.finish().as_deref(), Some("Done"));
        assert_eq!(sentences.finish(), None);
        let mut urls = sentences.push("open https://x.com/a?b=1;c=2 now? ok");
        urls.extend(sentences.finish());
        assert_eq!(urls, ["open https://x.com/a?b=1;c=2 now?", "ok"]);
        let mut split = sentences.push("see https://x.com/a?");
        split.extend(sentences.push("b=1 ok. "));
        split.extend(sentences.push("go https://y.com/a?好的。"));
        assert_eq!(split, ["see https://x.com/a?b=1 ok.", "go https://y.com/a?", "好的。"]);
    }

    #[test]
    fn clean_spells_unknown_words_shortens_paths_and_replaces_urls() {
        let cases = [
            ("rm -rf build", "rm r f build"),
            ("PR", "P R"),
            ("api", "a p i"),
            ("KDT-2596", "K D T 2596"),
            ("kindo.clients", "k i n d o clients"),
            ("503", "503"),
            ("see https://example.com/x now", "see 链接 now"),
            ("~/work/kterm/app/src/main.ts", "main t s"),
            ("`app`", "app"),
            ("didn't ain't", "didn't a i n t"),
            ("版本3.5。", "版本3.5。"),
            ("详情见https://github.com/x/y，请先合并这个PR。", "详情见链接，请先合并这个P R。"),
            ("12/15 build", "12/15 build"),
            ("rm/build", "rm/build"),
            ("修改了src/main.ts文件", "修改了main t s文件"),
            ("see src/main.ts.", "see main t s."),
            ("build\0now", "build now"),
            ("见src/main.ts:42。", "见main t s:42。"),
            ("3/4.5", "3/4.5"),
        ];
        for (input, expected) in cases {
            assert_eq!(clean(input, &lexicon), expected, "{input}");
        }
    }

    #[test]
    fn speech_settings_default_and_override() {
        assert_eq!(SpeechSettings::from_config(""), SpeechSettings::default());
        assert_eq!(SpeechSettings::from_config(r#"{"speech":{}}"#), SpeechSettings::default());
        let settings = SpeechSettings::from_config(r#"{"speech":{"voice":"zf_002","guardMs":500,"enabled":false}}"#);
        assert_eq!(
            settings,
            SpeechSettings { enabled: false, voice: "zf_002".to_string(), speed: 1.0, guard_ms: 500 }
        );
        let settings = SpeechSettings::from_config(r#"{"speech":{"enabled":"no","voice":"zf_002","speed":9,"guardMs":99999999999}}"#);
        assert_eq!(
            settings,
            SpeechSettings { enabled: true, voice: "zf_002".to_string(), speed: 2.0, guard_ms: 5000 }
        );
        assert_eq!(SpeechSettings::from_config(r#"{"speech":{"speed":0}}"#).speed, 0.5);
    }
}
