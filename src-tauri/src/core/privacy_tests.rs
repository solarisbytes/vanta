use regex::Regex;
use std::collections::BTreeSet;
use std::fs;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("src-tauri has a repository parent")
        .to_path_buf()
}

fn collect_files(dir: &Path, extensions: &[&str], out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_files(&path, extensions, out);
        } else if let Some(name) = path.file_name().and_then(|name| name.to_str()) {
            if extensions.iter().any(|extension| name.ends_with(extension)) {
                out.push(path);
            }
        }
    }
}

fn skip_raw_string(bytes: &[u8], mut index: usize, hashes: usize) -> usize {
    while index < bytes.len() {
        if bytes[index] == b'"' {
            let mut end = index + 1;
            let mut matched = 0usize;
            while end < bytes.len() && bytes[end] == b'#' && matched < hashes {
                matched += 1;
                end += 1;
            }
            if matched == hashes {
                return end;
            }
        }
        index += 1;
    }
    bytes.len()
}

fn matching_brace(source: &str, open: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let mut depth = 0usize;
    let mut index = open;
    while index < bytes.len() {
        match bytes[index] {
            b'/' if index + 1 < bytes.len() && bytes[index + 1] == b'/' => {
                index += 2;
                while index < bytes.len() && bytes[index] != b'\n' {
                    index += 1;
                }
            }
            b'/' if index + 1 < bytes.len() && bytes[index + 1] == b'*' => {
                index += 2;
                let mut block_depth = 1usize;
                while index + 1 < bytes.len() && block_depth > 0 {
                    if bytes[index] == b'/' && bytes[index + 1] == b'*' {
                        block_depth += 1;
                        index += 2;
                    } else if bytes[index] == b'*' && bytes[index + 1] == b'/' {
                        block_depth -= 1;
                        index += 2;
                    } else {
                        index += 1;
                    }
                }
            }
            b'r' if index + 1 < bytes.len()
                && (bytes[index + 1] == b'"' || bytes[index + 1] == b'#') =>
            {
                let mut probe = index + 1;
                let mut hashes = 0usize;
                while probe < bytes.len() && bytes[probe] == b'#' {
                    hashes += 1;
                    probe += 1;
                }
                if probe < bytes.len() && bytes[probe] == b'"' {
                    index = skip_raw_string(bytes, probe + 1, hashes);
                } else {
                    index += 1;
                }
            }
            b'"' => {
                index += 1;
                while index < bytes.len() {
                    if bytes[index] == b'\\' {
                        index += 2;
                    } else if bytes[index] == b'"' {
                        index += 1;
                        break;
                    } else {
                        index += 1;
                    }
                }
            }
            b'\'' => {
                if index + 1 < bytes.len() && bytes[index + 1] == b'\\' {
                    if let Some(relative) = source[index + 2..].find('\'') {
                        if relative <= 10 {
                            index = index + 2 + relative + 1;
                            continue;
                        }
                    }
                } else if index + 2 < bytes.len() && bytes[index + 2] == b'\'' {
                    index += 3;
                    continue;
                }
                index += 1;
            }
            b'{' => {
                depth += 1;
                index += 1;
            }
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(index);
                }
                index += 1;
            }
            _ => index += 1,
        }
    }
    None
}

fn strip_test_mods(source: &str) -> String {
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0usize;
    while let Some(found) = source[cursor..].find("#[cfg(test)]") {
        let attr_start = cursor + found;
        let after_attr = attr_start + "#[cfg(test)]".len();
        let bytes = source.as_bytes();
        let mut index = after_attr;
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        let rest = &source[index..];
        if rest.starts_with("mod")
            && rest[3..]
                .chars()
                .next()
                .is_some_and(|ch| ch.is_whitespace())
        {
            let mut probe = index + 3;
            while probe < bytes.len() && bytes[probe].is_ascii_whitespace() {
                probe += 1;
            }
            while probe < bytes.len()
                && (bytes[probe].is_ascii_alphanumeric() || bytes[probe] == b'_')
            {
                probe += 1;
            }
            while probe < bytes.len() && bytes[probe].is_ascii_whitespace() {
                probe += 1;
            }
            if probe < bytes.len() && bytes[probe] == b'{' {
                output.push_str(&source[cursor..attr_start]);
                if let Some(end) = matching_brace(source, probe) {
                    cursor = end + 1;
                    continue;
                }
            }
        }
        output.push_str(&source[cursor..after_attr]);
        cursor = after_attr;
    }
    output.push_str(&source[cursor..]);
    output
}

