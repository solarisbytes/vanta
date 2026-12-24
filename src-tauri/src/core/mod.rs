pub mod alerts;
pub mod app_updater;
pub mod backup;
pub mod cli_proxy;
pub mod composer;
pub mod config_engine;
pub mod controller;
pub mod core_updater;
pub mod crash;
pub mod diagnostics;
pub mod effective_config;
pub mod geodata;
pub mod i18n;
pub mod import;
pub mod interval;
pub mod leak_check;
pub mod leak_protection;
pub mod logging;
pub mod manager;
pub mod mihomo_stream;
pub mod models;
pub mod net_interfaces;
pub mod node_health;
pub mod node_parser;
pub mod paths;
pub mod policy;
#[cfg(test)]
mod privacy_tests;
pub mod profile_store;
pub mod proxy_sensor;
pub mod rule_test;
pub mod rule_verify;
pub mod runtime_dns;
pub mod scheduler;
pub mod shortcuts;
pub mod snapshot;
pub mod sources;
pub mod startup_guard;
pub mod storage;
pub mod traffic_stats;
pub mod tray;
pub mod version;
pub mod window_state;

/// Read an HTTP response body into memory while enforcing a hard byte limit.
/// Checks `Content-Length` upfront and caps streamed chunks so oversized
/// payloads cannot exhaust memory.
pub(crate) async fn read_response_bytes_limited(
    mut response: reqwest::Response,
    max_bytes: usize,
    too_large_msg: impl FnOnce() -> String,
    read_err_msg: impl Fn(reqwest::Error) -> String,
) -> Result<Vec<u8>, String> {
    if let Some(len) = response.content_length() {
        if len > max_bytes as u64 {
            return Err(too_large_msg());
        }
    }
    let mut buf = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(&read_err_msg)? {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(too_large_msg());
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}
