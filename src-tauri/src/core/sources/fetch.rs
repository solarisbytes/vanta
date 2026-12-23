use super::diagnostics::{SourceIssue, REMOTE_FETCH_FAILED};
use super::{CONNECT_TIMEOUT_SECS, MAX_REDIRECTS, TOTAL_TIMEOUT_SECS};
use std::sync::Arc;
use std::time::Duration;

struct PublicOnlyResolver;

impl reqwest::dns::Resolve for PublicOnlyResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let addrs: Vec<std::net::SocketAddr> =
                tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            if addrs.is_empty()
                || addrs
                    .iter()
                    .any(|addr| crate::core::profile_store::is_non_public_ip(addr.ip()))
            {
                return Err(Box::new(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "blocked non-public remote rule pack destination",
                ))
                    as Box<dyn std::error::Error + Send + Sync>);
            }
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

#[derive(Debug, Clone)]
pub struct FetchResponse {
    pub not_modified: bool,
    pub bytes: Vec<u8>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

fn fetch_error(detail: impl Into<String>) -> SourceIssue {
    SourceIssue::detail(REMOTE_FETCH_FAILED, detail)
}

fn same_origin(a: &reqwest::Url, b: &reqwest::Url) -> bool {
    a.scheme().eq_ignore_ascii_case(b.scheme())
        && a.host_str().map(|h| h.to_ascii_lowercase())
            == b.host_str().map(|h| h.to_ascii_lowercase())
        && a.port_or_known_default() == b.port_or_known_default()
}

fn build_client() -> Result<reqwest::Client, SourceIssue> {
    reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(Duration::from_secs(CONNECT_TIMEOUT_SECS))
        .timeout(Duration::from_secs(TOTAL_TIMEOUT_SECS))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent("vanta-mihomo/remote-rule-packs")
        .dns_resolver(Arc::new(PublicOnlyResolver))
        .build()
        .map_err(|e| fetch_error(format_reqwest_error(e)))
}

fn format_reqwest_error(err: reqwest::Error) -> String {
    crate::core::profile_store::format_reqwest_error(err)
}

pub async fn fetch_url(
    url: &str,
    max_bytes: usize,
    etag: Option<&str>,
    last_modified: Option<&str>,
) -> Result<FetchResponse, SourceIssue> {
    crate::core::profile_store::validate_remote_url(url).map_err(|e| fetch_error(e))?;
    let client = build_client()?;
    let mut current_url =
        reqwest::Url::parse(url).map_err(|e| fetch_error(format!("invalid URL: {e}")))?;
    for hop in 0..=MAX_REDIRECTS {
        crate::core::profile_store::validate_remote_url(current_url.as_str())
            .map_err(|e| fetch_error(e))?;
        let mut request = client.get(current_url.clone());
        if hop == 0 {
            if let Some(etag) = etag.filter(|v| !v.trim().is_empty()) {
                request = request.header(reqwest::header::IF_NONE_MATCH, etag);
            }
            if let Some(last_modified) = last_modified.filter(|v| !v.trim().is_empty()) {
                request = request.header(reqwest::header::IF_MODIFIED_SINCE, last_modified);
            }
        }
        let response = request
            .send()
            .await
            .map_err(|e| fetch_error(format_reqwest_error(e)))?;
        let status = response.status();
        if status.is_redirection() {
            if hop == MAX_REDIRECTS {
                return Err(fetch_error("too many redirects"));
            }
            let location = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .ok_or_else(|| fetch_error("redirect missing Location header"))?;
            let next_url = current_url
                .join(location)
                .map_err(|e| fetch_error(format!("invalid redirect URL: {e}")))?;
            crate::core::profile_store::validate_remote_url(next_url.as_str())
                .map_err(|e| fetch_error(e))?;
            if !same_origin(&current_url, &next_url) {
                return Err(fetch_error("cross-origin redirect is forbidden"));
            }
            current_url = next_url;
            continue;
        }
        if status == reqwest::StatusCode::NOT_MODIFIED {
            return Ok(FetchResponse {
                not_modified: true,
                bytes: Vec::new(),
                etag: response
                    .headers()
                    .get(reqwest::header::ETAG)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string),
                last_modified: response
                    .headers()
                    .get(reqwest::header::LAST_MODIFIED)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_string),
            });
        }
        if !status.is_success() {
            return Err(fetch_error(format!("HTTP {}", status.as_u16())));
        }
        let etag = response
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let last_modified = response
            .headers()
            .get(reqwest::header::LAST_MODIFIED)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let bytes = crate::core::read_response_bytes_limited(
            response,
            max_bytes,
            || format!("response exceeds {max_bytes} bytes"),
            format_reqwest_error,
        )
        .await
        .map_err(fetch_error)?;
        return Ok(FetchResponse {
            not_modified: false,
            bytes,
            etag,
            last_modified,
        });
    }
    Err(fetch_error("too many redirects"))
}