fn extract_hosts(line: &str) -> Vec<String> {
    let lower = line.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut hosts = Vec::new();
    let mut search = 0usize;
    while let Some(found) = lower[search..].find("http") {
        let start = search + found;
        let rest = &lower[start..];
        let skip = if rest.starts_with("https://") {
            Some(8)
        } else if rest.starts_with("http://") {
            Some(7)
        } else {
            None
        };
        if let Some(skip) = skip {
            let mut end = start + skip;
            while end < bytes.len() {
                let byte = bytes[end];
                if byte.is_ascii_alphanumeric()
                    || matches!(byte, b'.' | b'-' | b'_' | b':' | b'{' | b'}' | b'[' | b']')
                {
                    end += 1;
                } else {
                    break;
                }
            }
            let raw = &lower[start + skip..end];
            if !raw.is_empty() {
                hosts.push(raw.to_string());
            }
            search = end.max(start + skip);
        } else {
            search = start + 4;
        }
    }
    hosts
}

fn base_host(raw: &str) -> String {
    let trimmed = raw.trim_end_matches('.');
    if let Some((host, port)) = trimmed.rsplit_once(':') {
        if !host.is_empty() && port.chars().all(|ch| ch.is_ascii_digit()) {
            return host.to_string();
        }
    }
    trimmed.to_string()
}

fn is_ignored_host(host: &str) -> bool {
    host.is_empty()
        || host.starts_with("127.0.0.1")
        || host == "localhost"
        || host.starts_with("localhost:")
        || host.starts_with("localhost{")
        || host == "::1"
        || host.starts_with("[::1]")
        || host == "example.com"
        || host.ends_with(".example.com")
        || host == "vanta.invalid"
        || host.ends_with(".vanta.invalid")
        || host == "www.apple.com"
        || host.starts_with("[{")
        || (host.starts_with('{') && !host.contains('.'))
}

fn normalize_placeholders(text: &str) -> String {
    text.chars()
        .map(|ch| match ch {
            '{' => '<',
            '}' => '>',
            other => other,
        })
        .collect()
}

fn host_disclosed(host: &str, policy_lower: &str) -> bool {
    let host = normalize_placeholders(host);
    let policy = normalize_placeholders(policy_lower);
    if policy.contains(&host) {
        return true;
    }
    let Some((first_label, rest)) = host.split_once('.') else {
        return false;
    };
    first_label.contains('<')
        && first_label.contains('>')
        && !rest.contains('<')
        && !rest.contains('>')
        && rest.contains('.')
        && policy.contains(rest)
}

fn is_external_ipv4(ip: Ipv4Addr) -> bool {
    if ip.is_unspecified()
        || ip.is_broadcast()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_documentation()
    {
        return false;
    }
    let octets = ip.octets();
    !(octets[0] == 198 && (octets[1] == 18 || octets[1] == 19))
}

fn extract_public_ips(line: &str) -> Vec<String> {
    let bytes = line.as_bytes();
    let mut ips = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if !bytes[index].is_ascii_digit() {
            index += 1;
            continue;
        }
        let start = index;
        if start > 0 {
            let previous = bytes[start - 1];
            if previous.is_ascii_alphanumeric() || previous == b'.' || previous == b'_' {
                while index < bytes.len() && (bytes[index].is_ascii_digit() || bytes[index] == b'.')
                {
                    index += 1;
                }
                continue;
            }
        }
        let mut end = index;
        while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') {
            end += 1;
        }
        if end < bytes.len() {
            let next = bytes[end];
            if next.is_ascii_alphanumeric() || next == b'_' {
                index = end + 1;
                continue;
            }
        }
        let candidate = &line[start..end];
        if candidate.matches('.').count() == 3 {
            if let Ok(ip) = candidate.parse::<Ipv4Addr>() {
                if is_external_ipv4(ip) {
                    ips.push(ip.to_string());
                }
            }
        }
        index = end.max(index + 1);
    }
    ips
}

fn extract_config_endpoint_hosts(config: &serde_json::Value) -> Vec<String> {
    let mut hosts = Vec::new();
    let Some(endpoints) = config["plugins"]["updater"]["endpoints"].as_array() else {
        return hosts;
    };
    for endpoint in endpoints {
        let Some(url) = endpoint.as_str() else {
            continue;
        };
        for raw in extract_hosts(url) {
            let host = base_host(&raw);
            if !is_ignored_host(&host) {
                hosts.push(host);
            }
        }
    }
    hosts
}

