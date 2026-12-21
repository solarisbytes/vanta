//! Unified import inspection pipeline and single-slot `clash://` deep-link queue.

use crate::core::models::{ImportKind, ImportPreview, PendingDeepLink};
use crate::core::node_parser;
use crate::core::profile_store::{validate_remote_url, MAX_PROFILE_BYTES};
use crate::t;
use serde_yaml_ng::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

const MAX_DEEP_LINK_NAME_LEN: usize = 128;

pub enum ImportSource {
    Text(String),
    Path(PathBuf),
}

type Inspection = (ImportPreview, Option<String>);

fn invalid_inspection(error: String) -> Inspection {
    (invalid_preview(error), None)
}

/// Single-slot queue for incoming `clash://` deep links.
///
/// The frontend pulls via `take_pending_deep_link` both on mount and whenever
/// the payload-less `deep-link-import` event fires, so cold start and warm
/// invocation share one path and duplicates naturally coalesce.
#[derive(Default)]
pub struct PendingDeepLinkSlot(Mutex<Option<PendingDeepLink>>);

impl PendingDeepLinkSlot {
    pub fn set(&self, item: PendingDeepLink) {
        let mut guard = self.0.lock().unwrap_or_else(|err| err.into_inner());
        *guard = Some(item);
    }

    pub fn take(&self) -> Option<PendingDeepLink> {
        let mut guard = self.0.lock().unwrap_or_else(|err| err.into_inner());
        guard.take()
    }

    pub fn has_pending(&self) -> bool {
        let guard = self.0.lock().unwrap_or_else(|err| err.into_inner());
        guard.is_some()
    }
}

const MAX_PENDING_NODE_IMPORTS: usize = 4;

/// Bounded one-shot cache for parsed node-list inputs. The raw text (which contains
/// node credentials) stays in Rust and is only referenced by an opaque token returned
/// in the import preview, so the Webview never needs to hold or echo node secrets.
#[derive(Default)]
pub struct PendingNodeImportSlot(Mutex<std::collections::HashMap<String, String>>);

impl PendingNodeImportSlot {
    pub fn set(&self, token: String, input: String) {
        let mut guard = self.0.lock().unwrap_or_else(|err| err.into_inner());
        if guard.len() >= MAX_PENDING_NODE_IMPORTS && !guard.contains_key(&token) {
            guard.clear();
        }
        guard.insert(token, input);
    }

    pub fn take(&self, token: &str) -> Option<String> {
        let mut guard = self.0.lock().unwrap_or_else(|err| err.into_inner());
        guard.remove(token)
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.0.lock().unwrap_or_else(|err| err.into_inner()).len()
    }
}

/// Return `scheme://host[:port]` without credentials, path tokens, or query parameters.
pub fn redact_remote_url_summary(raw: &str) -> String {
    let Ok(parsed) = url::Url::parse(raw.trim()) else {
        return "***".to_string();
    };
    let Some(host) = parsed.host_str() else {
        return format!("{}://***", parsed.scheme());
    };
    match parsed.port() {
        Some(port) => format!("{}://{host}:{port}", parsed.scheme()),
        None => format!("{}://{host}", parsed.scheme()),
    }
}

fn host_from_url(raw: &str) -> Option<String> {
    url::Url::parse(raw.trim())
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_string))
}

fn clean_display_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let truncated: String = trimmed.chars().take(MAX_DEEP_LINK_NAME_LEN).collect();
    Some(truncated)
}

