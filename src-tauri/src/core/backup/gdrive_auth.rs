use crate::core::backup::gdrive::{self, AUTH_URL, SCOPES, TOKEN_URL, USERINFO_URL};
use crate::t;
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use url::Url;

const AUTH_TIMEOUT: Duration = Duration::from_secs(180);
const REQUEST_READ_TIMEOUT: Duration = Duration::from_secs(5);
/// Lifetime of a pending OAuth credential that was handed to the WebView as an
/// opaque token.
const PENDING_CREDENTIAL_TTL: Duration = Duration::from_secs(10 * 60);
/// Upper bound on pending credentials kept in memory.
const MAX_PENDING_CREDENTIALS: usize = 8;
/// Marker prefix the frontend stores in a channel secret / connection secret to
/// reference a pending credential without ever seeing its contents.
pub const CREDENTIAL_TOKEN_PREFIX: &str = "vanta-gdrive-token:";
const MAX_OAUTH_ERROR_BODY_BYTES: usize = 256 * 1024;
const MAX_OAUTH_JSON_BODY_BYTES: usize = 1024 * 1024;

async fn read_oauth_body_limited(
    response: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    crate::core::read_response_bytes_limited(
        response,
        max_bytes,
        || t!("backup.s3.responseTooLarge", label = "Google Drive"),
        |e| t!("backup.gdrive.connectFailed", e = e),
    )
    .await
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GDriveAuthResult {
    pub account_email: String,
    /// Opaque, short-lived handle for the credential kept in Rust memory. The
    /// refresh token and client secret never cross the IPC boundary.
    pub credential_token: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GDriveStoredCredential {
    pub refresh_token: String,
    pub client_secret: String,
}

struct PendingCredential {
    credential: GDriveStoredCredential,
    created_at: Instant,
}

#[derive(Default)]
struct CredentialSlots {
    entries: HashMap<String, PendingCredential>,
}

impl CredentialSlots {
    fn purge_expired(&mut self, now: Instant) {
        self.entries.retain(|_, entry| {
            now.saturating_duration_since(entry.created_at) < PENDING_CREDENTIAL_TTL
        });
    }

    fn insert(&mut self, token: String, credential: GDriveStoredCredential, now: Instant) {
        self.purge_expired(now);
        if self.entries.len() >= MAX_PENDING_CREDENTIALS {
            if let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.created_at)
                .map(|(token, _)| token.clone())
            {
                self.entries.remove(&oldest);
            }
        }
        self.entries.insert(
            token,
            PendingCredential {
                credential,
                created_at: now,
            },
        );
    }

    fn peek(&mut self, token: &str, now: Instant) -> Option<GDriveStoredCredential> {
        self.purge_expired(now);
        self.entries
            .get(token)
            .map(|entry| entry.credential.clone())
    }

    fn clear(&mut self, token: &str) {
        self.entries.remove(token);
    }
}

fn credential_slots() -> &'static Mutex<CredentialSlots> {
    static SLOTS: OnceLock<Mutex<CredentialSlots>> = OnceLock::new();
    SLOTS.get_or_init(|| Mutex::new(CredentialSlots::default()))
}

fn with_credential_slots<T>(f: impl FnOnce(&mut CredentialSlots) -> T) -> T {
    let mut slots = credential_slots()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    f(&mut slots)
}

/// Keep the OAuth credential in Rust memory and return an opaque token the
/// WebView can pass back on save/test. The refresh token and client secret
/// never leave the backend.
pub fn stash_gdrive_credential(refresh_token: String, client_secret: String) -> String {
    let token = random_token();
    with_credential_slots(|slots| {
        slots.insert(
            token.clone(),
            GDriveStoredCredential {
                refresh_token,
                client_secret,
            },
            Instant::now(),
        );
    });
    token
}

/// Copy a pending credential out without consuming it, so validation failures
/// and connection tests can be retried until the TTL expires.
pub fn peek_gdrive_credential(token: &str) -> Option<GDriveStoredCredential> {
    with_credential_slots(|slots| slots.peek(token, Instant::now()))
}

/// Drop a pending credential after it has been persisted (or disconnected).
pub fn clear_gdrive_credential(token: &str) {
    with_credential_slots(|slots| slots.clear(token));
}