fn find_frontend_network_apis(source: &str) -> Vec<String> {
    let patterns = [
        (r"\bfetch\s*\(", "fetch("),
        (r"\bXMLHttpRequest\b", "XMLHttpRequest"),
        (r"\bWebSocket\b", "WebSocket"),
        (r"\bsendBeacon\b", "sendBeacon"),
        (r"\bEventSource\b", "EventSource"),
    ];
    let mut found = Vec::new();
    for (pattern, label) in patterns {
        if Regex::new(pattern)
            .expect("valid frontend network pattern")
            .is_match(source)
        {
            found.push(label.to_string());
        }
    }
    found
}

fn connect_src_tokens(csp: &str) -> BTreeSet<String> {
    let mut tokens = BTreeSet::new();
    for directive in csp.split(';') {
        let mut parts = directive.split_whitespace();
        if let Some(name) = parts.next() {
            if name.eq_ignore_ascii_case("connect-src") {
                for token in parts {
                    tokens.insert(token.to_ascii_lowercase());
                }
            }
        }
    }
    tokens
}

#[test]
fn privacy_policy_discloses_all_production_external_hosts() {
    let root = repo_root();
    let policy = fs::read_to_string(root.join("PRIVACY.md")).expect("PRIVACY.md exists");
    let policy_lower = policy.to_ascii_lowercase();
    let mut rust_files = Vec::new();
    collect_files(&root.join("src-tauri/src"), &[".rs"], &mut rust_files);
    let mut missing = BTreeSet::new();
    for path in rust_files {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        if name.ends_with("tests.rs") || name.ends_with("_tests.rs") {
            continue;
        }
        let source = fs::read_to_string(&path).expect("read rust source");
        let stripped = strip_test_mods(&source);
        for line in stripped.lines() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            for raw in extract_hosts(line) {
                let host = base_host(&raw);
                if is_ignored_host(&host) {
                    continue;
                }
                if !host_disclosed(&host, &policy_lower) {
                    missing.insert(host);
                }
            }
            for ip in extract_public_ips(line) {
                if !host_disclosed(&ip, &policy_lower) {
                    missing.insert(ip);
                }
            }
        }
    }
    let config: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(root.join("src-tauri/tauri.conf.json")).expect("tauri config"),
    )
    .expect("valid tauri config json");
    for host in extract_config_endpoint_hosts(&config) {
        if !host_disclosed(&host, &policy_lower) {
            missing.insert(host);
        }
    }
    assert!(
        missing.is_empty(),
        "PRIVACY.md does not disclose production external hosts: {:?}",
        missing
    );
}

#[test]
fn webview_csp_cannot_connect_to_external_hosts() {
    let config: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo_root().join("src-tauri/tauri.conf.json")).expect("tauri config"),
    )
    .expect("valid tauri config json");
    let csp = config["app"]["security"]["csp"]
        .as_str()
        .expect("production csp string");
    let dev_csp = config["app"]["security"]["devCsp"]
        .as_str()
        .expect("dev csp string");
    let prod_tokens = connect_src_tokens(csp);
    let dev_tokens = connect_src_tokens(dev_csp);
    let allowed_prod: BTreeSet<String> = ["'self'", "ipc:", "http://ipc.localhost"]
        .into_iter()
        .map(str::to_string)
        .collect();
    let unexpected_prod: Vec<&String> = prod_tokens.difference(&allowed_prod).collect();
    assert!(
        unexpected_prod.is_empty(),
        "production connect-src allows unexpected origins: {:?}",
        unexpected_prod
    );
    let mut allowed_dev = allowed_prod;
    allowed_dev.insert("http://localhost:1420".to_string());
    allowed_dev.insert("ws://localhost:1421".to_string());
    let unexpected_dev: Vec<&String> = dev_tokens.difference(&allowed_dev).collect();
    assert!(
        unexpected_dev.is_empty(),
        "devCsp connect-src allows unexpected origins: {:?}",
        unexpected_dev
    );
    assert!(dev_tokens.contains("http://localhost:1420"));
    assert!(dev_tokens.contains("ws://localhost:1421"));
}

#[test]
fn frontend_has_no_direct_network_apis() {
    let root = repo_root();
    let mut files = Vec::new();
    collect_files(&root.join("src"), &[".ts", ".tsx"], &mut files);
    let mut violations = Vec::new();
    for path in files {
        let relative = path.strip_prefix(&root).unwrap_or(&path);
        let relative_text = relative.to_string_lossy().replace('\\', "/");
        if relative_text.contains(".test.") || relative_text.starts_with("src/test/") {
            continue;
        }
        let source = fs::read_to_string(&path).expect("read frontend source");
        for pattern in find_frontend_network_apis(&source) {
            violations.push(format!("{relative_text} contains {pattern}"));
        }
    }
    assert!(
        violations.is_empty(),
        "frontend production source calls network APIs directly: {:?}",
        violations
    );
}

