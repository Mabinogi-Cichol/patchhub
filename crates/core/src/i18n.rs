use serde_json::Value;
use std::{collections::HashMap, env, sync::OnceLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Locale {
    ZhCn,
    ZhTw,
    En,
    Ja,
}

impl Locale {
    pub const fn code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::ZhTw => "zh-TW",
            Self::En => "en",
            Self::Ja => "ja",
        }
    }

    pub fn normalize(input: &str) -> Self {
        let input = input.trim().to_ascii_lowercase().replace('_', "-");
        match input.as_str() {
            "zh-cn" | "zh-hans" | "zh-sg" | "schinese" => Self::ZhCn,
            "zh-tw" | "zh-hant" | "zh-hk" | "zh-mo" | "tchinese" => Self::ZhTw,
            "ja" | "japanese" => Self::Ja,
            code if code.starts_with("ja-") => Self::Ja,
            // English, including regional variants and Steam's `english`, is the default.
            _ => Self::En,
        }
    }
}

pub fn resolve_locale(explicit: Option<&str>, steam_language: Option<&str>) -> Locale {
    resolve(
        explicit,
        || steam_language.map(Locale::normalize),
        |name| env::var(name).ok(),
    )
}

pub fn current_locale() -> Locale {
    resolve(
        None,
        || {
            crate::steam::discover_roots()
                .iter()
                .find_map(|root| crate::steam_metadata::interface_language(root))
                .as_deref()
                .map(Locale::normalize)
        },
        |name| env::var(name).ok(),
    )
}

fn resolve(
    explicit: Option<&str>,
    steam_locale: impl FnOnce() -> Option<Locale>,
    read_env: impl Fn(&str) -> Option<String>,
) -> Locale {
    let preferred = |value: &str| {
        (!value.trim().eq_ignore_ascii_case("auto")).then(|| Locale::normalize(value))
    };
    read_env("PATCHHUB_LOCALE")
        .as_deref()
        .and_then(preferred)
        .or_else(|| explicit.and_then(preferred))
        .or_else(steam_locale)
        .or_else(|| {
            ["LC_ALL", "LANG"]
                .into_iter()
                .filter_map(read_env)
                .find(|value| !value.trim().is_empty())
                .map(|value| {
                    let code = value
                        .split_once(['.', '@'])
                        .map_or(value.as_str(), |(code, _)| code);
                    Locale::normalize(code)
                })
        })
        .unwrap_or(Locale::En)
}

type Dictionary = HashMap<String, String>;

fn flatten(dictionary: &mut Dictionary, key: &str, value: Value) {
    match value {
        Value::Object(children) => {
            for (child, value) in children {
                flatten(dictionary, &format!("{key}.{child}"), value);
            }
        }
        Value::String(message) => {
            dictionary.insert(key.to_owned(), message);
        }
        _ => panic!("expected an i18n object or string at {key}"),
    }
}

pub fn t(locale: Locale, key: &str, params: &[(&str, &str)]) -> String {
    static DICTIONARIES: OnceLock<[Dictionary; 4]> = OnceLock::new();
    let dictionaries = DICTIONARIES.get_or_init(|| {
        [
            include_str!("../../../packages/i18n/locales/zh-CN.json"),
            include_str!("../../../packages/i18n/locales/zh-TW.json"),
            include_str!("../../../packages/i18n/locales/en.json"),
            include_str!("../../../packages/i18n/locales/ja.json"),
        ]
        .map(|source| {
            let mut source: Value =
                serde_json::from_str(source).expect("invalid embedded i18n JSON");
            let mut dictionary = Dictionary::new();
            for namespace in ["codes", "core"] {
                flatten(&mut dictionary, namespace, source[namespace].take());
            }
            dictionary
        })
    });
    let template = lookup(dictionaries, locale, key);
    if params.is_empty() {
        return template.to_owned();
    }

    let mut message = String::with_capacity(template.len());
    for part in template.split_inclusive('}') {
        if let Some((prefix, name)) = part
            .strip_suffix('}')
            .and_then(|part| part.rsplit_once('{'))
        {
            if let Some((_, value)) = params.iter().find(|(param, _)| *param == name) {
                message.push_str(prefix);
                message.push_str(value);
                continue;
            }
        }
        message.push_str(part);
    }
    message
}

