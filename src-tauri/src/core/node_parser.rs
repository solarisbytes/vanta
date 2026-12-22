//! Pure parser for single-node proxy share URIs and Base64-encoded node lists.
//!
//! Supported schemes: `ss://`, `vmess://`, `vless://`, `trojan://`,
//! `hysteria2://`, `hy2://`, and `tuic://`. Output is synthesized strictly
//! through `serde_yaml_ng::Mapping` with allowlisted Mihomo proxy fields.

use crate::t;
use base64::Engine as _;
use serde_yaml_ng::{Mapping, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use url::Url;

pub const MAX_NODE_IMPORT_BYTES: usize = 1024 * 1024;
pub const MAX_NODE_COUNT: usize = 500;
const MAX_NODE_NAME_CHARS: usize = 128;

pub const SUPPORTED_NODE_SCHEMES: [&str; 7] = [
    "ss://",
    "vmess://",
    "vless://",
    "trojan://",
    "hysteria2://",
    "hy2://",
    "tuic://",
];

#[derive(Debug, Clone)]
pub struct ParsedNodeBatch {
    pub proxies: Vec<Mapping>,
    pub protocol_counts: BTreeMap<String, usize>,
    pub first_name: Option<String>,
}

pub fn node_uri_scheme(line: &str) -> Option<&'static str> {
    let lower = line.trim().to_ascii_lowercase();
    SUPPORTED_NODE_SCHEMES
        .iter()
        .copied()
        .find(|scheme| lower.starts_with(scheme))
        .map(|scheme| scheme.trim_end_matches("://"))
}

fn decode_base64_flexible(input: &str) -> Option<Vec<u8>> {
    let compact: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.is_empty() {
        return None;
    }
    base64::engine::general_purpose::STANDARD
        .decode(&compact)
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(&compact))
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(&compact))
        .or_else(|_| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(&compact))
        .ok()
}

fn clean_str(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .trim()
        .to_string()
}

fn percent_decode_lossy(raw: &str) -> String {
    let decoded = url::form_urlencoded::parse(format!("v={raw}").as_bytes())
        .find(|(k, _)| k == "v")
        .map(|(_, v)| v.into_owned())
        .unwrap_or_else(|| raw.to_string());
    // Note: form_urlencoded turns '+' into space; preserve literal '+' for base64/fragments
    if raw.contains('+') {
        let safe = raw.replace('+', "%2B");
        url::form_urlencoded::parse(format!("v={safe}").as_bytes())
            .find(|(k, _)| k == "v")
            .map(|(_, v)| v.into_owned())
            .unwrap_or(decoded)
    } else {
        decoded
    }
}

fn parse_bool_param(value: &str) -> bool {
    matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "yes" | "tls" | "on"
    )
}

fn valid_server(host: &str) -> Option<String> {
    let trimmed = clean_str(host);
    let unbracketed = trimmed
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(&trimmed);
    if unbracketed.is_empty() || unbracketed.chars().any(char::is_whitespace) {
        return None;
    }
    Some(unbracketed.to_string())
}

fn valid_port(port: u16) -> Option<u16> {
    (port > 0).then_some(port)
}

fn insert_str(map: &mut Mapping, key: &str, val: &str) {
    let cleaned = clean_str(val);
    if !cleaned.is_empty() {
        map.insert(Value::from(key), Value::from(cleaned));
    }
}

fn insert_opt_str(map: &mut Mapping, key: &str, val: Option<&str>) {
    if let Some(v) = val {
        insert_str(map, key, v);
    }
}

fn insert_alpn(map: &mut Mapping, raw: Option<&str>) {
    let Some(raw) = raw else { return };
    let items: Vec<Value> = raw
        .split(',')
        .map(clean_str)
        .filter(|s| !s.is_empty())
        .map(Value::from)
        .collect();
    if !items.is_empty() {
        map.insert(Value::from("alpn"), Value::Sequence(items));
    }
}

fn query_map(url: &Url) -> HashMap<String, String> {
    url.query_pairs()
        .map(|(k, v)| (k.to_ascii_lowercase(), clean_str(&v)))
        .collect()
}

fn make_name(fragment: Option<&str>, fallback: String) -> String {
    let base = fragment
        .map(percent_decode_lossy)
        .map(|s| clean_str(&s))
        .filter(|s| !s.is_empty())
        .unwrap_or(fallback);
    base.chars().take(MAX_NODE_NAME_CHARS).collect()
}

/// Accept an omitted/empty parameter or its default value; reject everything
/// else instead of silently dropping a setting that changes how to reach the
/// server (for example a non-`none` TCP header type or a non-`gun` gRPC mode).
fn ensure_default_parameter(
    scheme: &str,
    param: &str,
    value: Option<&str>,
    default: &str,
) -> Result<(), String> {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(());
    };
    if value.eq_ignore_ascii_case(default) {
        return Ok(());
    }
    Err(t!(
        "core.nodeParser.unsupportedParameter",
        scheme = scheme,
        param = param,
        value = value
    ))
}

