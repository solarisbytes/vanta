use crate::core::backup::gdrive::{self, AUTH_URL, SCOPES, TOKEN_URL, USERINFO_URL};
use crate::t;
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use url::Url;

const AUTH_TIMEOUT: Duration = Duration::from_secs(180);
const REQUEST_READ_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GDriveAuthResult {
    pub account_email: String,
    pub refresh_token: String,
}

#[derive(Debug, Deserialize)]
struct AuthTokenResponse {
    #[serde(default)]
    access_token: Option<String>,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    scope: Option<String>,
}

fn scope_grants_drive(scope: &str) -> bool {
    scope.split_whitespace().any(|item| {
        matches!(
            item,
            "https://www.googleapis.com/auth/drive.file" | "https://www.googleapis.com/auth/drive"
        )
    })
}

fn resolve_client_value(input: Option<String>, built_in: &str) -> String {
    input
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| built_in.to_string())
}

/// Run the OAuth 2.0 Authorization Code + PKCE loopback flow against Google.
/// Opens the system browser, waits for the local redirect callback, exchanges
/// the code for tokens, and resolves the authorized account email.
pub async fn sign_in(
    client_id: Option<String>,
    client_secret: Option<String>,
) -> Result<GDriveAuthResult, String> {
    let client_id = resolve_client_value(client_id, gdrive::default_client_id());
    if client_id.is_empty() {
        return Err(t!("backup.gdrive.clientIdRequired"));
    }
    if !gdrive::is_valid_client_id(&client_id) {
        return Err(t!("backup.config.gdriveInvalidClientId"));
    }
    let client_secret = resolve_client_value(client_secret, gdrive::default_client_secret());

    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|e| t!("backup.gdrive.authListenerFailed", e = e))?;
    let port = listener
        .local_addr()
        .map_err(|e| t!("backup.gdrive.authListenerFailed", e = e))?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}");
    let verifier = random_token();
    let challenge = pkce_challenge(&verifier);
    let state = uuid::Uuid::new_v4().simple().to_string();

    let mut auth_url = Url::parse(AUTH_URL).expect("valid Google auth URL");
    auth_url
        .query_pairs_mut()
        .append_pair("client_id", &client_id)
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", SCOPES)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent")
        .append_pair("state", &state);
    open_browser(auth_url.as_str())?;

    let code = wait_for_callback(&listener, &state).await?;
    drop(listener);

    let client = crate::core::backup::build_http_client("Google Drive")?;
    let mut form: Vec<(&str, &str)> = vec![
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("client_id", client_id.as_str()),
        ("code_verifier", verifier.as_str()),
        ("redirect_uri", redirect_uri.as_str()),
    ];
    if !client_secret.is_empty() {
        form.push(("client_secret", client_secret.as_str()));
    }
    let response = client
        .post(TOKEN_URL)
        .form(&form)
        .send()
        .await
        .map_err(|e| t!("backup.gdrive.connectFailed", e = e))?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(gdrive::token_error_message(&body, status));
    }
    let token: AuthTokenResponse =
        serde_json::from_str(&body).map_err(|e| t!("backup.gdrive.invalidResponse", e = e))?;
    if token
        .scope
        .as_deref()
        .is_some_and(|scope| !scope_grants_drive(scope))
    {
        return Err(t!("backup.gdrive.driveScopeNotGranted"));
    }
    let refresh_token = token
        .refresh_token
        .filter(|value| !value.is_empty())
        .ok_or_else(|| t!("backup.gdrive.noRefreshToken"))?;
    let access_token = token
        .access_token
        .filter(|value| !value.is_empty())
        .ok_or_else(|| t!("backup.gdrive.missingAccessToken"))?;
    let account_email = fetch_email(&client, &access_token).await?;
    gdrive::invalidate_cached_token(&client_id, &refresh_token);
    Ok(GDriveAuthResult {
        account_email,
        refresh_token,
    })
}