/// Parse `clash://install-config?url=<encoded>&name=<optional>`.
pub fn parse_clash_deep_link(raw: &str) -> Result<(String, Option<String>), String> {
    let parsed = url::Url::parse(raw.trim()).map_err(|_| t!("core.import.invalidDeepLink"))?;
    if !parsed.scheme().eq_ignore_ascii_case("clash") {
        return Err(t!("core.import.invalidDeepLink"));
    }
    let host_ok = parsed
        .host_str()
        .is_some_and(|host| host.eq_ignore_ascii_case("install-config"));
    let path_ok = parsed
        .path()
        .trim_end_matches('/')
        .eq_ignore_ascii_case("/install-config");
    if !host_ok && !path_ok {
        return Err(t!("core.import.unsupportedDeepLinkAction"));
    }

    let mut target_url: Option<String> = None;
    let mut name: Option<String> = None;
    for (key, value) in parsed.query_pairs() {
        match key.as_ref() {
            "url" if target_url.is_none() => {
                let candidate = value.trim();
                if !candidate.is_empty() {
                    target_url = Some(candidate.to_string());
                }
            }
            "name" if name.is_none() => {
                name = clean_display_name(&value);
            }
            _ => {}
        }
    }

    let target_url = target_url.ok_or_else(|| t!("core.import.deepLinkMissingUrl"))?;
    validate_remote_url(&target_url)?;
    Ok((target_url, name))
}

pub fn build_pending_deep_link(raw: &str) -> Result<PendingDeepLink, String> {
    let (url, name) = parse_clash_deep_link(raw)?;
    let source_label = redact_remote_url_summary(&url);
    Ok(PendingDeepLink {
        url,
        name,
        source_label,
    })
}

fn invalid_preview(error: String) -> ImportPreview {
    ImportPreview {
        kind: ImportKind::Invalid,
        source_label: None,
        remote_url: None,
        suggested_name: None,
        yaml_content: None,
        import_token: None,
        node_count: 0,
        group_count: 0,
        rule_count: 0,
        protocol_counts: BTreeMap::new(),
        error: Some(error),
    }
}

fn try_parse_clash_yaml(text: &str) -> Option<ImportPreview> {
    let root = serde_yaml_ng::from_str::<Value>(text).ok()?;
    let map = root.as_mapping()?;
    let has_clash_section = [
        "proxies",
        "proxy-groups",
        "rules",
        "proxy-providers",
        "rule-providers",
    ]
    .iter()
    .any(|key| map.contains_key(Value::from(*key)));
    if !has_clash_section {
        return None;
    }

    let mut protocol_counts: BTreeMap<String, usize> = BTreeMap::new();
    let node_count = map
        .get(Value::from("proxies"))
        .and_then(Value::as_sequence)
        .map(|items| {
            for item in items {
                let kind = item
                    .as_mapping()
                    .and_then(|entry| entry.get(Value::from("type")))
                    .and_then(Value::as_str)
                    .map(|s| s.trim().to_ascii_lowercase())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "unknown".to_string());
                *protocol_counts.entry(kind).or_insert(0) += 1;
            }
            items.len()
        })
        .unwrap_or(0);
    let group_count = map
        .get(Value::from("proxy-groups"))
        .and_then(Value::as_sequence)
        .map(Vec::len)
        .unwrap_or(0);
    let rule_count = map
        .get(Value::from("rules"))
        .and_then(Value::as_sequence)
        .map(Vec::len)
        .unwrap_or(0);

    Some(ImportPreview {
        kind: ImportKind::ClashYaml,
        source_label: None,
        remote_url: None,
        suggested_name: None,
        yaml_content: Some(text.to_string()),
        import_token: None,
        node_count,
        group_count,
        rule_count,
        protocol_counts,
        error: None,
    })
}