fn apply_transport(
    map: &mut Mapping,
    network_raw: Option<&str>,
    path: Option<&str>,
    host: Option<&str>,
    service_name: Option<&str>,
) -> Result<(), String> {
    let net = network_raw
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    match net.as_str() {
        "" | "tcp" => {}
        "ws" => {
            map.insert(Value::from("network"), Value::from("ws"));
            let mut ws = Mapping::new();
            insert_opt_str(&mut ws, "path", path.filter(|s| !s.trim().is_empty()));
            if let Some(h) = host.map(clean_str).filter(|s| !s.is_empty()) {
                let mut headers = Mapping::new();
                headers.insert(Value::from("Host"), Value::from(h));
                ws.insert(Value::from("headers"), Value::Mapping(headers));
            }
            if !ws.is_empty() {
                map.insert(Value::from("ws-opts"), Value::Mapping(ws));
            }
        }
        "grpc" => {
            map.insert(Value::from("network"), Value::from("grpc"));
            if let Some(svc) = service_name
                .or(path)
                .map(clean_str)
                .filter(|s| !s.is_empty())
            {
                let mut grpc = Mapping::new();
                grpc.insert(Value::from("grpc-service-name"), Value::from(svc));
                map.insert(Value::from("grpc-opts"), Value::Mapping(grpc));
            }
        }
        "h2" | "http" => {
            map.insert(Value::from("network"), Value::from("h2"));
            let mut h2 = Mapping::new();
            insert_opt_str(&mut h2, "path", path.filter(|s| !s.trim().is_empty()));
            if let Some(h) = host.map(clean_str).filter(|s| !s.is_empty()) {
                h2.insert(Value::from("host"), Value::Sequence(vec![Value::from(h)]));
            }
            if !h2.is_empty() {
                map.insert(Value::from("h2-opts"), Value::Mapping(h2));
            }
        }
        _ => {
            return Err(t!("core.nodeParser.unsupportedTransport", network = net));
        }
    }
    Ok(())
}

fn split_host_port(addr: &str) -> Option<(String, u16)> {
    let trimmed = addr.trim();
    if let Some(rest) = trimmed.strip_prefix('[') {
        let (host, after) = rest.split_once("]:")?;
        let port = after.trim().parse::<u16>().ok()?;
        Some((valid_server(host)?, valid_port(port)?))
    } else {
        let (host, port_str) = trimmed.rsplit_once(':')?;
        let port = port_str.trim().parse::<u16>().ok()?;
        Some((valid_server(host)?, valid_port(port)?))
    }
}

fn parse_ss(line: &str) -> Result<Mapping, String> {
    let rest = line
        .strip_prefix("ss://")
        .or_else(|| line.strip_prefix("SS://"))
        .ok_or_else(|| t!("core.nodeParser.invalidUri", scheme = "ss"))?;

    let (before_frag, frag) = match rest.split_once('#') {
        Some((head, tail)) => (head, Some(tail)),
        None => (rest, None),
    };
    let (main_part, query_part) = match before_frag.split_once('?') {
        Some((head, tail)) => (head, Some(tail)),
        None => (before_frag, None),
    };

    let (cipher, password, server, port) =
        if let Some((userinfo, host_port)) = main_part.rsplit_once('@') {
            let (server, port) =
                split_host_port(host_port).ok_or_else(|| t!("core.nodeParser.invalidAddress"))?;
            let decoded_userinfo = percent_decode_lossy(userinfo);
            let (cipher, password) = if let Some((c, p)) = decoded_userinfo.split_once(':') {
                (clean_str(c), p.to_string())
            } else {
                let bytes = decode_base64_flexible(&decoded_userinfo)
                    .ok_or_else(|| t!("core.nodeParser.invalidUri", scheme = "ss"))?;
                let text = String::from_utf8(bytes)
                    .map_err(|_| t!("core.nodeParser.invalidUri", scheme = "ss"))?;
                let (c, p) = text
                    .split_once(':')
                    .ok_or_else(|| t!("core.nodeParser.invalidUri", scheme = "ss"))?;
                (clean_str(c), p.to_string())
            };
            (cipher, password, server, port)
        } else {
            // Legacy format: ss://BASE64(method:password@host:port)#name
            let bytes = decode_base64_flexible(main_part)
                .ok_or_else(|| t!("core.nodeParser.invalidUri", scheme = "ss"))?;
            let text = String::from_utf8(bytes)
                .map_err(|_| t!("core.nodeParser.invalidUri", scheme = "ss"))?;
            let (creds, host_port) = text
                .rsplit_once('@')
                .ok_or_else(|| t!("core.nodeParser.invalidUri", scheme = "ss"))?;
            let (c, p) = creds
                .split_once(':')
                .ok_or_else(|| t!("core.nodeParser.invalidUri", scheme = "ss"))?;
            let (server, port) =
                split_host_port(host_port).ok_or_else(|| t!("core.nodeParser.invalidAddress"))?;
            (clean_str(c), p.to_string(), server, port)
        };

    if cipher.is_empty() || password.is_empty() {
        return Err(t!("core.nodeParser.missingCredentials", scheme = "ss"));
    }

    let mut map = Mapping::new();
    let name = make_name(frag, format!("SS {server}:{port}"));
    insert_str(&mut map, "name", &name);
    insert_str(&mut map, "type", "ss");
    insert_str(&mut map, "server", &server);
    map.insert(Value::from("port"), Value::from(port));
    insert_str(&mut map, "cipher", &cipher);
    insert_str(&mut map, "password", &password);
    map.insert(Value::from("udp"), Value::Bool(true));

    if let Some(q) = query_part {
        if let Some((_, plugin_raw)) =
            url::form_urlencoded::parse(q.as_bytes()).find(|(k, _)| k == "plugin")
        {
            let mut parts = plugin_raw.split(';');
            if let Some(plugin_name) = parts.next().map(clean_str).filter(|s| !s.is_empty()) {
                let normalized_plugin = match plugin_name.as_str() {
                    "simple-obfs" | "obfs-local" => "obfs",
                    other => other,
                };
                if !matches!(normalized_plugin, "obfs" | "v2ray-plugin") {
                    return Err(t!(
                        "core.nodeParser.unsupportedParameter",
                        scheme = "ss",
                        param = "plugin",
                        value = plugin_name
                    ));
                }
                insert_str(&mut map, "plugin", normalized_plugin);
                let mut opts = Mapping::new();
                for pair in parts {
                    if let Some((k, v)) = pair.split_once('=') {
                        match k.trim() {
                            "obfs" => insert_str(&mut opts, "mode", v),
                            "obfs-host" => insert_str(&mut opts, "host", v),
                            "mode" | "host" | "path" | "mux" => insert_str(&mut opts, k.trim(), v),
                            "tls" => {
                                opts.insert(Value::from("tls"), Value::Bool(parse_bool_param(v)));
                            }
                            _ => {}
                        }
                    } else if pair.trim() == "tls" {
                        opts.insert(Value::from("tls"), Value::Bool(true));
                    }
                }
                if !opts.is_empty() {
                    map.insert(Value::from("plugin-opts"), Value::Mapping(opts));
                }
            }
        }
    }

    Ok(map)
}

