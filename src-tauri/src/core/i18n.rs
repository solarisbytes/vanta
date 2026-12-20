//! Backend message catalogue.
//!
//! Mirrors the frontend (`src/i18n`): translations live in nested JSON locale
//! files (`src-tauri/locales/zh-CN.json` and `en-US.json`) and are looked up by
//! dotted keys, e.g. `t!("core.manager.coreNotRunning")`. Placeholders use the
//! same `{{name}}` syntax as i18next and are passed as named macro arguments.
//!
//! Missing keys fall back to `zh-CN`, then to the key itself, so a missing
//! translation never produces an empty message. The locale files are embedded
//! at compile time, so release builds stay self-contained.
//!
//! The active language mirrors the UI preference (`UiState::language`), which is
//! pushed here by the tray and by `CoreManager::new`.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

const ZH_CN_JSON: &str = include_str!("../../locales/zh-CN.json");
const EN_US_JSON: &str = include_str!("../../locales/en-US.json");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    ZhCn,
    EnUs,
}

impl Language {
    /// Resolves the stored preference (`zh-CN` / `en-US` / `system`) the same way
    /// `normalizeLanguage` in `src/i18n/index.ts` does: English locales map to
    /// en-US, everything else falls back to the default zh-CN locale.
    pub fn resolve(preference: &str) -> Self {
        let system_locale = if preference == "system" {
            tauri_plugin_os::locale()
        } else {
            None
        };
        Self::resolve_with_locale(preference, system_locale.as_deref())
    }

    pub fn resolve_with_locale(preference: &str, system_locale: Option<&str>) -> Self {
        match preference {
            "en-US" => Language::EnUs,
            "zh-CN" => Language::ZhCn,
            _ => match system_locale {
                Some(locale) if locale.to_ascii_lowercase().starts_with("en") => Language::EnUs,
                _ => Language::ZhCn,
            },
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Language::ZhCn => "zh-CN",
            Language::EnUs => "en-US",
        }
    }

    pub fn from_code(code: &str) -> Self {
        match code {
            "en-US" => Language::EnUs,
            _ => Language::ZhCn,
        }
    }

    /// Only used by the non-test `set_language` path (tests keep zh-CN fixed).
    #[cfg(not(test))]
    fn to_u8(self) -> u8 {
        match self {
            Language::ZhCn => 0,
            Language::EnUs => 1,
        }
    }

    fn from_u8(value: u8) -> Self {
        if value == 1 {
            Language::EnUs
        } else {
            Language::ZhCn
        }
    }
}

static CURRENT_LANGUAGE: AtomicU8 = AtomicU8::new(0);

thread_local! {
    /// Per-thread override, used by the root daemon whose worker threads serve
    /// requests that each carry their own language.
    static THREAD_LANGUAGE: Cell<Option<Language>> = const { Cell::new(None) };
}

pub fn set_language(language: Language) {
    // Tests assert on the zh-CN strings, so keep the process-wide language fixed
    // regardless of the developer machine's locale.
    #[cfg(test)]
    let _ = language;
    #[cfg(not(test))]
    CURRENT_LANGUAGE.store(language.to_u8(), Ordering::Relaxed);
}

pub fn language() -> Language {
    THREAD_LANGUAGE
        .with(|cell| cell.get())
        .unwrap_or_else(|| Language::from_u8(CURRENT_LANGUAGE.load(Ordering::Relaxed)))
}

/// Runs `f` with `language` applied to the current thread only, restoring the
/// previous override afterwards (including on panic).
pub fn with_language<T>(language: Language, f: impl FnOnce() -> T) -> T {
    struct Guard(Option<Language>);
    impl Drop for Guard {
        fn drop(&mut self) {
            let previous = self.0;
            THREAD_LANGUAGE.with(|cell| cell.set(previous));
        }
    }
    let previous = THREAD_LANGUAGE.with(|cell| cell.replace(Some(language)));
    let _guard = Guard(previous);
    f()
}