fn try_parse_node_input(text: &str) -> Option<Inspection> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let looks_like_nodes = trimmed
        .lines()
        .any(|line| node_parser::node_uri_scheme(line).is_some());
    let looks_like_b64 = !looks_like_nodes && {
        let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
        compact.len() >= 8
            && base64::Engine::decode(&base64::engine::general_purpose::STANDARD, &compact)
                .or_else(|_| {
                    base64::Engine::decode(
                        &base64::engine::general_purpose::STANDARD_NO_PAD,
                        &compact,
                    )
                })
                .or_else(|_| {
                    base64::Engine::decode(&base64::engine::general_purpose::URL_SAFE, &compact)
                })
                .or_else(|_| {
                    base64::Engine::decode(
                        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
                        &compact,
                    )
                })
                .ok()
                .and_then(|bytes| String::from_utf8(bytes).ok())
                .is_some_and(|decoded| {
                    decoded
                        .lines()
                        .any(|line| node_parser::node_uri_scheme(line).is_some())
                })
    };
    if !looks_like_nodes && !looks_like_b64 {
        return None;
    }

    match node_parser::parse_node_list(trimmed) {
        Ok(batch) => {
            let token = uuid::Uuid::new_v4().simple().to_string();
            Some((
                ImportPreview {
                    kind: ImportKind::NodeList,
                    source_label: None,
                    remote_url: None,
                    suggested_name: batch.first_name,
                    yaml_content: None,
                    import_token: Some(token),
                    node_count: batch.proxies.len(),
                    group_count: 1,
                    rule_count: 1,
                    protocol_counts: batch.protocol_counts,
                    error: None,
                },
                Some(trimmed.to_string()),
            ))
        }
        Err(err) => Some((invalid_preview(err), None)),
    }
}

fn inspect_text(raw: &str, file_stem: Option<String>) -> Inspection {
    if raw.len() > MAX_PROFILE_BYTES {
        return invalid_inspection(t!(
            "core.profile.profileTooLarge",
            max = MAX_PROFILE_BYTES / (1024 * 1024)
        ));
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return invalid_inspection(t!("core.import.emptyInput"));
    }

    let single_line = !trimmed.contains(['\n', '\r']);
    if single_line {
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("clash://") {
            return match parse_clash_deep_link(trimmed) {
                Ok((url, name)) => (
                    ImportPreview {
                        kind: ImportKind::RemoteUrl,
                        source_label: Some(redact_remote_url_summary(&url)),
                        suggested_name: name.or_else(|| host_from_url(&url)),
                        remote_url: Some(url),
                        yaml_content: None,
                        import_token: None,
                        node_count: 0,
                        group_count: 0,
                        rule_count: 0,
                        protocol_counts: BTreeMap::new(),
                        error: None,
                    },
                    None,
                ),
                Err(err) => invalid_inspection(err),
            };
        }
        if lower.starts_with("http://") || lower.starts_with("https://") {
            return match validate_remote_url(trimmed) {
                Ok(()) => (
                    ImportPreview {
                        kind: ImportKind::RemoteUrl,
                        source_label: Some(redact_remote_url_summary(trimmed)),
                        suggested_name: host_from_url(trimmed),
                        remote_url: Some(trimmed.to_string()),
                        yaml_content: None,
                        import_token: None,
                        node_count: 0,
                        group_count: 0,
                        rule_count: 0,
                        protocol_counts: BTreeMap::new(),
                        error: None,
                    },
                    None,
                ),
                Err(err) => invalid_inspection(err),
            };
        }
    }

    // Detection order is fixed: YAML -> Base64 node list / raw URI lines.
    if let Some(mut preview) = try_parse_clash_yaml(trimmed) {
        preview.suggested_name = file_stem;
        return (preview, None);
    }
    if let Some((mut preview, pending_raw)) = try_parse_node_input(trimmed) {
        if file_stem.is_some() {
            preview.suggested_name = file_stem;
        }
        return (preview, pending_raw);
    }

    invalid_inspection(t!("core.import.unrecognizedInput"))
}