#[test]
fn dependency_manifests_contain_no_telemetry_sdks() {
    let root = repo_root();
    let package: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(root.join("package.json")).expect("package.json"))
            .expect("valid package json");
    let mut package_text = String::new();
    for section in [
        "dependencies",
        "devDependencies",
        "optionalDependencies",
        "peerDependencies",
    ] {
        if let Some(map) = package.get(section).and_then(|value| value.as_object()) {
            for (name, version) in map {
                package_text.push_str(&format!("{name} {version}\n").to_ascii_lowercase());
            }
        }
    }
    let cargo = fs::read_to_string(root.join("src-tauri/Cargo.toml")).expect("Cargo.toml");
    let mut cargo_text = String::new();
    let mut in_dependencies = false;
    for line in cargo.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_dependencies = trimmed.to_ascii_lowercase().contains("dependencies");
            continue;
        }
        if in_dependencies && !trimmed.starts_with('#') {
            cargo_text.push_str(&line.to_ascii_lowercase());
            cargo_text.push('\n');
        }
    }
    let forbidden = [
        "sentry",
        "posthog",
        "mixpanel",
        "amplitude",
        "segment",
        "datadog",
        "bugsnag",
        "firebase",
        "google-analytics",
        "gtag",
        "@vercel/analytics",
        "vercel/analytics",
        "umami",
        "plausible",
        "react-ga",
        "opentelemetry",
        "fullstory",
        "hotjar",
        "microsoft-clarity",
        "appcenter",
        "instabug",
        "countly",
        "matomo",
        "newrelic",
        "dynatrace",
    ];
    let mut violations = Vec::new();
    for token in forbidden {
        if package_text.contains(token) {
            violations.push(format!("package.json contains {token}"));
        }
        if cargo_text.contains(token) {
            violations.push(format!("src-tauri/Cargo.toml contains {token}"));
        }
    }
    assert!(
        violations.is_empty(),
        "telemetry or analytics SDK dependency detected: {:?}",
        violations
    );
}

#[test]
fn scanner_extracts_public_ipv4_and_filters_non_external_ranges() {
    let line = r#"let endpoints = ["119.29.29.29", "127.0.0.1", "198.18.0.1", "198.19.1.1", "10.0.0.1", "172.16.0.1", "192.168.1.1", "169.254.1.1", "0.0.0.0", "255.255.255.255", "192.0.2.1", "198.51.100.1", "203.0.113.1"];"#;
    let ips = extract_public_ips(line);
    assert_eq!(ips, vec!["119.29.29.29"]);
    assert!(!host_disclosed("119.29.29.29", "plain dns 223.5.5.5"));
    assert!(!host_disclosed("203.0.114.9", "dns 1.1.1.1"));
}

#[test]
fn host_disclosure_requires_strict_normalized_template_match() {
    assert!(host_disclosed(
        "s3.{region}.amazonaws.com",
        "| `s3.<region>.amazonaws.com` | backups |"
    ));
    assert!(!host_disclosed(
        "s3.{region}.amazonaws.com",
        "amazonaws.com"
    ));
    assert!(!host_disclosed("{tenant}.{vendor}.com", "com"));
    assert!(!host_disclosed("{tenant}.{vendor}.com", "example.com"));
    assert!(host_disclosed(
        "{session}-{step}.ipleak.net",
        "| `ipleak.net` | leak check |"
    ));
}

#[test]
fn config_endpoint_hosts_are_extracted_from_updater_endpoints() {
    let config: serde_json::Value = serde_json::from_str(
        r#"{"plugins":{"updater":{"endpoints":["https://github.com/solarisbytes/vanta/releases/latest/download/latest.json","http://localhost:1420/update"]}}}"#,
    )
    .expect("valid config");
    assert_eq!(
        extract_config_endpoint_hosts(&config),
        vec!["github.com".to_string()]
    );
}

#[test]
fn frontend_network_scan_handles_whitespace_and_word_boundaries() {
    assert!(find_frontend_network_apis("const cached = prefetch(url);").is_empty());
    assert!(find_frontend_network_apis("window.open(url);").is_empty());
    assert!(!find_frontend_network_apis("await fetch (url);").is_empty());
    assert!(!find_frontend_network_apis("new   WebSocket(url);").is_empty());
    assert!(!find_frontend_network_apis("navigator . sendBeacon(url);").is_empty());
    assert!(!find_frontend_network_apis("const source = new EventSource (url);").is_empty());
    assert!(!find_frontend_network_apis("const request = new XMLHttpRequest();").is_empty());
}