/// Returns the opaque token when `secret` is a pending-credential marker.
pub fn credential_token_from_secret(secret: &str) -> Option<&str> {
    secret.trim().strip_prefix(CREDENTIAL_TOKEN_PREFIX)
}

/// Resolve a marker (`vanta-gdrive-token:<token>`) to the credential JSON the
/// backup config expects. Returns `None` when `secret` is not a marker.
pub fn resolve_credential_marker(secret: &str) -> Option<Result<String, String>> {
    let token = credential_token_from_secret(secret)?;
    let Some(credential) = peek_gdrive_credential(token) else {
        return Some(Err(t!("backup.gdrive.missingRefreshToken")));
    };
    let blob = gdrive::GDriveSecret {
        refresh_token: credential.refresh_token,
        client_secret: credential.client_secret,
    };
    Some(serde_json::to_string(&blob).map_err(|e| t!("backup.gdrive.invalidSecret", e = e)))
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
    drop(form);
    let status = response.status();
    let body = read_oauth_body_limited(
        response,
        if status.is_success() {
            MAX_OAUTH_JSON_BODY_BYTES
        } else {
            MAX_OAUTH_ERROR_BODY_BYTES
        },
    )
    .await?;
    if !status.is_success() {
        let body = String::from_utf8_lossy(&body);
        return Err(gdrive::token_error_message(&body, status));
    }
    let token: AuthTokenResponse =
        serde_json::from_slice(&body).map_err(|e| t!("backup.gdrive.invalidResponse", e = e))?;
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
    let credential_token = stash_gdrive_credential(refresh_token, client_secret);
    Ok(GDriveAuthResult {
        account_email,
        credential_token,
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
        // Validate the state before acting on either success or error callbacks
        // so a forged denial cannot terminate a legitimate pending sign-in.
        let state = param("state").unwrap_or_default();
        if state != expected_state {
            let message = t!("backup.gdrive.authStateMismatch");
            send_callback_page(&mut stream, "400 Bad Request", &message).await;
            return Err(message);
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
    if !status.is_success() {
        let _ = read_oauth_body_limited(response, MAX_OAUTH_ERROR_BODY_BYTES).await;
        return Err(t!(
            "backup.gdrive.authFailed",
            detail = format!("HTTP {}", status.as_u16())
        ));
    }
    let body = read_oauth_body_limited(response, MAX_OAUTH_JSON_BODY_BYTES).await?;
    let info: UserInfo =
        serde_json::from_slice(&body).map_err(|e| t!("backup.gdrive.invalidResponse", e = e))?;
    info.email
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| t!("backup.gdrive.missingEmail"))
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn fake_oauth_response(body: Vec<u8>, with_content_length: bool) -> reqwest::Response {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let Ok((mut stream, _)) = listener.accept().await else {
                return;
            };
            let mut request = [0u8; 2048];
            let _ = stream.read(&mut request).await;
            if with_content_length {
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&body).await;
            } else {
                let _ = stream
                    .write_all(
                        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
                    )
                    .await;
                for chunk in body.chunks(32) {
                    let _ = stream
                        .write_all(format!("{:x}\r\n", chunk.len()).as_bytes())
                        .await;
                    let _ = stream.write_all(chunk).await;
                    let _ = stream.write_all(b"\r\n").await;
                }
                let _ = stream.write_all(b"0\r\n\r\n").await;
            }
        });
        reqwest::Client::new()
            .get(format!("http://{addr}/"))
            .send()
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn bounds_oauth_response_bodies_with_or_without_content_length() {
        for with_content_length in [true, false] {
            let response = fake_oauth_response(vec![b'x'; 256], with_content_length).await;
            assert!(read_oauth_body_limited(response, 64).await.is_err());
        }
        let body = br#"{"email":"a@b.c"}"#.to_vec();
        let expected_len = body.len();
        let response = fake_oauth_response(body, true).await;
        assert_eq!(
            read_oauth_body_limited(response, 64).await.unwrap().len(),
            expected_len
        );
    }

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

    #[tokio::test]
    async fn loopback_callback_rejects_error_with_mismatched_state() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { wait_for_callback(&listener, "expected").await });

        let mut client = TcpStream::connect(addr).await.unwrap();
        client
            .write_all(b"GET /?state=wrong&error=access_denied HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .await
            .unwrap();
        let mut buffer = [0u8; 1024];
        let count = client.read(&mut buffer).await.unwrap();
        assert!(String::from_utf8_lossy(&buffer[..count]).contains("400"));

        let err = server.await.unwrap().unwrap_err();
        assert!(err.contains("校验失败"));
        assert!(!err.contains("已取消"));
    }

    #[tokio::test]
    async fn loopback_callback_accepts_error_with_matching_state() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { wait_for_callback(&listener, "expected").await });

        let mut client = TcpStream::connect(addr).await.unwrap();
        client
            .write_all(
                b"GET /?state=expected&error=access_denied HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
            )
            .await
            .unwrap();
        let mut buffer = [0u8; 1024];
        let count = client.read(&mut buffer).await.unwrap();
        assert!(String::from_utf8_lossy(&buffer[..count]).contains("200 OK"));

        let err = server.await.unwrap().unwrap_err();
        assert!(err.contains("已取消"));
    }

    #[test]
    fn auth_result_only_exposes_an_opaque_credential_token() {
        let result = GDriveAuthResult {
            account_email: "user@example.com".to_string(),
            credential_token: "opaque-token".to_string(),
        };
        let value = serde_json::to_value(&result).unwrap();
        assert_eq!(value["accountEmail"], "user@example.com");
        assert_eq!(value["credentialToken"], "opaque-token");
        assert!(value.get("refreshToken").is_none());
        assert!(value.get("refresh_token").is_none());
    }

    #[test]
    fn pending_credential_is_retryable_and_clearable() {
        let token = stash_gdrive_credential("rt-secret".to_string(), "cs-secret".to_string());
        assert!(!token.is_empty());
        assert!(!token.contains("rt-secret"));
        assert!(!token.contains("cs-secret"));
        let expected = GDriveStoredCredential {
            refresh_token: "rt-secret".to_string(),
            client_secret: "cs-secret".to_string(),
        };
        assert_eq!(peek_gdrive_credential(&token), Some(expected.clone()));
        // Peeking must not consume the slot: validation retries and connection
        // tests before the final save rely on the same handle.
        assert_eq!(peek_gdrive_credential(&token), Some(expected));

        let marker = format!("{CREDENTIAL_TOKEN_PREFIX}{token}");
        let resolved = resolve_credential_marker(&marker).unwrap().unwrap();
        let parsed: gdrive::GDriveSecret = serde_json::from_str(&resolved).unwrap();
        assert_eq!(parsed.refresh_token, "rt-secret");
        assert_eq!(parsed.client_secret, "cs-secret");
        assert!(resolve_credential_marker("plain-secret").is_none());

        clear_gdrive_credential(&token);
        assert!(peek_gdrive_credential(&token).is_none());
        assert!(resolve_credential_marker(&marker).unwrap().is_err());
    }

    fn stored(name: &str) -> GDriveStoredCredential {
        GDriveStoredCredential {
            refresh_token: name.to_string(),
            client_secret: String::new(),
        }
    }

    #[test]
    fn pending_credential_slots_expire_and_stay_bounded() {
        let start = Instant::now();
        let mut slots = CredentialSlots::default();
        slots.insert("expiring".to_string(), stored("a"), start);
        assert!(slots
            .peek("expiring", start + Duration::from_secs(1))
            .is_some());
        assert!(slots
            .peek(
                "expiring",
                start + PENDING_CREDENTIAL_TTL + Duration::from_secs(1)
            )
            .is_none());

        let mut slots = CredentialSlots::default();
        for index in 0..(MAX_PENDING_CREDENTIALS + 3) {
            slots.insert(
                format!("token-{index}"),
                stored(&format!("rt-{index}")),
                start + Duration::from_secs(index as u64),
            );
        }
        assert_eq!(slots.entries.len(), MAX_PENDING_CREDENTIALS);
        let now = start + Duration::from_secs(1);
        // Oldest entries were evicted; the newest one is still available.
        assert!(slots.peek("token-0", now).is_none());
        assert!(slots
            .peek(
                &format!("token-{}", MAX_PENDING_CREDENTIALS + 2),
                start + Duration::from_secs(MAX_PENDING_CREDENTIALS as u64 + 3)
            )
            .is_some());
    }
}