fn random_token() -> String {
    let mut bytes = [0u8; 32];
    bytes[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    bytes[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

pub(crate) fn pkce_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest)
}

fn open_browser(url: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let result = std::process::Command::new("open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    let result = {
        // `cmd /C` treats `&` in an unquoted URL as a command separator, so the
        // URL must be quoted explicitly when handed to `start`.
        let quoted = format!("\"{url}\"");
        std::process::Command::new("cmd")
            .args(["/C", "start", "", quoted.as_str()])
            .spawn()
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let result = std::process::Command::new("xdg-open").arg(url).spawn();
    result
        .map(|_| ())
        .map_err(|e| t!("backup.gdrive.openBrowserFailed", e = e))
}

async fn wait_for_callback(listener: &TcpListener, expected_state: &str) -> Result<String, String> {
    let deadline = tokio::time::Instant::now() + AUTH_TIMEOUT;
    loop {
        let (mut stream, target) = accept_request(listener, deadline).await?;
        let Some(target) = target else {
            send_plain(&mut stream, "400 Bad Request", "Bad Request").await;
            continue;
        };
        let params = parse_query_params(&target);
        let param = |key: &str| {
            params
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value.clone())
        };
        // Ignore unrelated browser requests (e.g. /favicon.ico).
        if param("code").is_none() && param("error").is_none() && param("state").is_none() {
            send_plain(&mut stream, "404 Not Found", "Not Found").await;
            continue;
        }
        if let Some(error) = param("error") {
            let page = t!("backup.gdrive.authDeniedPage");
            send_callback_page(&mut stream, "200 OK", &page).await;
            return Err(if error == "access_denied" {
                t!("backup.gdrive.authCanceled")
            } else {
                t!("backup.gdrive.authFailed", detail = error)
            });
        }
        let state = param("state").unwrap_or_default();
        if state != expected_state {
            let message = t!("backup.gdrive.authStateMismatch");
            send_callback_page(&mut stream, "400 Bad Request", &message).await;
            return Err(message);
        }
        let Some(code) = param("code").filter(|value| !value.is_empty()) else {
            let message = t!("backup.gdrive.authCallbackFailed");
            send_callback_page(&mut stream, "400 Bad Request", &message).await;
            return Err(message);
        };
        let page = t!("backup.gdrive.authSuccessPage");
        send_callback_page(&mut stream, "200 OK", &page).await;
        return Ok(code);
    }
}

async fn accept_request(
    listener: &TcpListener,
    deadline: tokio::time::Instant,
) -> Result<(TcpStream, Option<String>), String> {
    let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
    if remaining.is_zero() {
        return Err(t!("backup.gdrive.authTimeout"));
    }
    let (mut stream, _) = match tokio::time::timeout(remaining, listener.accept()).await {
        Ok(Ok(pair)) => pair,
        Ok(Err(e)) => return Err(t!("backup.gdrive.authListenerFailed", e = e)),
        Err(_) => return Err(t!("backup.gdrive.authTimeout")),
    };
    let target = read_request_target(&mut stream).await;
    Ok((stream, target))
}

async fn send_plain(stream: &mut TcpStream, status: &str, body: &str) {
    let _ = write_http_response(stream, status, "text/plain; charset=utf-8", body).await;
}

async fn send_callback_page(stream: &mut TcpStream, status: &str, message: &str) {
    let page = callback_page(message);
    let _ = write_http_response(stream, status, "text/html; charset=utf-8", &page).await;
}

async fn read_request_target(stream: &mut TcpStream) -> Option<String> {
    let mut buffer = vec![0u8; 8192];
    let mut read = 0usize;
    loop {
        if read >= buffer.len() {
            break;
        }
        let count = match tokio::time::timeout(
            REQUEST_READ_TIMEOUT,
            stream.read(&mut buffer[read..]),
        )
        .await
        {
            Ok(Ok(count)) => count,
            _ => break,
        };
        if count == 0 {
            break;
        }
        read += count;
        if buffer[..read]
            .windows(4)
            .any(|window| window == b"\r\n\r\n")
        {
            break;
        }
    }
    let request = String::from_utf8_lossy(&buffer[..read]);
    let first_line = request.lines().next()?;
    let mut parts = first_line.split_whitespace();
    let method = parts.next()?;
    if method != "GET" {
        return None;
    }
    parts.next().map(|target| target.to_string())
}

fn parse_query_params(target: &str) -> Vec<(String, String)> {
    let Ok(url) = Url::parse(&format!("http://127.0.0.1{target}")) else {
        return Vec::new();
    };
    url.query_pairs()
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect()
}

fn callback_page(message: &str) -> String {
    let escaped = message
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Vanta</title></head><body style=\"font-family:-apple-system,system-ui,sans-serif;padding:40px;line-height:1.6\">{escaped}</body></html>"
    )
}