fn json_string(value: &serde_json::Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(|v| match v {
            serde_json::Value::String(s) => Some(clean_str(s)),
            serde_json::Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
        .filter(|s| !s.is_empty())
}

fn json_u16(value: &serde_json::Value, key: &str) -> Option<u16> {
    value.get(key).and_then(|v| match v {
        serde_json::Value::Number(n) => n.as_u64().and_then(|n| u16::try_from(n).ok()),
        serde_json::Value::String(s) => s.trim().parse::<u16>().ok(),
        _ => None,
    })
}

fn json_bool(value: &serde_json::Value, key: &str) -> bool {
    value
        .get(key)
        .map(|v| match v {
            serde_json::Value::Bool(b) => *b,
            serde_json::Value::String(s) => parse_bool_param(s),
            serde_json::Value::Number(n) => n.as_u64() == Some(1),
            _ => false,
        })
        .unwrap_or(false)
}

fn parse_vmess(line: &str) -> Result<Mapping, String> {
    let payload = line
        .strip_prefix("vmess://")
        .or_else(|| line.strip_prefix("VMESS://"))
        .ok_or_else(|| t!("core.nodeParser.invalidUri", scheme = "vmess"))?;
    let payload = payload.split('#').next().unwrap_or(payload);
    let bytes = decode_base64_flexible(payload)
        .ok_or_else(|| t!("core.nodeParser.invalidUri", scheme = "vmess"))?;
    let obj: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|_| t!("core.nodeParser.invalidUri", scheme = "vmess"))?;

    let server = json_string(&obj, "add")
        .and_then(|s| valid_server(&s))
        .ok_or_else(|| t!("core.nodeParser.invalidAddress"))?;
    let port = json_u16(&obj, "port")
        .and_then(valid_port)
        .ok_or_else(|| t!("core.nodeParser.invalidAddress"))?;
    let uuid = json_string(&obj, "id")
        .ok_or_else(|| t!("core.nodeParser.missingCredentials", scheme = "vmess"))?;
    let alter_id = json_u16(&obj, "aid").unwrap_or(0);
    let cipher = json_string(&obj, "scy")
        .or_else(|| json_string(&obj, "cipher"))
        .unwrap_or_else(|| "auto".to_string());
    let name = json_string(&obj, "ps")
        .map(|s| s.chars().take(MAX_NODE_NAME_CHARS).collect())
        .unwrap_or_else(|| format!("VMess {server}:{port}"));
    let tls = json_bool(&obj, "tls");
    let sni = json_string(&obj, "sni").or_else(|| json_string(&obj, "host"));
    let network = json_string(&obj, "net");
    let path = json_string(&obj, "path");
    let host = json_string(&obj, "host");
    let fp = json_string(&obj, "fp");
    let alpn = json_string(&obj, "alpn");
    // In the VMess JSON format `type` is the TCP header type, not the
    // transport (`net` is the transport).
    let header_type = json_string(&obj, "type");
    ensure_default_parameter("vmess", "headerType", header_type.as_deref(), "none")?;

    let mut map = Mapping::new();
    insert_str(&mut map, "name", &name);
    insert_str(&mut map, "type", "vmess");
    insert_str(&mut map, "server", &server);
    map.insert(Value::from("port"), Value::from(port));
    insert_str(&mut map, "uuid", &uuid);
    map.insert(Value::from("alterId"), Value::from(alter_id));
    insert_str(&mut map, "cipher", &cipher);
    map.insert(Value::from("udp"), Value::Bool(true));
    map.insert(Value::from("tls"), Value::Bool(tls));
    if tls {
        insert_opt_str(&mut map, "servername", sni.as_deref());
    }
    insert_opt_str(&mut map, "client-fingerprint", fp.as_deref());
    insert_alpn(&mut map, alpn.as_deref());
    apply_transport(
        &mut map,
        network.as_deref(),
        path.as_deref(),
        host.as_deref(),
        path.as_deref(),
    )?;
    Ok(map)
}

fn parse_vless(line: &str) -> Result<Mapping, String> {
    let url = Url::parse(line).map_err(|_| t!("core.nodeParser.invalidUri", scheme = "vless"))?;
    let server = url
        .host_str()
        .and_then(valid_server)
        .ok_or_else(|| t!("core.nodeParser.invalidAddress"))?;
    let port = url
        .port()
        .and_then(valid_port)
        .ok_or_else(|| t!("core.nodeParser.invalidAddress"))?;
    let uuid = clean_str(&percent_decode_lossy(url.username()));
    if uuid.is_empty() {
        return Err(t!("core.nodeParser.missingCredentials", scheme = "vless"));
    }
    let q = query_map(&url);
    let security = q
        .get("security")
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(security.as_str(), "" | "none" | "tls" | "reality" | "xtls") {
        return Err(t!(
            "core.nodeParser.unsupportedParameter",
            scheme = "vless",
            param = "security",
            value = security
        ));
    }
    ensure_default_parameter(
        "vless",
        "encryption",
        q.get("encryption").map(String::as_str),
        "none",
    )?;
    ensure_default_parameter(
        "vless",
        "headerType",
        q.get("headertype").map(String::as_str),
        "none",
    )?;
    ensure_default_parameter("vless", "mode", q.get("mode").map(String::as_str), "gun")?;
    let is_reality = security == "reality";
    let tls = is_reality || matches!(security.as_str(), "tls" | "xtls");
    if !is_reality {
        for key in ["pbk", "sid"] {
            if let Some(value) = q.get(key).map(String::as_str).filter(|v| !v.is_empty()) {
                return Err(t!(
                    "core.nodeParser.unsupportedParameter",
                    scheme = "vless",
                    param = key,
                    value = value
                ));
            }
        }
    }

    let mut map = Mapping::new();
    let name = make_name(url.fragment(), format!("VLESS {server}:{port}"));
    insert_str(&mut map, "name", &name);
    insert_str(&mut map, "type", "vless");
    insert_str(&mut map, "server", &server);
    map.insert(Value::from("port"), Value::from(port));
    insert_str(&mut map, "uuid", &uuid);
    map.insert(Value::from("udp"), Value::Bool(true));
    map.insert(Value::from("tls"), Value::Bool(tls));
    insert_opt_str(&mut map, "flow", q.get("flow").map(String::as_str));
    insert_opt_str(
        &mut map,
        "servername",
        q.get("sni")
            .or_else(|| q.get("servername"))
            .map(String::as_str),
    );
    if let Some(fp) = q.get("fp").filter(|s| !s.is_empty()) {
        insert_str(&mut map, "client-fingerprint", fp);
    } else if is_reality {
        insert_str(&mut map, "client-fingerprint", "chrome");
    }
    insert_alpn(&mut map, q.get("alpn").map(String::as_str));
    if q.get("allowinsecure")
        .or_else(|| q.get("insecure"))
        .is_some_and(|v| parse_bool_param(v))
    {
        map.insert(Value::from("skip-cert-verify"), Value::Bool(true));
    }
    if is_reality {
        let mut reality = Mapping::new();
        insert_opt_str(&mut reality, "public-key", q.get("pbk").map(String::as_str));
        insert_opt_str(&mut reality, "short-id", q.get("sid").map(String::as_str));
        if !reality.is_empty() {
            map.insert(Value::from("reality-opts"), Value::Mapping(reality));
        }
    }
    apply_transport(
        &mut map,
        q.get("type").map(String::as_str),
        q.get("path").map(String::as_str),
        q.get("host").map(String::as_str),
        q.get("servicename").map(String::as_str),
    )?;
    Ok(map)
}

fn parse_trojan(line: &str) -> Result<Mapping, String> {
    let url = Url::parse(line).map_err(|_| t!("core.nodeParser.invalidUri", scheme = "trojan"))?;
    let server = url
        .host_str()
        .and_then(valid_server)
        .ok_or_else(|| t!("core.nodeParser.invalidAddress"))?;
    let port = url
        .port()
        .and_then(valid_port)
        .ok_or_else(|| t!("core.nodeParser.invalidAddress"))?;
    let password = clean_str(&percent_decode_lossy(url.username()));
    if password.is_empty() {
        return Err(t!("core.nodeParser.missingCredentials", scheme = "trojan"));
    }
    let q = query_map(&url);
    let security = q
        .get("security")
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(security.as_str(), "" | "tls") {
        return Err(t!(
            "core.nodeParser.unsupportedParameter",
            scheme = "trojan",
            param = "security",
            value = security
        ));
    }
    ensure_default_parameter(
        "trojan",
        "headerType",
        q.get("headertype").map(String::as_str),
        "none",
    )?;
    ensure_default_parameter("trojan", "mode", q.get("mode").map(String::as_str), "gun")?;
    let mut map = Mapping::new();
    let name = make_name(url.fragment(), format!("Trojan {server}:{port}"));
    insert_str(&mut map, "name", &name);
    insert_str(&mut map, "type", "trojan");
    insert_str(&mut map, "server", &server);
    map.insert(Value::from("port"), Value::from(port));
    insert_str(&mut map, "password", &password);
    map.insert(Value::from("udp"), Value::Bool(true));
    insert_opt_str(
        &mut map,
        "sni",
        q.get("sni").or_else(|| q.get("peer")).map(String::as_str),
    );
    insert_opt_str(
        &mut map,
        "client-fingerprint",
        q.get("fp").map(String::as_str),
    );
    insert_alpn(&mut map, q.get("alpn").map(String::as_str));
    if q.get("allowinsecure")
        .or_else(|| q.get("insecure"))
        .is_some_and(|v| parse_bool_param(v))
    {
        map.insert(Value::from("skip-cert-verify"), Value::Bool(true));
    }
    apply_transport(
        &mut map,
        q.get("type").map(String::as_str),
        q.get("path").map(String::as_str),
        q.get("host").map(String::as_str),
        q.get("servicename").map(String::as_str),
    )?;
    Ok(map)
}

fn parse_hysteria2(line: &str) -> Result<Mapping, String> {
    let url =
        Url::parse(line).map_err(|_| t!("core.nodeParser.invalidUri", scheme = "hysteria2"))?;
    let server = url
        .host_str()
        .and_then(valid_server)
        .ok_or_else(|| t!("core.nodeParser.invalidAddress"))?;
    let port = url
        .port()
        .and_then(valid_port)
        .ok_or_else(|| t!("core.nodeParser.invalidAddress"))?;
    let auth = if let Some(pw) = url.password() {
        format!("{}:{}", url.username(), pw)
    } else {
        url.username().to_string()
    };
    let password = clean_str(&percent_decode_lossy(&auth));
    if password.is_empty() {
        return Err(t!(
            "core.nodeParser.missingCredentials",
            scheme = "hysteria2"
        ));
    }
    let q = query_map(&url);
    if let Some(mport) = q.get("mport").filter(|v| !v.trim().is_empty()) {
        // Port hopping needs Mihomo's `ports` field; refusing is safer than
        // silently connecting to a single port from a hopping link.
        return Err(t!(
            "core.nodeParser.unsupportedParameter",
            scheme = "hysteria2",
            param = "mport",
            value = mport
        ));
    }
    let mut map = Mapping::new();
    let name = make_name(url.fragment(), format!("HY2 {server}:{port}"));
    insert_str(&mut map, "name", &name);
    insert_str(&mut map, "type", "hysteria2");
    insert_str(&mut map, "server", &server);
    map.insert(Value::from("port"), Value::from(port));
    insert_str(&mut map, "password", &password);
    insert_opt_str(&mut map, "sni", q.get("sni").map(String::as_str));
    insert_opt_str(&mut map, "obfs", q.get("obfs").map(String::as_str));
    insert_opt_str(
        &mut map,
        "obfs-password",
        q.get("obfs-password").map(String::as_str),
    );
    insert_opt_str(
        &mut map,
        "fingerprint",
        q.get("pinsha256").map(String::as_str),
    );
    insert_alpn(&mut map, q.get("alpn").map(String::as_str));
    if q.get("insecure")
        .or_else(|| q.get("allowinsecure"))
        .is_some_and(|v| parse_bool_param(v))
    {
        map.insert(Value::from("skip-cert-verify"), Value::Bool(true));
    }
    Ok(map)
}

fn parse_tuic(line: &str) -> Result<Mapping, String> {
    let url = Url::parse(line).map_err(|_| t!("core.nodeParser.invalidUri", scheme = "tuic"))?;
    let server = url
        .host_str()
        .and_then(valid_server)
        .ok_or_else(|| t!("core.nodeParser.invalidAddress"))?;
    let port = url
        .port()
        .and_then(valid_port)
        .ok_or_else(|| t!("core.nodeParser.invalidAddress"))?;
    let uuid = clean_str(&percent_decode_lossy(url.username()));
    let password = url
        .password()
        .map(|p| clean_str(&percent_decode_lossy(p)))
        .unwrap_or_default();
    if uuid.is_empty() {
        return Err(t!("core.nodeParser.missingCredentials", scheme = "tuic"));
    }
    let q = query_map(&url);
    let mut map = Mapping::new();
    let name = make_name(url.fragment(), format!("TUIC {server}:{port}"));
    insert_str(&mut map, "name", &name);
    insert_str(&mut map, "type", "tuic");
    insert_str(&mut map, "server", &server);
    map.insert(Value::from("port"), Value::from(port));
    insert_str(&mut map, "uuid", &uuid);
    insert_str(&mut map, "password", &password);
    insert_opt_str(
        &mut map,
        "congestion-controller",
        q.get("congestion_control")
            .or_else(|| q.get("congestion-controller"))
            .map(String::as_str),
    );
    insert_opt_str(
        &mut map,
        "udp-relay-mode",
        q.get("udp_relay_mode")
            .or_else(|| q.get("udp-relay-mode"))
            .map(String::as_str),
    );
    insert_opt_str(&mut map, "sni", q.get("sni").map(String::as_str));
    insert_alpn(&mut map, q.get("alpn").map(String::as_str));
    if q.get("allow_insecure")
        .or_else(|| q.get("insecure"))
        .is_some_and(|v| parse_bool_param(v))
    {
        map.insert(Value::from("skip-cert-verify"), Value::Bool(true));
    }
    if q.get("disable_sni")
        .or_else(|| q.get("disable-sni"))
        .is_some_and(|v| parse_bool_param(v))
    {
        map.insert(Value::from("disable-sni"), Value::Bool(true));
    }
    Ok(map)
}

fn parse_single_uri(line: &str) -> Result<(&'static str, Mapping), String> {
    let scheme = node_uri_scheme(line).ok_or_else(|| t!("core.nodeParser.unsupportedScheme"))?;
    let (canonical, mapping) = match scheme {
        "ss" => ("ss", parse_ss(line)?),
        "vmess" => ("vmess", parse_vmess(line)?),
        "vless" => ("vless", parse_vless(line)?),
        "trojan" => ("trojan", parse_trojan(line)?),
        "hysteria2" | "hy2" => ("hysteria2", parse_hysteria2(line)?),
        "tuic" => ("tuic", parse_tuic(line)?),
        _ => return Err(t!("core.nodeParser.unsupportedScheme")),
    };
    Ok((canonical, mapping))
}

fn expand_raw_or_base64(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.lines().any(|line| node_uri_scheme(line).is_some()) {
        return trimmed.to_string();
    }
    if let Some(decoded) = decode_base64_flexible(trimmed) {
        if let Ok(text) = String::from_utf8(decoded) {
            if text.lines().any(|line| node_uri_scheme(line).is_some()) {
                return text;
            }
        }
    }
    trimmed.to_string()
}

fn deduplicate_name(base: &str, used: &mut HashSet<String>) -> String {
    if used.insert(base.to_string()) {
        return base.to_string();
    }
    let mut index = 2usize;
    loop {
        let candidate = format!("{base} ({index})");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        index += 1;
    }
}

pub fn parse_node_list(input: &str) -> Result<ParsedNodeBatch, String> {
    if input.len() > MAX_NODE_IMPORT_BYTES {
        return Err(t!("core.nodeParser.inputTooLarge"));
    }
    let expanded = expand_raw_or_base64(input);
    let mut proxies = Vec::new();
    let mut protocol_counts: BTreeMap<String, usize> = BTreeMap::new();
    // Reserved Mihomo names must never collide with synthesized proxy/group names.
    let mut used_names: HashSet<String> = ["DIRECT", "REJECT", "GLOBAL", "PROXY"]
        .into_iter()
        .map(str::to_string)
        .collect();

    for (index, raw_line) in expanded.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let (proto, mut mapping) = parse_single_uri(line)
            .map_err(|err| t!("core.nodeParser.lineInvalid", line = index + 1, error = err))?;
        if proxies.len() >= MAX_NODE_COUNT {
            return Err(t!("core.nodeParser.tooManyNodes", max = MAX_NODE_COUNT));
        }
        let raw_name = mapping
            .get(Value::from("name"))
            .and_then(Value::as_str)
            .unwrap_or("Node")
            .to_string();
        let unique_name = deduplicate_name(&raw_name, &mut used_names);
        mapping.insert(Value::from("name"), Value::from(unique_name));
        *protocol_counts.entry(proto.to_string()).or_insert(0) += 1;
        proxies.push(mapping);
    }

    if proxies.is_empty() {
        return Err(t!("core.nodeParser.noValidNodes"));
    }

    let first_name = proxies
        .first()
        .and_then(|m| m.get(Value::from("name")))
        .and_then(Value::as_str)
        .map(str::to_string);

    Ok(ParsedNodeBatch {
        proxies,
        protocol_counts,
        first_name,
    })
}