fn lookup<'a>(dictionaries: &'a [Dictionary; 4], locale: Locale, key: &'a str) -> &'a str {
    [locale, Locale::En, Locale::ZhCn]
        .into_iter()
        .find_map(|locale| dictionaries[locale as usize].get(key).map(String::as_str))
        .unwrap_or(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_locale_codes_and_steam_languages() {
        for (inputs, locale, code) in [
            (
                &["zh-CN", " ZH_hans ", "zh-SG", "schinese"][..],
                Locale::ZhCn,
                "zh-CN",
            ),
            (
                &["zh-TW", "zh-Hant", "zh-HK", "zh-MO", "tchinese"][..],
                Locale::ZhTw,
                "zh-TW",
            ),
            (&["en", "en-US", "english", "de-DE"][..], Locale::En, "en"),
            (&["ja", "JA_jp", "japanese"][..], Locale::Ja, "ja"),
        ] {
            assert_eq!(locale.code(), code);
            for input in inputs {
                assert_eq!(Locale::normalize(input), locale, "{input}");
            }
        }
    }

    #[test]
    fn resolves_priority_and_skips_auto() {
        let resolve_with = |override_value: Option<&str>,
                            explicit,
                            steam: Option<&str>,
                            lc_all: Option<&str>,
                            lang: Option<&str>| {
            resolve(
                explicit,
                || steam.map(Locale::normalize),
                |name| {
                    match name {
                        "PATCHHUB_LOCALE" => override_value,
                        "LC_ALL" => lc_all,
                        "LANG" => lang,
                        _ => unreachable!(),
                    }
                    .map(str::to_owned)
                },
            )
        };
        let lc_all = Some("zh_CN.UTF-8");
        let lang = Some("ja_JP.UTF-8");
        assert_eq!(
            resolve_with(Some("en-US"), Some("ja"), Some("tchinese"), lc_all, lang),
            Locale::En
        );
        assert_eq!(
            resolve_with(Some(" AUTO "), Some("ja"), Some("tchinese"), lc_all, lang),
            Locale::Ja
        );
        assert_eq!(
            resolve_with(Some("auto"), Some("auto"), Some("tchinese"), lc_all, lang),
            Locale::ZhTw
        );
        assert_eq!(
            resolve_with(None, Some("auto"), None, lc_all, lang),
            Locale::ZhCn
        );
        assert_eq!(resolve_with(None, None, None, Some(""), lang), Locale::Ja);
        assert_eq!(resolve_with(None, None, None, None, None), Locale::En);
    }

    #[test]
    fn translates_and_interpolates_literal_values() {
        assert_eq!(
            t(
                Locale::En,
                "core.remote.invalid_field",
                &[("k", "{field}"), ("field", "port")]
            ),
            "Invalid field: {field}"
        );
        assert_eq!(
            t(Locale::En, "core.remote.invalid_field", &[]),
            "Invalid field: {k}"
        );
        assert_eq!(
            t(Locale::En, "codes.summary.installed", &[]),
            "Patch installed"
        );
    }

    #[test]
    fn falls_back_to_english_then_simplified_chinese_then_key() {
        let dictionaries = [
            Dictionary::from([
                ("shared".into(), "cn".into()),
                ("cn-only".into(), "cn".into()),
            ]),
            Dictionary::new(),
            Dictionary::from([("shared".into(), "en".into())]),
            Dictionary::from([("shared".into(), "ja".into())]),
        ];
        assert_eq!(lookup(&dictionaries, Locale::Ja, "shared"), "ja");
        assert_eq!(lookup(&dictionaries, Locale::ZhTw, "shared"), "en");
        assert_eq!(lookup(&dictionaries, Locale::ZhTw, "cn-only"), "cn");
        assert_eq!(lookup(&dictionaries, Locale::ZhTw, "missing"), "missing");
    }
}