async fn write_http_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &str,
) -> std::io::Result<()> {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(response.as_bytes()).await?;
    stream.flush().await
}

async fn fetch_email(client: &reqwest::Client, access_token: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    struct UserInfo {
        #[serde(default)]
        email: Option<String>,
    }
    let response = client
        .get(USERINFO_URL)
        .bearer_auth(access_token)
        .send()
        .await
        .map_err(|e| t!("backup.gdrive.connectFailed", e = e))?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(t!(
            "backup.gdrive.authFailed",
            detail = format!("HTTP {}", status.as_u16())
        ));
    }
    let info: UserInfo =
        serde_json::from_str(&body).map_err(|e| t!("backup.gdrive.invalidResponse", e = e))?;
    info.email
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| t!("backup.gdrive.missingEmail"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_challenge_matches_rfc7636_vector() {
        assert_eq!(
            pkce_challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn detects_granted_drive_scope() {
        assert!(scope_grants_drive(
            "openid https://www.googleapis.com/auth/drive.file"
        ));
        assert!(scope_grants_drive("https://www.googleapis.com/auth/drive"));
        assert!(!scope_grants_drive("openid email"));
        assert!(!scope_grants_drive(
            "https://www.googleapis.com/auth/drive.readonly"
        ));
    }

    #[test]
    fn parses_callback_query_params() {
        let params = parse_query_params("/?state=abc&code=xyz%2F123&scope=openid");
        assert_eq!(
            params,
            vec![
                ("state".to_string(), "abc".to_string()),
                ("code".to_string(), "xyz/123".to_string()),
                ("scope".to_string(), "openid".to_string()),
            ]
        );
        assert!(parse_query_params("/favicon.ico").is_empty());
    }

    #[test]
    fn escapes_callback_page_message() {
        let page = callback_page("a<b>&c");
        assert!(page.contains("a&lt;b&gt;&amp;c"));
    }

    #[tokio::test]
    async fn loopback_callback_ignores_unrelated_requests_and_returns_code() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { wait_for_callback(&listener, "state-1").await });

        let mut unrelated = TcpStream::connect(addr).await.unwrap();
        unrelated
            .write_all(b"GET /favicon.ico HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .await
            .unwrap();
        let mut buffer = [0u8; 128];
        let count = unrelated.read(&mut buffer).await.unwrap();
        assert!(String::from_utf8_lossy(&buffer[..count]).contains("404"));

        let mut client = TcpStream::connect(addr).await.unwrap();
        client
            .write_all(b"GET /?state=state-1&code=code-123 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .await
            .unwrap();
        let mut buffer = [0u8; 1024];
        let count = client.read(&mut buffer).await.unwrap();
        assert!(String::from_utf8_lossy(&buffer[..count]).contains("200 OK"));

        let code = server.await.unwrap().unwrap();
        assert_eq!(code, "code-123");
    }

    #[tokio::test]
    async fn loopback_callback_rejects_state_mismatch() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { wait_for_callback(&listener, "expected").await });

        let mut client = TcpStream::connect(addr).await.unwrap();
        client
            .write_all(b"GET /?state=wrong&code=code-123 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .await
            .unwrap();
        let mut buffer = [0u8; 1024];
        let count = client.read(&mut buffer).await.unwrap();
        assert!(String::from_utf8_lossy(&buffer[..count]).contains("400"));

        let err = server.await.unwrap().unwrap_err();
        assert!(err.contains("校验失败"));
    }
}
