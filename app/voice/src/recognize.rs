use std::path::Path;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState};
use zhconv::{zhconv, Variant};

const INITIAL_PROMPT: &str = "以下是简体中文和英文混合的技术对话。";
const HALLUCINATIONS: &[&str] = &[
    "字幕由amaraorg社区提供",
    "谢谢观看",
    "thankyouforwatching",
    "请不吝点赞订阅转发打赏支持明镜与点点栏目",
];

pub struct Recognizer {
    state: WhisperState,
}

impl Recognizer {
    pub fn load(model: &Path) -> Result<Self, String> {
        let path = model.to_str().ok_or("model path is not valid UTF-8")?;
        let ctx = WhisperContext::new_with_params(path, WhisperContextParameters::default()).map_err(|e| e.to_string())?;
        let state = ctx.create_state().map_err(|e| e.to_string())?;
        Ok(Self { state })
    }

    pub fn transcribe(&mut self, samples: &[f32]) -> Result<Option<String>, String> {
        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_language(Some("zh"));
        params.set_initial_prompt(INITIAL_PROMPT);
        params.set_no_context(true);
        params.set_suppress_nst(true);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_special(false);
        params.set_print_timestamps(false);
        self.state.full(params, samples).map_err(|e| e.to_string())?;
        let raw: String = self.state.as_iter().filter_map(|segment| segment.to_str_lossy().ok().map(|t| t.into_owned())).collect();
        Ok(clean_text(&raw))
    }
}

pub fn clean_text(raw: &str) -> Option<String> {
    let text = zhconv(raw.trim(), Variant::ZhHans);
    let key = normalize(&text);
    if key.is_empty() || HALLUCINATIONS.contains(&key.as_str()) {
        return None;
    }
    Some(text)
}

fn normalize(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_traditional_to_simplified() {
        assert_eq!(clean_text("幫我看一下這個檔案").as_deref(), Some("帮我看一下这个档案"));
    }

    #[test]
    fn keeps_english_terms() {
        assert_eq!(clean_text(" 帮我 review 一下这个 PR ").as_deref(), Some("帮我 review 一下这个 PR"));
    }

    #[test]
    fn drops_punctuation_only() {
        assert_eq!(clean_text("。。"), None);
        assert_eq!(clean_text("   "), None);
    }

    #[test]
    fn drops_known_hallucinations() {
        for text in [
            "字幕由Amara.org社区提供",
            "谢谢观看",
            "Thank you for watching.",
            "请不吝点赞 订阅 转发 打赏支持明镜与点点栏目",
        ] {
            assert_eq!(clean_text(text), None, "{text}");
        }
    }
}
