use serde::Serialize;
use serde_json::Value;

#[derive(Debug, PartialEq, Serialize)]
pub struct Item {
    pub label: &'static str,
    pub percent: f64,
    pub level: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

#[derive(Debug, Clone, Copy)]
struct Window {
    percent: f64,
    resets_at: Option<u64>,
}

#[derive(Debug)]
pub struct Limits {
    five_hour: Option<Window>,
    seven_day: Option<Window>,
}

fn context_level(percent: f64) -> &'static str {
    match percent {
        p if p >= 85.0 => "critical",
        p if p >= 70.0 => "warn",
        _ => "ok",
    }
}

fn quota_level(percent: f64, normal: &'static str) -> &'static str {
    match percent {
        p if p >= 90.0 => "critical",
        p if p >= 75.0 => "warn",
        _ => normal,
    }
}

pub fn until(reset: u64, now: u64) -> String {
    let left = reset.saturating_sub(now);
    match (left / 86400, left / 3600 % 24, left / 60 % 60) {
        (0, 0, m) => format!("{m}m"),
        (0, h, m) => format!("{h}h{m}m"),
        (d, _, _) => format!("{d}d"),
    }
}

pub fn context_item(data: &Value) -> Option<Item> {
    let window = data.get("context_window")?;
    let native = window["used_percentage"].as_f64().filter(|p| *p > 0.0);
    let usage = &window["current_usage"];
    let tokens: f64 = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"]
        .iter()
        .filter_map(|k| usage[k].as_f64())
        .sum();
    let size = window["context_window_size"].as_f64().unwrap_or(0.0);
    let percent = native.or((tokens > 0.0 && size > 0.0).then(|| tokens / size * 100.0))?.min(100.0);
    Some(Item { label: "ctx", percent, level: context_level(percent), hint: None })
}

fn window(value: &Value) -> Option<Window> {
    Some(Window { percent: value["used_percentage"].as_f64()?, resets_at: value["resets_at"].as_u64() })
}

pub fn limits(data: &Value) -> Option<Limits> {
    let limits = data.get("rate_limits")?;
    Some(Limits { five_hour: window(&limits["five_hour"]), seven_day: window(&limits["seven_day"]) })
}

pub fn limit_items(limits: &Limits, now: u64) -> Vec<Item> {
    [("5h", "info", limits.five_hour), ("7d", "accent", limits.seven_day)]
        .into_iter()
        .filter_map(|(label, normal, window)| {
            let window = window.filter(|w| w.resets_at.is_none_or(|r| r > now))?;
            let percent = window.percent.min(100.0);
            Some(Item { label, percent, level: quota_level(percent, normal), hint: window.resets_at.map(|r| until(r, now)) })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn levels_follow_thresholds() {
        assert_eq!([69.0, 70.0, 84.0, 85.0].map(context_level), ["ok", "warn", "warn", "critical"]);
        assert_eq!([74.0, 75.0, 89.0, 90.0].map(|p| quota_level(p, "info")), ["info", "warn", "warn", "critical"]);
    }

    #[test]
    fn until_formats_days_hours_and_minutes() {
        assert_eq!(until(3 * 86400 + 5, 0), "3d");
        assert_eq!(until(3600 + 12 * 60 + 30, 0), "1h12m");
        assert_eq!(until(12 * 60 + 59, 0), "12m");
        assert_eq!(until(10, 0), "0m");
    }

    #[test]
    fn context_uses_native_percentage_then_current_usage() {
        let native = json!({ "context_window": { "used_percentage": 38.4, "context_window_size": 200000 } });
        assert_eq!(context_item(&native).map(|i| (i.percent, i.level)), Some((38.4, "ok")));
        let fallback = json!({ "context_window": { "used_percentage": 0, "context_window_size": 200000,
            "current_usage": { "input_tokens": 1000, "cache_creation_input_tokens": 9000, "cache_read_input_tokens": 150000 } } });
        assert_eq!(context_item(&fallback).map(|i| (i.percent, i.level)), Some((80.0, "warn")));
        assert_eq!(context_item(&json!({ "context_window": { "used_percentage": null } })), None);
        assert_eq!(context_item(&json!({})), None);
    }

    #[test]
    fn limit_items_skip_missing_and_expired_windows() {
        let data = json!({ "rate_limits": {
            "five_hour": { "used_percentage": 78, "resets_at": 1000 + 4320 },
            "seven_day": { "used_percentage": 21, "resets_at": 500 } } });
        let parsed = limits(&data).unwrap();
        let items = limit_items(&parsed, 1000);
        assert_eq!(items.len(), 1);
        assert_eq!((items[0].label, items[0].percent, items[0].level, items[0].hint.as_deref()), ("5h", 78.0, "warn", Some("1h12m")));
        let both = limits(&json!({ "rate_limits": { "five_hour": { "used_percentage": 10 }, "seven_day": { "used_percentage": 20 } } })).unwrap();
        assert_eq!(limit_items(&both, 1000).iter().map(|i| i.level).collect::<Vec<_>>(), ["info", "accent"]);
        assert!(limits(&json!({})).is_none());
    }
}