pub fn synthesize_profile_yaml(batch: &ParsedNodeBatch) -> Result<String, String> {
    if batch.proxies.is_empty() {
        return Err(t!("core.nodeParser.noValidNodes"));
    }
    let mut proxy_names: Vec<Value> = batch
        .proxies
        .iter()
        .filter_map(|p| p.get(Value::from("name")).cloned())
        .collect();
    proxy_names.push(Value::from("DIRECT"));

    let mut group = Mapping::new();
    group.insert(Value::from("name"), Value::from("PROXY"));
    group.insert(Value::from("type"), Value::from("select"));
    group.insert(Value::from("proxies"), Value::Sequence(proxy_names));

    let mut root = Mapping::new();
    root.insert(
        Value::from("proxies"),
        Value::Sequence(batch.proxies.iter().cloned().map(Value::Mapping).collect()),
    );
    root.insert(
        Value::from("proxy-groups"),
        Value::Sequence(vec![Value::Mapping(group)]),
    );
    root.insert(
        Value::from("rules"),
        Value::Sequence(vec![Value::from("MATCH,PROXY")]),
    );

    serde_yaml_ng::to_string(&Value::Mapping(root))
        .map_err(|e| t!("core.nodeParser.serializeFailed", e = e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_six_protocols_and_synthesizes_valid_yaml() {
        let vmess_json = serde_json::json!({
            "v": "2",
            "ps": "VMess SG",
            "add": "vmess.example.com",
            "port": "443",
            "id": "11111111-1111-1111-1111-111111111111",
            "aid": "0",
            "scy": "auto",
            "net": "ws",
            "host": "cdn.example.com",
            "path": "/ws",
            "tls": "tls",
            "sni": "vmess.example.com"
        });
        let vmess_b64 = base64::engine::general_purpose::STANDARD.encode(vmess_json.to_string());
        let ss_creds = base64::engine::general_purpose::STANDARD.encode("aes-128-gcm:pass123");
        let ss_legacy = base64::engine::general_purpose::STANDARD
            .encode("chacha20-ietf-poly1305:secret@legacy.example.com:8388");
        let reality_pbk = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode([0x42u8; 32]);

        let input = [
            format!("ss://{ss_creds}@ss.example.com:8388#HK%20Node"),
            format!("ss://{ss_legacy}#HK%20Node"),
            format!("vmess://{vmess_b64}"),
            format!("vless://22222222-2222-2222-2222-222222222222@vless.example.com:443?security=reality&sni=www.example.com&pbk={reality_pbk}&sid=ab12&flow=xtls-rprx-vision&fp=chrome#VLESS%20Reality"),
            "trojan://trojan-pass@trojan.example.com:443?sni=trojan.example.com&type=grpc&serviceName=mygrpc#Trojan".to_string(),
            "hy2://hy2-pass@hy2.example.com:443?sni=hy2.example.com&obfs=salamander&obfs-password=obfspass&insecure=1#HY2".to_string(),
            "tuic://33333333-3333-3333-3333-333333333333:tuic-pass@tuic.example.com:443?congestion_control=bbr&alpn=h3&udp_relay_mode=native&sni=tuic.example.com#TUIC".to_string(),
        ]
        .join("\n");

        let batch = parse_node_list(&input).unwrap();
        assert_eq!(batch.proxies.len(), 7);
        assert_eq!(batch.protocol_counts.get("ss"), Some(&2));
        assert_eq!(batch.protocol_counts.get("vmess"), Some(&1));
        assert_eq!(batch.protocol_counts.get("vless"), Some(&1));
        assert_eq!(batch.protocol_counts.get("trojan"), Some(&1));
        assert_eq!(batch.protocol_counts.get("hysteria2"), Some(&1));
        assert_eq!(batch.protocol_counts.get("tuic"), Some(&1));

        // Duplicate name deduplicated
        let names: Vec<&str> = batch
            .proxies
            .iter()
            .map(|p| p.get(Value::from("name")).unwrap().as_str().unwrap())
            .collect();
        assert_eq!(names[0], "HK Node");
        assert_eq!(names[1], "HK Node (2)");

        // Synthesize YAML and round-trip parse
        let yaml = synthesize_profile_yaml(&batch).unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&yaml).unwrap();
        assert_eq!(
            parsed
                .get("proxies")
                .and_then(Value::as_sequence)
                .map(Vec::len),
            Some(7)
        );
        assert_eq!(
            parsed
                .get("rules")
                .and_then(Value::as_sequence)
                .and_then(|s| s.first())
                .and_then(Value::as_str),
            Some("MATCH,PROXY")
        );

        // Optional live mihomo -t verification when binary is available
        if let Some(bin) = crate::core::paths::discover_mihomo_binary(None) {
            let dir = std::env::temp_dir().join(format!(
                "vanta-node-parser-mihomo-{}",
                uuid::Uuid::new_v4().simple()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            let cfg = dir.join("config.yaml");
            std::fs::write(&cfg, &yaml).unwrap();
            let output = std::process::Command::new(&bin)
                .arg("-t")
                .arg("-d")
                .arg(&dir)
                .arg("-f")
                .arg(&cfg)
                .output()
                .unwrap();
            let _ = std::fs::remove_dir_all(&dir);
            assert!(
                output.status.success(),
                "mihomo -t rejected synthesized YAML: {}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    #[test]
    fn parses_base64_encoded_list_and_enforces_limits() {
        let creds = base64::engine::general_purpose::STANDARD.encode("aes-256-gcm:pw");
        let list = format!("ss://{creds}@1.2.3.4:443#A\nss://{creds}@5.6.7.8:443#B");
        let encoded = base64::engine::general_purpose::STANDARD.encode(list);
        let batch = parse_node_list(&encoded).unwrap();
        assert_eq!(batch.proxies.len(), 2);

        let huge = "a".repeat(MAX_NODE_IMPORT_BYTES + 1);
        assert!(parse_node_list(&huge).is_err());

        let too_many = (0..=MAX_NODE_COUNT)
            .map(|i| format!("ss://{creds}@1.2.3.4:443#N{i}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(parse_node_list(&too_many).is_err());

        assert!(parse_node_list("not a valid node").is_err());
        assert!(parse_node_list("ss://broken").is_err());
    }

    #[test]
    fn rejects_unknown_critical_parameters_and_malformed_lines() {
        let creds = base64::engine::general_purpose::STANDARD.encode("aes-256-gcm:pw");
        let valid = format!("ss://{creds}@1.2.3.4:443#A");
        // Mixed valid + malformed input must not silently drop the bad line.
        let mixed = format!("{valid}\nnot-a-node");
        let err = parse_node_list(&mixed).unwrap_err();
        assert!(err.contains("2"), "{err}");

        let bad_security =
            "vless://11111111-1111-1111-1111-111111111111@example.com:443?security=unknown#X";
        assert!(parse_node_list(bad_security)
            .unwrap_err()
            .contains("security"));

        let bad_transport =
            "vless://11111111-1111-1111-1111-111111111111@example.com:443?type=kcp#X";
        assert!(parse_node_list(bad_transport).unwrap_err().contains("kcp"));

        let bad_plugin = format!("ss://{creds}@1.2.3.4:443?plugin=shadow-tls#A");
        assert!(parse_node_list(&bad_plugin)
            .unwrap_err()
            .contains("shadow-tls"));
    }

    #[test]
    fn rejects_critical_parameters_that_would_otherwise_be_silently_dropped() {
        let uuid = "11111111-1111-1111-1111-111111111111";

        // VLESS TCP header obfuscation is not synthesized into http-opts.
        let header_http = format!("vless://{uuid}@example.com:443?type=tcp&headerType=http#HTTP");
        let err = parse_node_list(&header_http).unwrap_err();
        assert!(err.contains("headerType"), "{err}");
        assert!(err.contains("http"), "{err}");

        // Normal TCP (with or without an explicit `none`) still parses.
        let plain_tcp = format!("vless://{uuid}@example.com:443?type=tcp#TCP");
        let batch = parse_node_list(&plain_tcp).unwrap();
        assert!(batch.proxies[0].get(Value::from("network")).is_none());
        let explicit_none = format!("vless://{uuid}@example.com:443?type=tcp&headerType=NONE#TCP");
        assert!(parse_node_list(&explicit_none).is_ok());

        let trojan_header = "trojan://pw@example.com:443?type=tcp&headerType=http#TrojanHTTP";
        assert!(parse_node_list(trojan_header)
            .unwrap_err()
            .contains("headerType"));

        let vmess_with_header = |header_type: &str, net: &str| {
            let json = serde_json::json!({
                "v": "2",
                "ps": "VMess",
                "add": "vmess.example.com",
                "port": "443",
                "id": uuid,
                "aid": "0",
                "scy": "auto",
                "net": net,
                "type": header_type,
                "tls": "tls"
            });
            format!(
                "vmess://{}",
                base64::engine::general_purpose::STANDARD.encode(json.to_string())
            )
        };
        let vmess_err = parse_node_list(&vmess_with_header("http", "tcp")).unwrap_err();
        assert!(vmess_err.contains("headerType"), "{vmess_err}");
        assert!(parse_node_list(&vmess_with_header("none", "tcp")).is_ok());

        // gRPC only supports the default `gun` mode; `multi` cannot be represented.
        let grpc_multi =
            format!("vless://{uuid}@example.com:443?type=grpc&mode=multi&serviceName=svc#G");
        assert!(parse_node_list(&grpc_multi).unwrap_err().contains("mode"));
        let grpc_gun =
            format!("vless://{uuid}@example.com:443?type=grpc&mode=gun&serviceName=svc#G");
        let batch = parse_node_list(&grpc_gun).unwrap();
        assert_eq!(
            batch.proxies[0]
                .get(Value::from("grpc-opts"))
                .and_then(|opts| opts.get("grpc-service-name"))
                .and_then(Value::as_str),
            Some("svc")
        );

        // Recognized VLESS/Trojan/Hysteria2 parameters must not be dropped.
        let encrypted = format!("vless://{uuid}@example.com:443?encryption=mlkem#E");
        assert!(parse_node_list(&encrypted)
            .unwrap_err()
            .contains("encryption"));
        let encryption_none = format!("vless://{uuid}@example.com:443?encryption=none#E");
        assert!(parse_node_list(&encryption_none).is_ok());
        let reality_without_security =
            format!("vless://{uuid}@example.com:443?security=tls&pbk=abc#P");
        assert!(parse_node_list(&reality_without_security)
            .unwrap_err()
            .contains("pbk"));
        let trojan_reality = "trojan://pw@example.com:443?security=reality#T";
        assert!(parse_node_list(trojan_reality)
            .unwrap_err()
            .contains("security"));
        let hy2_hopping = "hy2://pw@example.com:443?mport=10000-20000#Hopping";
        assert!(parse_node_list(hy2_hopping).unwrap_err().contains("mport"));
    }

    #[test]
    fn reserves_builtin_and_synthesized_group_names() {
        let creds = base64::engine::general_purpose::STANDARD.encode("aes-256-gcm:pw");
        let list = format!("ss://{creds}@1.2.3.4:443#DIRECT\nss://{creds}@1.2.3.4:444#PROXY");
        let batch = parse_node_list(&list).unwrap();
        let names: Vec<&str> = batch
            .proxies
            .iter()
            .map(|p| p.get(Value::from("name")).unwrap().as_str().unwrap())
            .collect();
        assert_eq!(names, vec!["DIRECT (2)", "PROXY (2)"]);
        let yaml = synthesize_profile_yaml(&batch).unwrap();
        let parsed: Value = serde_yaml_ng::from_str(&yaml).unwrap();
        let group_names = parsed
            .get("proxy-groups")
            .and_then(Value::as_sequence)
            .and_then(|items| items.first())
            .and_then(|group| group.get("proxies"))
            .and_then(Value::as_sequence)
            .unwrap();
        assert_eq!(group_names.len(), 3);
        assert_eq!(group_names.last().and_then(Value::as_str), Some("DIRECT"));
    }
}