struct Catalog {
    zh_cn: HashMap<String, String>,
    en_us: HashMap<String, String>,
}

fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| Catalog {
        zh_cn: parse_locale("zh-CN", ZH_CN_JSON),
        en_us: parse_locale("en-US", EN_US_JSON),
    })
}

fn parse_locale(name: &str, json: &str) -> HashMap<String, String> {
    let value: serde_json::Value = match serde_json::from_str(json) {
        Ok(value) => value,
        Err(err) => {
            eprintln!("[vanta] failed to parse {name} locale JSON: {err}");
            return HashMap::new();
        }
    };
    let mut out = HashMap::new();
    flatten_locale(value, "", &mut out);
    out
}

fn flatten_locale(value: serde_json::Value, prefix: &str, out: &mut HashMap<String, String>) {
    match value {
        serde_json::Value::Object(map) => {
            for (key, child) in map {
                let path = if prefix.is_empty() {
                    key
                } else {
                    format!("{prefix}.{key}")
                };
                flatten_locale(child, &path, out);
            }
        }
        serde_json::Value::String(text) => {
            out.insert(prefix.to_string(), text);
        }
        _ => {}
    }
}

fn lookup(language: Language, key: &str) -> Option<&'static str> {
    let catalog = catalog();
    let primary = match language {
        Language::ZhCn => &catalog.zh_cn,
        Language::EnUs => &catalog.en_us,
    };
    primary
        .get(key)
        .or_else(|| catalog.zh_cn.get(key))
        .map(String::as_str)
}

/// Translates `key` into the active language and substitutes `{{name}}` placeholders.
/// Unknown keys and unbound placeholders are returned verbatim.
pub fn tr(key: &str, args: &[(&str, String)]) -> String {
    let template = lookup(language(), key).unwrap_or(key);
    interpolate(template, args)
}

