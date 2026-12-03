use crate::plugins::Manifest;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Platform {
    Mac,
    Other,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Binding {
    Core { id: String },
    Plugin { id: String, command: String },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Entry {
    pub id: String,
    pub label: String,
    pub key: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Resolved {
    pub bindings: BTreeMap<String, Binding>,
    pub entries: Vec<Entry>,
    pub notices: Vec<String>,
    pub consumed: Vec<String>,
}

const MODIFIERS: [&str; 4] = ["Cmd", "Ctrl", "Alt", "Shift"];

impl Platform {
    pub fn current() -> Self {
        if crate::platform::IS_MAC { Self::Mac } else { Self::Other }
    }

    fn primary(self) -> &'static str {
        match self {
            Self::Mac => "Cmd",
            Self::Other => "Ctrl",
        }
    }
}

struct CoreAction {
    id: String,
    label: String,
    mac: String,
    other: String,
}

fn core_actions() -> Vec<CoreAction> {
    let action = |id: &str, label: &str, mac: &str, other: &str| CoreAction {
        id: id.into(),
        label: label.into(),
        mac: mac.into(),
        other: other.into(),
    };
    let mut actions = vec![
        action("newTerminal", "New terminal", "Cmd+T", "Ctrl+Shift+T"),
        action("newWorkspace", "New workspace", "Cmd+Shift+T", "Ctrl+Shift+N"),
        action("closeTerminal", "Close terminal", "Cmd+W", "Ctrl+Shift+W"),
        action("previousTerminal", "Previous terminal", "Cmd+Shift+[", "Ctrl+PageUp"),
        action("nextTerminal", "Next terminal", "Cmd+Shift+]", "Ctrl+PageDown"),
        action("toggleDiff", "Diff view", "Cmd+D", "Ctrl+Shift+D"),
        action("toggleGitPanel", "Git panel", "Cmd+G", "Ctrl+Shift+G"),
        action("refreshDiff", "Refresh diff", "Cmd+R", "Ctrl+Shift+R"),
        action("toggleSidebar", "Collapse left panel", "Cmd+B", "Ctrl+Shift+B"),
        action("showShortcuts", "Show shortcuts", "Cmd+/", "Ctrl+Shift+/"),
        action("askAssistant", "Ask assistant", "Cmd+K", "Ctrl+Shift+K"),
    ];
    actions.extend((1..=9).map(|i| action(&format!("workspace{i}"), &format!("Workspace {i}"), &format!("Cmd+{i}"), &format!("Alt+{i}"))));
    actions.extend(
        (1..=9).map(|i| action(&format!("terminal{i}"), &format!("Terminal {i}"), &format!("Cmd+Alt+{i}"), &format!("Ctrl+Shift+{i}"))),
    );
    actions
}

fn reserved(platform: Platform) -> Vec<String> {
    let keys: &[&str] = match platform {
        Platform::Mac => &["Cmd+Q", "Cmd+H", "Cmd+C", "Cmd+V", "Cmd+X", "Cmd+A", "Cmd+Z", "Cmd+Shift+Z"],
        Platform::Other => &["Ctrl+Q", "Ctrl+C", "Ctrl+V", "Ctrl+X", "Ctrl+A", "Ctrl+Z", "Ctrl+Shift+Z", "Ctrl+Shift+C", "Ctrl+Shift+V"],
    };
    keys.iter().filter_map(|k| parse_key(k, platform)).collect()
}

fn swallowed(platform: Platform) -> Vec<String> {
    let keys: Vec<String> = match platform {
        Platform::Mac => (1..=9).map(|i| format!("Cmd+{i}")).collect(),
        Platform::Other => vec!["Ctrl+Shift+R".into()],
    };
    keys.iter().filter_map(|k| parse_key(k, platform)).collect()
}

fn key_code(key: &str) -> Option<String> {
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if c.is_ascii_alphabetic() => Some(format!("Key{}", c.to_ascii_uppercase())),
        (Some(c), None) if c.is_ascii_digit() => Some(format!("Digit{c}")),
        _ => match key {
            "[" => Some("BracketLeft".into()),
            "]" => Some("BracketRight".into()),
            "/" => Some("Slash".into()),
            "PageUp" | "PageDown" => Some(key.into()),
            _ => None,
        },
    }
}

fn split(key: &str) -> (Vec<&str>, &str) {
    let mut parts: Vec<&str> = key.split('+').collect();
    let main = parts.pop().unwrap_or_default();
    (parts, main)
}

fn parse_key(key: &str, platform: Platform) -> Option<String> {
    let (parts, main) = split(key);
    let code = key_code(main)?;
    let mut held = Vec::new();
    for part in parts {
        let modifier = if part == "Mod" { platform.primary() } else { part };
        if !MODIFIERS.contains(&modifier) {
            return None;
        }
        held.push(modifier);
    }
    let mut out: Vec<String> = MODIFIERS.iter().filter(|m| held.contains(m)).map(|m| m.to_string()).collect();
    out.push(code);
    Some(out.join("+"))
}

fn display_key(key: &str, platform: Platform) -> String {
    let (parts, main) = split(key);
    match platform {
        Platform::Mac => {
            let glyphs = parts.iter().map(|p| match *p {
                "Mod" | "Cmd" => "⌘",
                "Ctrl" => "⌃",
                "Alt" => "⌥",
                "Shift" => "⇧",
                other => other,
            });
            glyphs.collect::<String>() + main
        }
        Platform::Other => parts.iter().map(|p| if *p == "Mod" { "Ctrl" } else { p }).chain([main]).collect::<Vec<_>>().join("+"),
    }
}

fn plugin_key_code(key: &str, platform: Platform) -> Option<String> {
    let (modifiers, _) = split(key);
    if !modifiers.contains(&"Mod") || modifiers.iter().any(|m| *m == "Cmd" || *m == "Ctrl") {
        return None;
    }
    if platform == Platform::Other && (!modifiers.contains(&"Shift") || modifiers.contains(&"Alt")) {
        return None;
    }
    parse_key(key, platform)
}

fn user_key_code(key: &str, platform: Platform) -> Option<String> {
    let (modifiers, _) = split(key);
    if !modifiers.iter().any(|m| ["Mod", "Cmd", "Ctrl", "Alt"].contains(m)) {
        return None;
    }
    parse_key(key, platform)
}

struct Candidate {
    id: String,
    name: String,
    label: String,
    fallback: String,
    binding: Binding,
}

pub fn resolve(platform: Platform, plugins: &[&Manifest], overrides: &BTreeMap<String, String>) -> Resolved {
    let reserved = reserved(platform);
    let mut candidates: Vec<Candidate> = core_actions()
        .into_iter()
        .map(|a| Candidate {
            fallback: if platform == Platform::Mac { a.mac } else { a.other },
            name: a.id.clone(),
            binding: Binding::Core { id: a.id.clone() },
            id: a.id,
            label: a.label,
        })
        .collect();
    for plugin in plugins {
        for shortcut in &plugin.shortcuts {
            candidates.push(Candidate {
                id: format!("{}.{}", plugin.id, shortcut.command),
                name: plugin.name.clone(),
                label: format!("{}: {}", plugin.name, shortcut.command),
                fallback: shortcut.key.clone(),
                binding: Binding::Plugin { id: plugin.id.clone(), command: shortcut.command.clone() },
            });
        }
    }
    let mut order: Vec<&Candidate> = candidates.iter().collect();
    order.sort_by_key(|c| u8::from(matches!(c.binding, Binding::Plugin { .. })) * 2 + u8::from(!overrides.contains_key(&c.id)));
    let mut resolved = Resolved { consumed: swallowed(platform), ..Resolved::default() };
    let mut shown = BTreeMap::new();
    for c in order {
        let custom = overrides.get(&c.id);
        if custom.is_some_and(|k| k.is_empty()) {
            continue;
        }
        let key = custom.unwrap_or(&c.fallback);
        let code = match (custom, &c.binding) {
            (Some(_), _) => user_key_code(key, platform),
            (None, Binding::Core { .. }) => parse_key(key, platform),
            (None, Binding::Plugin { .. }) => plugin_key_code(key, platform),
        };
        let display = display_key(key, platform);
        match code {
            None => resolved.notices.push(format!("{}: invalid shortcut {key}", c.name)),
            Some(code) if reserved.contains(&code) => resolved.notices.push(format!("{}: {display} is reserved", c.name)),
            Some(code) if resolved.bindings.contains_key(&code) => {
                resolved.notices.push(format!("{}: {display} is already in use", c.name))
            }
            Some(code) => {
                resolved.bindings.insert(code, c.binding.clone());
                shown.insert(c.id.clone(), display);
            }
        }
    }
    resolved.entries = candidates
        .iter()
        .map(|c| Entry { id: c.id.clone(), label: c.label.clone(), key: shown.get(&c.id).cloned().unwrap_or_else(|| "—".into()) })
        .collect();
    for id in overrides.keys().filter(|id| !candidates.iter().any(|c| &c.id == *id)) {
        resolved.notices.push(format!("{id}: unknown shortcut action"));
    }
    resolved
}

#[cfg(test)]
mod tests {
    use super::*;
    use Platform::{Mac, Other};

    fn manifest(id: &str, name: &str, shortcuts: &[(&str, &str)]) -> Manifest {
        let shortcuts: Vec<_> = shortcuts.iter().map(|(key, command)| serde_json::json!({ "key": key, "command": command })).collect();
        serde_json::from_value(serde_json::json!({ "id": id, "name": name, "command": "x", "shortcuts": shortcuts })).unwrap()
    }

    fn voice() -> Manifest {
        manifest("voice", "Voice input", &[("Mod+Shift+M", "toggle")])
    }

    fn overrides(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn core(id: &str) -> Binding {
        Binding::Core { id: id.into() }
    }

    fn entry(id: &str, label: &str, key: &str) -> Entry {
        Entry { id: id.into(), label: label.into(), key: key.into() }
    }

    #[test]
    fn parses_keys_per_platform() {
        assert_eq!(parse_key("Mod+Shift+M", Mac).as_deref(), Some("Cmd+Shift+KeyM"));
        assert_eq!(parse_key("Cmd+Shift+[", Mac).as_deref(), Some("Cmd+Shift+BracketLeft"));
        assert_eq!(parse_key("Mod+/", Mac).as_deref(), Some("Cmd+Slash"));
        assert_eq!(parse_key("Cmd+1", Mac).as_deref(), Some("Cmd+Digit1"));
        assert_eq!(parse_key("Mod+Shift+M", Other).as_deref(), Some("Ctrl+Shift+KeyM"));
        assert_eq!(parse_key("Ctrl+PageUp", Other).as_deref(), Some("Ctrl+PageUp"));
        assert_eq!(parse_key("Alt+3", Other).as_deref(), Some("Alt+Digit3"));
        for bad in ["Mod+Shift+constructor", "Mod+Hyper+M", "Mod+F13", ""] {
            assert_eq!(parse_key(bad, Mac), None, "{bad}");
        }
    }

    #[test]
    fn mac_defaults_are_unchanged() {
        let resolved = resolve(Mac, &[], &BTreeMap::new());
        assert!(resolved.notices.is_empty());
        let mut codes: Vec<String> = resolved
            .bindings
            .iter()
            .map(|(code, b)| match b {
                Binding::Core { id } => format!("{id}={code}"),
                Binding::Plugin { .. } => unreachable!(),
            })
            .collect();
        codes.sort();
        let mut expected: Vec<String> = [
            "newTerminal=Cmd+KeyT",
            "newWorkspace=Cmd+Shift+KeyT",
            "closeTerminal=Cmd+KeyW",
            "previousTerminal=Cmd+Shift+BracketLeft",
            "nextTerminal=Cmd+Shift+BracketRight",
            "toggleDiff=Cmd+KeyD",
            "toggleGitPanel=Cmd+KeyG",
            "refreshDiff=Cmd+KeyR",
            "toggleSidebar=Cmd+KeyB",
            "showShortcuts=Cmd+Slash",
            "askAssistant=Cmd+KeyK",
        ]
        .iter()
        .map(|s| s.to_string())
        .chain((1..=9).map(|i| format!("workspace{i}=Cmd+Digit{i}")))
        .chain((1..=9).map(|i| format!("terminal{i}=Cmd+Alt+Digit{i}")))
        .collect();
        expected.sort();
        assert_eq!(codes, expected);
        let other = resolve(Other, &[], &BTreeMap::new());
        assert!(other.notices.is_empty());
        let plain_ctrl: Vec<_> = other.bindings.keys().filter(|c| c.starts_with("Ctrl+") && c.matches('+').count() == 1).collect();
        assert_eq!(plain_ctrl, ["Ctrl+PageDown", "Ctrl+PageUp"]);
    }

    #[test]
    fn plugin_shortcuts_bind_from_their_manifests() {
        let voice = voice();
        let resolved = resolve(Mac, &[&voice], &BTreeMap::new());
        assert_eq!(resolved.bindings["Cmd+Shift+KeyM"], Binding::Plugin { id: "voice".into(), command: "toggle".into() });
    }

    #[test]
    fn overrides_rebind_and_disable_shortcuts() {
        let voice = voice();
        let resolved = resolve(Mac, &[&voice], &overrides(&[("newTerminal", "Mod+Shift+N"), ("closeTerminal", ""), ("voice.toggle", "")]));
        assert_eq!(resolved.bindings["Cmd+Shift+KeyN"], core("newTerminal"));
        assert!(!resolved.bindings.contains_key("Cmd+KeyT") && !resolved.bindings.contains_key("Cmd+KeyW"));
        assert!(!resolved.bindings.values().any(|b| matches!(b, Binding::Plugin { .. })));
        assert!(resolved.entries.contains(&entry("newTerminal", "New terminal", "⌘⇧N")));
        assert!(resolved.entries.contains(&entry("closeTerminal", "Close terminal", "—")));
        assert!(resolved.entries.contains(&entry("voice.toggle", "Voice input: toggle", "—")));
    }

    #[test]
    fn overrides_take_keys_from_defaults_regardless_of_table_order() {
        let resolved = resolve(Mac, &[], &overrides(&[("toggleSidebar", "Mod+T")]));
        assert_eq!(resolved.bindings["Cmd+KeyT"], core("toggleSidebar"));
        assert_eq!(resolved.notices, ["newTerminal: ⌘T is already in use"]);
        assert_eq!(resolved.entries[0].id, "newTerminal");
        assert_eq!(resolved.entries[1].id, "newWorkspace");
    }

    #[test]
    fn user_keys_need_a_modifier_but_may_use_alt() {
        let voice = voice();
        let resolved = resolve(Mac, &[&voice], &overrides(&[("voice.toggle", "Alt+V"), ("toggleDiff", "D")]));
        assert_eq!(resolved.bindings["Alt+KeyV"], Binding::Plugin { id: "voice".into(), command: "toggle".into() });
        assert_eq!(resolved.notices, ["toggleDiff: invalid shortcut D"]);
    }

    #[test]
    fn reserved_conflicting_and_unknown_entries_are_reported() {
        let voice = voice();
        let resolved = resolve(Mac, &[&voice], &overrides(&[("toggleDiff", "Mod+C"), ("voice.toggle", "Mod+T"), ("nope", "Mod+Shift+X")]));
        assert_eq!(resolved.bindings["Cmd+KeyT"], core("newTerminal"));
        assert_eq!(resolved.notices, ["toggleDiff: ⌘C is reserved", "Voice input: ⌘T is already in use", "nope: unknown shortcut action"]);
    }

    #[test]
    fn menu_keys_are_reserved_and_plugin_conflicts_are_reported() {
        assert_eq!(resolve(Other, &[], &overrides(&[("toggleDiff", "Mod+C")])).notices, ["toggleDiff: Ctrl+C is reserved"]);
        let (voice, second) = (voice(), manifest("dictate", "Dictate", &[("Mod+Shift+M", "go"), ("", "stop")]));
        let resolved = resolve(Mac, &[&voice, &second], &BTreeMap::new());
        assert_eq!(resolved.bindings["Cmd+Shift+KeyM"], Binding::Plugin { id: "voice".into(), command: "toggle".into() });
        assert_eq!(resolved.notices, ["Dictate: ⌘⇧M is already in use", "Dictate: invalid shortcut "]);
    }

    #[test]
    fn default_keys_of_consumed_actions_stay_consumed() {
        assert_eq!(resolve(Other, &[], &BTreeMap::new()).consumed, ["Ctrl+Shift+KeyR"]);
        assert_eq!(resolve(Mac, &[], &BTreeMap::new()).consumed.len(), 9);
    }

    #[test]
    fn plugin_key_rules() {
        assert_eq!(plugin_key_code("Mod+Shift+M", Other).as_deref(), Some("Ctrl+Shift+KeyM"));
        for (key, platform, ok) in [
            ("Mod+Shift+M", Mac, true),
            ("Mod+R", Mac, true),
            ("Mod+R", Other, false),
            ("Mod+Alt+R", Other, false),
            ("Mod+Shift+R", Other, true),
            ("Mod+Alt+Shift+R", Other, false),
            ("Mod+Alt+Shift+R", Mac, true),
            ("Shift+M", Mac, false),
            ("Cmd+M", Mac, false),
            ("Mod+Ctrl+M", Other, false),
        ] {
            assert_eq!(plugin_key_code(key, platform).is_some(), ok, "{key}");
        }
    }
}