pub fn inspect_import_source_with_pending(source: ImportSource) -> Inspection {
    match source {
        ImportSource::Text(text) => inspect_text(&text, None),
        ImportSource::Path(path) => {
            // Use `symlink_metadata` so a symlink cannot be used to make the
            // webview read a file outside the user's explicit selection.
            let metadata = match fs::symlink_metadata(&path) {
                Ok(meta) => meta,
                Err(err) => {
                    return invalid_inspection(t!("core.import.readFileFailed", e = err));
                }
            };
            if !metadata.is_file() {
                return invalid_inspection(t!("core.import.notRegularFile"));
            }
            let allowed_extension = matches!(
                path.extension()
                    .and_then(|ext| ext.to_str())
                    .map(str::to_ascii_lowercase)
                    .as_deref(),
                Some("yaml" | "yml" | "txt")
            );
            if !allowed_extension {
                return invalid_inspection(t!("core.import.unsupportedFileType"));
            }
            if metadata.len() > MAX_PROFILE_BYTES as u64 {
                return invalid_inspection(t!(
                    "core.profile.profileTooLarge",
                    max = MAX_PROFILE_BYTES / (1024 * 1024)
                ));
            }
            let content = match fs::read_to_string(&path) {
                Ok(text) => text,
                Err(err) => {
                    return invalid_inspection(t!("core.import.readFileFailed", e = err));
                }
            };
            let file_stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(clean_display_name);
            let (mut preview, pending_raw) = inspect_text(&content, file_stem);
            preview.source_label = preview.source_label.or_else(|| {
                path.file_name()
                    .and_then(|s| s.to_str())
                    .map(str::to_string)
            });
            (preview, pending_raw)
        }
    }
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn inspect_import_source(source: ImportSource) -> ImportPreview {
    inspect_import_source_with_pending(source).0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_clash_deep_link_and_rejects_invalid_schemes() {
        let (url, name) = parse_clash_deep_link(
            "clash://install-config?url=https%3A%2F%2Fexample.com%2Fsub%3Ftoken%3Dsecret&name=My%20Profile",
        )
        .unwrap();
        assert_eq!(url, "https://example.com/sub?token=secret");
        assert_eq!(name.as_deref(), Some("My Profile"));

        assert!(
            parse_clash_deep_link("clash://install-config?url=file%3A%2F%2F%2Fetc%2Fpasswd")
                .is_err()
        );
        assert!(parse_clash_deep_link("clash://other-action?url=https://example.com").is_err());
        assert!(parse_clash_deep_link("https://example.com/sub").is_err());
        assert!(parse_clash_deep_link("clash://install-config").is_err());
    }

    #[test]
    fn redacts_tokens_and_credentials_from_url_summary() {
        let redacted = redact_remote_url_summary(
            "https://user:pass@sub.example.com:8443/api/v1/secret-path?token=supersecret",
        );
        assert_eq!(redacted, "https://sub.example.com:8443");
        assert!(!redacted.contains("secret"));
        assert!(!redacted.contains("pass"));
    }

    #[test]
    fn detects_yaml_before_base64_and_uri_lines() {
        let yaml = r#"
proxies:
  - name: "HK 01"
    type: ss
    server: 1.2.3.4
    port: 443
    password: secret-password
  - name: "US 01"
    type: vless
    server: 5.6.7.8
    port: 443
proxy-groups:
  - name: "PROXY"
    type: select
    proxies: ["HK 01", "US 01"]
rules:
  - MATCH,PROXY
"#;
        let preview = inspect_import_source(ImportSource::Text(yaml.to_string()));
        assert_eq!(preview.kind, ImportKind::ClashYaml);
        assert_eq!(preview.node_count, 2);
        assert_eq!(preview.group_count, 1);
        assert_eq!(preview.rule_count, 1);
        assert_eq!(preview.protocol_counts.get("ss"), Some(&1));
        assert_eq!(preview.protocol_counts.get("vless"), Some(&1));

        let uri_list = "ss://YWVzLTEyOC1nY206cGFzcw==@1.2.3.4:443#HK\nvless://11111111-1111-1111-1111-111111111111@5.6.7.8:443#US";
        let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, uri_list);
        let b64_preview = inspect_import_source(ImportSource::Text(b64));
        assert_eq!(b64_preview.kind, ImportKind::NodeList);
        assert_eq!(b64_preview.node_count, 2);
        assert!(b64_preview.error.is_none());
        assert_eq!(b64_preview.protocol_counts.get("ss"), Some(&1));
        assert_eq!(b64_preview.protocol_counts.get("vless"), Some(&1));

        let raw_preview = inspect_import_source(ImportSource::Text(uri_list.to_string()));
        assert_eq!(raw_preview.kind, ImportKind::NodeList);
        assert_eq!(raw_preview.node_count, 2);
        assert!(raw_preview.error.is_none());
        assert!(raw_preview.yaml_content.is_none());
        assert!(raw_preview.import_token.is_some());

        let (_, pending) =
            inspect_import_source_with_pending(ImportSource::Text(uri_list.to_string()));
        assert_eq!(pending.as_deref(), Some(uri_list));
    }

    #[test]
    fn inspects_file_and_enforces_extension_and_size_limits() {
        let path = std::env::temp_dir().join(format!(
            "vanta-import-preview-{}.yaml",
            uuid::Uuid::new_v4().simple()
        ));
        fs::write(&path, "rules:\n  - MATCH,DIRECT\n").unwrap();
        let preview = inspect_import_source(ImportSource::Path(path.clone()));
        assert_eq!(preview.kind, ImportKind::ClashYaml);
        assert_eq!(preview.rule_count, 1);
        assert!(preview.suggested_name.is_some());
        let _ = fs::remove_file(&path);

        let wrong_ext = std::env::temp_dir().join(format!(
            "vanta-import-preview-{}.json",
            uuid::Uuid::new_v4().simple()
        ));
        fs::write(&wrong_ext, "rules:\n  - MATCH,DIRECT\n").unwrap();
        let preview = inspect_import_source(ImportSource::Path(wrong_ext.clone()));
        assert_eq!(preview.kind, ImportKind::Invalid);
        assert!(preview.error.is_some());
        let _ = fs::remove_file(&wrong_ext);

        let oversize = std::env::temp_dir().join(format!(
            "vanta-import-preview-{}.yaml",
            uuid::Uuid::new_v4().simple()
        ));
        let file = fs::File::create(&oversize).unwrap();
        file.set_len(MAX_PROFILE_BYTES as u64 + 1).unwrap();
        drop(file);
        let preview = inspect_import_source(ImportSource::Path(oversize.clone()));
        assert_eq!(preview.kind, ImportKind::Invalid);
        assert!(preview.error.is_some());
        let _ = fs::remove_file(&oversize);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_import_files() {
        use std::os::unix::fs::symlink;

        let target = std::env::temp_dir().join(format!(
            "vanta-import-target-{}.yaml",
            uuid::Uuid::new_v4().simple()
        ));
        fs::write(&target, "rules:\n  - MATCH,DIRECT\n").unwrap();
        let link = std::env::temp_dir().join(format!(
            "vanta-import-link-{}.yaml",
            uuid::Uuid::new_v4().simple()
        ));
        symlink(&target, &link).unwrap();
        let preview = inspect_import_source(ImportSource::Path(link.clone()));
        assert_eq!(preview.kind, ImportKind::Invalid);
        assert!(preview.error.is_some());
        let _ = fs::remove_file(&link);
        let _ = fs::remove_file(&target);
    }

    #[test]
    fn pending_deep_link_slot_is_single_use() {
        let slot = PendingDeepLinkSlot::default();
        assert!(slot.take().is_none());
        let item = build_pending_deep_link(
            "clash://install-config?url=https%3A%2F%2Fexample.com%2Fsub&name=Test",
        )
        .unwrap();
        slot.set(item.clone());
        assert_eq!(slot.take(), Some(item));
        assert!(slot.take().is_none());
    }

    #[test]
    fn pending_node_import_slot_is_one_shot_and_bounded() {
        let slot = PendingNodeImportSlot::default();
        for index in 0..MAX_PENDING_NODE_IMPORTS {
            slot.set(format!("token-{index}"), format!("input-{index}"));
        }
        assert_eq!(slot.len(), MAX_PENDING_NODE_IMPORTS);
        assert_eq!(slot.take("token-0").as_deref(), Some("input-0"));
        assert!(slot.take("token-0").is_none());

        slot.set("token-new".to_string(), "input-new".to_string());
        let guard = slot.0.lock().unwrap();
        assert!(guard.len() <= MAX_PENDING_NODE_IMPORTS);
        assert!(guard.contains_key("token-new"));
    }
}
