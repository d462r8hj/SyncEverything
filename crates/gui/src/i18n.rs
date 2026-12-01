//! All user visible text comes from `locales/*.json`.

use std::collections::HashMap;

const ENGLISH: &str = include_str!("../locales/en.json");
const GERMAN: &str = include_str!("../locales/de.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    English,
    German,
}

impl Language {
    /// German for any German locale, English for everything else.
    pub fn from_tag(tag: &str) -> Self {
        let primary = tag.split(['-', '_', '.']).next().unwrap_or_default();
        if primary.eq_ignore_ascii_case("de") {
            Language::German
        } else {
            Language::English
        }
    }

    /// `SYNC_EVERYTHING_LANG` overrides the system setting.
    pub fn detect() -> Self {
        std::env::var("SYNC_EVERYTHING_LANG")
            .ok()
            .or_else(sys_locale::get_locale)
            .map_or(Language::English, |tag| Language::from_tag(&tag))
    }
}

fn table(source: &str) -> HashMap<String, String> {
    serde_json::from_str(source).expect("translation files are checked by tests")
}

pub struct Texts {
    selected: HashMap<String, String>,
    fallback: HashMap<String, String>,
}

impl Texts {
    pub fn new(language: Language) -> Self {
        let source = match language {
            Language::English => ENGLISH,
            Language::German => GERMAN,
        };
        Texts {
            selected: table(source),
            fallback: table(ENGLISH),
        }
    }

    /// Falls back to English, then to the key itself.
    pub fn get(&self, key: &str) -> String {
        self.selected
            .get(key)
            .or_else(|| self.fallback.get(key))
            .map_or_else(|| key.to_string(), String::clone)
    }

    /// Fills `{name}` placeholders in one pass, so inserted values (such as
    /// folder names) are never interpreted again.
    pub fn fill(&self, key: &str, values: &[(&str, &str)]) -> String {
        let template = self.get(key);
        let mut rest = template.as_str();
        let mut out = String::new();
        while let Some(start) = rest.find('{') {
            out.push_str(&rest[..start]);
            rest = &rest[start..];
            let found = values.iter().find_map(|(name, value)| {
                rest.strip_prefix('{')?
                    .strip_prefix(name)?
                    .strip_prefix('}')
                    .map(|r| (value, r))
            });
            match found {
                Some((value, remaining)) => {
                    out.push_str(value);
                    rest = remaining;
                }
                None => {
                    out.push('{');
                    rest = &rest[1..];
                }
            }
        }
        out + rest
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn placeholders(text: &str) -> BTreeSet<&str> {
        text.split('{')
            .skip(1)
            .filter_map(|p| p.split_once('}'))
            .map(|(n, _)| n)
            .collect()
    }

    #[test]
    fn both_languages_are_complete() {
        let (en, de) = (table(ENGLISH), table(GERMAN));
        let keys = |t: &HashMap<String, String>| t.keys().cloned().collect::<BTreeSet<_>>();
        assert_eq!(keys(&en), keys(&de));
        for (key, text) in &en {
            assert_eq!(placeholders(text), placeholders(&de[key]), "{key}");
        }
    }

    #[test]
    fn every_key_used_in_the_code_exists() {
        let en = table(ENGLISH);
        let code = include_str!("ui.rs");
        // String literals that look like translation keys.
        for literal in code.split('"').skip(1).step_by(2) {
            let is_key = literal.contains('.')
                && !literal.ends_with('.')
                && literal
                    .chars()
                    .all(|c| c.is_ascii_alphabetic() || c == '.' || c == '_');
            assert!(
                !is_key || en.contains_key(literal),
                "missing translation {literal}"
            );
        }
    }

    #[test]
    fn every_status_value_has_a_text() {
        use sync_everything_core::IssueCode as I;
        use sync_everything_core::redundancy::Level as L;
        use sync_everything_core::snapshot::FolderState as S;
        let en = table(ENGLISH);
        let check = |prefix: &str, value: serde_json::Value| {
            let key = format!("{prefix}{}", value.as_str().unwrap());
            assert!(en.contains_key(&key), "missing {key}");
        };
        let value = |v: &dyn Fn() -> serde_json::Result<serde_json::Value>| v().unwrap();
        for i in [
            I::Syncing,
            I::Conflicts,
            I::DeviceOffline,
            I::DevicePaused,
            I::FolderPaused,
            I::FolderError,
            I::FailedItems,
            I::FolderNotAccepted,
            I::RemoteFolderPaused,
            I::StatusUnknown,
            I::ConflictScanUnavailable,
        ] {
            check("issue.", value(&|| serde_json::to_value(i)));
        }
        for l in [
            L::AtRisk,
            L::Unconfirmed,
            L::Redundant,
            L::Unknown,
            L::Empty,
        ] {
            check("redundancy.level.", value(&|| serde_json::to_value(l)));
        }
        for s in [
            S::Idle,
            S::Scanning,
            S::Syncing,
            S::Error,
            S::Paused,
            S::Unknown,
        ] {
            check("folder.state.", value(&|| serde_json::to_value(s)));
        }
    }

    #[test]
    fn language_selection_and_placeholders() {
        assert_eq!(Language::from_tag("de-DE"), Language::German);
        assert_eq!(Language::from_tag("de_AT.UTF-8"), Language::German);
        assert_eq!(Language::from_tag("fr-FR"), Language::English);
        assert_eq!(Language::from_tag("den"), Language::English);
        let texts = Texts::new(Language::English);
        assert_eq!(
            texts.fill(
                "redundancy.single_remote",
                &[("folder", "{device}"), ("device", "NAS")]
            ),
            "Only one complete copy of “{device}” is known, on “NAS”. This device does not have a complete copy."
        );
    }
}