fn interpolate(template: &str, args: &[(&str, String)]) -> String {
    if args.is_empty() {
        return template.to_string();
    }
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        let Some(end_offset) = rest[start + 2..].find("}}") else {
            break;
        };
        let end = start + 2 + end_offset;
        let name = &rest[start + 2..end];
        match args.iter().find(|(key, _)| *key == name) {
            Some((_, value)) => {
                out.push_str(&rest[..start]);
                out.push_str(value);
                rest = &rest[end + 2..];
            }
            None => {
                out.push_str(&rest[..=start]);
                rest = &rest[start + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Formats a localised message by dotted key, e.g.
/// `t!("core.manager.coreNotRunning")` or
/// `t!("core.storage.readFailed", arg0 = path, e = err)`.
#[macro_export]
macro_rules! t {
    ($key:expr $(, $name:ident = $value:expr)* $(,)?) => {{
        let args: &[(&str, ::std::string::String)] = &[
            $( (::std::stringify!($name), ::std::format!("{}", $value)) ),*
        ];
        $crate::i18n::tr($key, args)
    }};
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    #[test]
    fn resolves_preference_like_frontend() {
        assert_eq!(Language::resolve_with_locale("en-US", None), Language::EnUs);
        assert_eq!(Language::resolve_with_locale("zh-CN", None), Language::ZhCn);
        assert_eq!(
            Language::resolve_with_locale("system", Some("en-GB")),
            Language::EnUs
        );
        assert_eq!(
            Language::resolve_with_locale("system", Some("zh-Hans-CN")),
            Language::ZhCn
        );
        assert_eq!(
            Language::resolve_with_locale("system", None),
            Language::ZhCn
        );
    }

    #[test]
    fn language_codes_round_trip() {
        for language in [Language::ZhCn, Language::EnUs] {
            assert_eq!(Language::from_code(language.code()), language);
        }
        assert_eq!(Language::from_code("fr-FR"), Language::ZhCn);
    }

    #[test]
    fn with_language_overrides_only_the_current_thread() {
        assert_eq!(
            with_language(Language::EnUs, || t!("commands.enterDomainUrlOrIp")),
            "Enter a domain, URL, or IP"
        );
        // Restored to the process default once the scope exits.
        assert_eq!(t!("commands.enterDomainUrlOrIp"), "请输入域名、URL 或 IP");
    }

    #[test]
    fn interpolates_placeholders_and_keeps_unknown_ones() {
        let out = interpolate(
            "{{a}} and {{b}} and {{missing}}",
            &[("a", "1".into()), ("b", "2".into())],
        );
        assert_eq!(out, "1 and 2 and {{missing}}");
    }

    #[test]
    fn fallback_returns_key() {
        assert_eq!(lookup(Language::EnUs, "未收录的键"), None);
        assert_eq!(tr("未收录的键", &[]), "未收录的键");
    }

    #[test]
    fn catalog_translates_known_message() {
        assert_eq!(
            lookup(Language::EnUs, "commands.enterDomainUrlOrIp"),
            Some("Enter a domain, URL, or IP")
        );
    }

    /// Returns the sorted `{{name}}` placeholder names in `text`, or `None` if
    /// `text` has stray braces or an empty placeholder.
    fn placeholder_names(text: &str) -> Option<Vec<&str>> {
        let mut names = Vec::new();
        let mut rest = text;
        while let Some(start) = rest.find("{{") {
            if has_stray_brace(&rest[..start]) {
                return None;
            }
            let end = rest[start + 2..].find("}}")?;
            let name = &rest[start + 2..start + 2 + end];
            if name.is_empty() || has_stray_brace(name) {
                return None;
            }
            names.push(name);
            rest = &rest[start + 2 + end + 2..];
        }
        if has_stray_brace(rest) {
            return None;
        }
        names.sort_unstable();
        Some(names)
    }

    fn has_stray_brace(text: &str) -> bool {
        text.chars().any(|c| matches!(c, '{' | '}'))
    }

    /// Deserializes a locale file while rejecting duplicate object keys, which
    /// `serde_json::Value` would otherwise silently overwrite.
    struct UniqueKeys;

    impl<'de> serde::Deserialize<'de> for UniqueKeys {
        fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
        where
            D: serde::Deserializer<'de>,
        {
            struct Visitor;
            impl<'de> serde::de::Visitor<'de> for Visitor {
                type Value = UniqueKeys;

                fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                    formatter.write_str("a locale JSON object or string")
                }

                fn visit_str<E: serde::de::Error>(self, _: &str) -> Result<Self::Value, E> {
                    Ok(UniqueKeys)
                }

                fn visit_map<A: serde::de::MapAccess<'de>>(
                    self,
                    mut map: A,
                ) -> Result<Self::Value, A::Error> {
                    let mut seen = std::collections::HashSet::new();
                    while let Some(key) = map.next_key::<String>()? {
                        if !seen.insert(key.clone()) {
                            return Err(serde::de::Error::custom(format!(
                                "duplicate locale key: {key}"
                            )));
                        }
                        let _: UniqueKeys = map.next_value()?;
                    }
                    Ok(UniqueKeys)
                }
            }
            deserializer.deserialize_any(Visitor)
        }
    }

    #[test]
    fn locale_files_are_valid_json_without_duplicate_keys() {
        for (name, json) in [("zh-CN", ZH_CN_JSON), ("en-US", EN_US_JSON)] {
            serde_json::from_str::<UniqueKeys>(json)
                .unwrap_or_else(|err| panic!("invalid {name} locale JSON: {err}"));
        }
    }

    #[test]
    fn locale_files_share_keys_and_placeholders() {
        let catalog = catalog();
        for (key, translated) in &catalog.en_us {
            let zh = catalog
                .zh_cn
                .get(key)
                .unwrap_or_else(|| panic!("zh-CN is missing {key}"));
            assert!(!translated.is_empty(), "empty en-US translation for {key}");
            assert!(!zh.is_empty(), "empty zh-CN translation for {key}");
            let zh_placeholders = placeholder_names(zh)
                .unwrap_or_else(|| panic!("malformed zh-CN placeholder in {key}: {zh}"));
            let en_placeholders = placeholder_names(translated)
                .unwrap_or_else(|| panic!("malformed en-US placeholder in {key}: {translated}"));
            assert_eq!(
                zh_placeholders, en_placeholders,
                "placeholder mismatch for {key}"
            );
        }
        for key in catalog.zh_cn.keys() {
            assert!(catalog.en_us.contains_key(key), "en-US is missing {key}");
        }
    }

    fn collect_rust_files(dir: &Path, files: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read source directory") {
            let entry = entry.expect("read source entry");
            let path = entry.path();
            if path.is_dir() {
                collect_rust_files(&path, files);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                files.push(path);
            }
        }
    }

    /// Splits a `t!` invocation starting at its opening parenthesis into its
    /// top-level arguments, or returns `None` if the parentheses are unbalanced.
    fn t_call_arguments(source: &str, open_paren: usize) -> Option<Vec<&str>> {
        let bytes = source.as_bytes();
        let mut args = Vec::new();
        let mut depth = 0i32;
        let mut in_string = false;
        let mut start = open_paren + 1;
        let mut index = start;
        while index < bytes.len() {
            let byte = bytes[index];
            if in_string {
                if byte == b'\\' {
                    index += 2;
                    continue;
                }
                if byte == b'"' {
                    in_string = false;
                }
            } else {
                match byte {
                    b'"' => in_string = true,
                    b'(' | b'[' | b'{' => depth += 1,
                    b',' if depth == 0 => {
                        args.push(&source[start..index]);
                        start = index + 1;
                    }
                    b')' if depth == 0 => {
                        args.push(&source[start..index]);
                        return Some(args);
                    }
                    b')' | b']' | b'}' => depth -= 1,
                    _ => {}
                }
            }
            index += 1;
        }
        None
    }

    /// Collects the sorted named arguments of the `t!` call whose opening
    /// parenthesis is at `open_paren`.
    fn t_call_named_args(source: &str, open_paren: usize) -> Option<Vec<String>> {
        let mut args: Vec<String> = t_call_arguments(source, open_paren)?
            .into_iter()
            .skip(1)
            .filter_map(|segment| {
                segment
                    .split_once('=')
                    .map(|(name, _)| name.trim().to_string())
            })
            .collect();
        args.sort_unstable();
        Some(args)
    }

    #[test]
    fn source_message_keys_exist_in_locales() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        collect_rust_files(&root, &mut files);
        let pattern = regex::Regex::new(r#"\bt!\s*\(\s*"([^"]*)""#).expect("valid regex");
        let catalog = catalog();
        let mut used = std::collections::HashSet::new();
        for file in files {
            let source = std::fs::read_to_string(&file).expect("read source file");
            for captures in pattern.captures_iter(&source) {
                let key = captures.get(1).expect("capture").as_str();
                let matched = captures.get(0).expect("full match");
                let open_paren = matched.start()
                    + matched
                        .as_str()
                        .find('(')
                        .expect("t! invocation has an opening parenthesis");
                let zh = catalog
                    .zh_cn
                    .get(key)
                    .unwrap_or_else(|| panic!("unknown message key {key} in {}", file.display()));
                assert!(
                    catalog.en_us.contains_key(key),
                    "message key {key} missing from en-US in {}",
                    file.display()
                );
                let expected = placeholder_names(zh)
                    .unwrap_or_else(|| panic!("malformed zh-CN placeholder in {key}: {zh}"));
                let args = t_call_named_args(&source, open_paren).unwrap_or_else(|| {
                    panic!("unbalanced t! call for {key} in {}", file.display())
                });
                assert_eq!(
                    args,
                    expected,
                    "t! arguments do not match placeholders for {key} in {}",
                    file.display()
                );
                used.insert(key.to_string());
            }
        }
        let unused: Vec<&String> = catalog
            .zh_cn
            .keys()
            .filter(|key| !used.contains(*key))
            .collect();
        assert!(unused.is_empty(), "unused locale keys: {unused:?}");
    }
}
