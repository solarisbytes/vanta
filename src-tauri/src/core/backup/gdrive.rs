use crate::core::backup::{
    build_http_client, is_safe_file_name, read_response_limited, BackupStore,
};
use crate::t;
use async_trait::async_trait;
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use url::Url;

pub(crate) const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
pub(crate) const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
pub(crate) const USERINFO_URL: &str = "https://openidconnect.googleapis.com/v1/userinfo";
pub(crate) const SCOPES: &str = "openid email https://www.googleapis.com/auth/drive.file";

const DRIVE_API: &str = "https://www.googleapis.com/drive/v3/files";
const DRIVE_UPLOAD_API: &str = "https://www.googleapis.com/upload/drive/v3/files";
const FOLDER_MIME_TYPE: &str = "application/vnd.google-apps.folder";
const DEFAULT_FOLDER_NAME: &str = "Vanta Backup";
const FOLDER_MARKER_KEY: &str = "vantaBackup";
const MAX_LIST_PAGES: usize = 50;
const MULTIPART_LIMIT: usize = 5 * 1024 * 1024;
const DETAIL_MAX_CHARS: usize = 200;
const MAX_ERROR_BODY_BYTES: usize = 256 * 1024;
const MAX_JSON_BODY_BYTES: usize = 1024 * 1024;

async fn read_body_limited(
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

async fn read_json_limited<T: serde::de::DeserializeOwned>(
    response: reqwest::Response,
    max_bytes: usize,
) -> Result<T, String> {
    let bytes = read_body_limited(response, max_bytes).await?;
    serde_json::from_slice(&bytes).map_err(|e| t!("backup.gdrive.invalidResponse", e = e))
}

async fn read_error_body_limited(response: reqwest::Response) -> String {
    match read_body_limited(response, MAX_ERROR_BODY_BYTES).await {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(_) => String::new(),
    }
}

#[derive(Debug)]
struct GDriveEndpoints {
    token: String,
    drive_api: String,
    drive_upload_api: String,
}

impl Default for GDriveEndpoints {
    fn default() -> Self {
        Self {
            token: TOKEN_URL.to_string(),
            drive_api: DRIVE_API.to_string(),
            drive_upload_api: DRIVE_UPLOAD_API.to_string(),
        }
    }
}

/// Built-in OAuth desktop client, baked in at compile time when provided
/// (`VANTA_GDRIVE_CLIENT_ID` / `VANTA_GDRIVE_CLIENT_SECRET`, forwarded by
/// `build.rs`). Users can always supply their own desktop-app client in the
/// channel form instead.
pub fn default_client_id() -> &'static str {
    env!("VANTA_GDRIVE_CLIENT_ID")
}

pub fn default_client_secret() -> &'static str {
    env!("VANTA_GDRIVE_CLIENT_SECRET")
}

/// Credential blob stored in the channel secret slot (OS keyring when available).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GDriveSecret {
    #[serde(default)]
    pub refresh_token: String,
    #[serde(default)]
    pub client_secret: String,
}

/// Accepts either the JSON credential blob (`{"refreshToken":"..."}`) or a bare
/// refresh token string.
pub fn parse_secret(secret: &str) -> Result<GDriveSecret, String> {
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        return Err(t!("backup.gdrive.missingRefreshToken"));
    }
    if trimmed.starts_with('{') {
        let parsed: GDriveSecret =
            serde_json::from_str(trimmed).map_err(|e| t!("backup.gdrive.invalidSecret", e = e))?;
        if parsed.refresh_token.trim().is_empty() {
            return Err(t!("backup.gdrive.missingRefreshToken"));
        }
        return Ok(GDriveSecret {
            refresh_token: parsed.refresh_token.trim().to_string(),
            client_secret: parsed.client_secret.trim().to_string(),
        });
    }
    Ok(GDriveSecret {
        refresh_token: trimmed.to_string(),
        client_secret: String::new(),
    })
}

fn is_valid_id(id: &str, extra_chars: &[char]) -> bool {
    !id.is_empty()
        && id.len() <= 200
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || extra_chars.contains(&c))
}

pub(crate) fn is_valid_folder_id(id: &str) -> bool {
    is_valid_id(id, &['-', '_'])
}

pub(crate) fn is_valid_client_id(id: &str) -> bool {
    is_valid_id(id, &['.', '-', '_'])
}

#[derive(Clone)]
struct CachedToken {
    access_token: String,
    expires_at: Instant,
}

fn token_cache() -> &'static Mutex<HashMap<String, CachedToken>> {
    static CACHE: OnceLock<Mutex<HashMap<String, CachedToken>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Drop a cached access token after a fresh consent so re-authorization (which
/// may reuse the same refresh token string) never reuses an older, narrower
/// scope grant.
pub(crate) fn invalidate_cached_token(client_id: &str, refresh_token: &str) {
    let key = cache_key(client_id, refresh_token);
    lock_cache(token_cache()).remove(&key);
}

fn lock_cache<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|err| err.into_inner())
}

fn children_query(folder_id: &str) -> String {
    format!(
        "'{}' in parents and trashed = false",
        escape_query(folder_id)
    )
}

fn cache_key(client_id: &str, refresh_token: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(client_id.as_bytes());
    hasher.update(b"\0");
    hasher.update(refresh_token.as_bytes());
    hex::encode(hasher.finalize())
}

#[derive(Debug, Clone, Deserialize)]
struct FileResource {
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    size: Option<String>,
    #[serde(default)]
    modified_time: Option<String>,
    #[serde(rename = "mimeType", default)]
    mime_type: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FileListResponse {
    #[serde(default)]
    files: Vec<FileResource>,
    #[serde(default)]
    next_page_token: Option<String>,
}

#[derive(Debug, Deserialize)]
struct TokenResponse {
    #[serde(default)]
    access_token: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
}

/// Google Drive backup store backed by the Drive REST v3 API (`drive.file` scope).
pub struct GDriveStore {
    client: reqwest::Client,
    client_id: String,
    client_secret: String,
    refresh_token: String,
    folder_id: String,
    folder_cache: Mutex<Option<String>>,
    endpoints: GDriveEndpoints,
}

impl GDriveStore {
    pub fn new(
        folder_id: &str,
        client_id: &str,
        client_secret: &str,
        refresh_token: &str,
    ) -> Result<Self, String> {
        let folder_id = folder_id.trim();
        if !folder_id.is_empty() && !is_valid_folder_id(folder_id) {
            return Err(t!("backup.config.gdriveInvalidFolderId"));
        }
        let client_id = client_id.trim();
        if client_id.is_empty() {
            return Err(t!("backup.gdrive.clientIdRequired"));
        }
        let refresh_token = refresh_token.trim();
        if refresh_token.is_empty() {
            return Err(t!("backup.gdrive.missingRefreshToken"));
        }
        let client = build_http_client("Google Drive")?;
        Ok(Self {
            client,
            client_id: client_id.to_string(),
            client_secret: client_secret.trim().to_string(),
            refresh_token: refresh_token.to_string(),
            folder_id: folder_id.to_string(),
            folder_cache: Mutex::new(None),
            endpoints: GDriveEndpoints::default(),
        })
    }

    #[cfg(test)]
    fn with_endpoints(mut self, endpoints: GDriveEndpoints) -> Self {
        self.endpoints = endpoints;
        self
    }

    async fn access_token(&self, force_refresh: bool) -> Result<String, String> {
        let key = cache_key(&self.client_id, &self.refresh_token);
        if !force_refresh {
            if let Some(cached) = lock_cache(token_cache()).get(&key).cloned() {
                if cached.expires_at > Instant::now() + Duration::from_secs(30) {
                    return Ok(cached.access_token);
                }
            }
        }
        let mut form: Vec<(&str, &str)> = vec![
            ("grant_type", "refresh_token"),
            ("refresh_token", self.refresh_token.as_str()),
            ("client_id", self.client_id.as_str()),
        ];
        if !self.client_secret.is_empty() {
            form.push(("client_secret", self.client_secret.as_str()));
        }
        let response = self
            .client
            .post(&self.endpoints.token)
            .form(&form)
            .send()
            .await
            .map_err(|e| t!("backup.gdrive.connectFailed", e = e))?;
        let status = response.status();
        let body = read_body_limited(
            response,
            if status.is_success() {
                MAX_JSON_BODY_BYTES
            } else {
                MAX_ERROR_BODY_BYTES
            },
        )
        .await?;
        if !status.is_success() {
            let body = String::from_utf8_lossy(&body);
            return Err(token_error_message(&body, status));
        }
        let payload: TokenResponse = serde_json::from_slice(&body)
            .map_err(|e| t!("backup.gdrive.invalidResponse", e = e))?;
        let access_token = payload
            .access_token
            .filter(|value| !value.is_empty())
            .ok_or_else(|| t!("backup.gdrive.missingAccessToken"))?;
        let expires_in = payload.expires_in.unwrap_or(3600).max(60);
        lock_cache(token_cache()).insert(
            key,
            CachedToken {
                access_token: access_token.clone(),
                expires_at: Instant::now() + Duration::from_secs(expires_in),
            },
        );
        Ok(access_token)
    }

    async fn send_authorized(
        &self,
        method: Method,
        url: &str,
        content_type: Option<&str>,
        body: Option<&[u8]>,
        extra_headers: &[(&str, &str)],
    ) -> Result<reqwest::Response, String> {
        let mut force_refresh = false;
        loop {
            let token = self.access_token(force_refresh).await?;
            let mut request = self.client.request(method.clone(), url).bearer_auth(&token);
            if let Some(content_type) = content_type {
                request = request.header(reqwest::header::CONTENT_TYPE, content_type);
            }
            for (name, value) in extra_headers {
                request = request.header(*name, *value);
            }
            if let Some(bytes) = body {
                request = request.body(bytes.to_vec());
            }
            let response = request
                .send()
                .await
                .map_err(|e| t!("backup.gdrive.connectFailed", e = e))?;
            if response.status() == StatusCode::UNAUTHORIZED && !force_refresh {
                force_refresh = true;
                continue;
            }
            return Ok(response);
        }
    }

    /// Resolve the target folder: the configured folder id, or the app-marked
    /// `Vanta Backup` folder in My Drive (created on first use).
    async fn ensure_folder(&self) -> Result<String, String> {
        if let Some(cached) = lock_cache(&self.folder_cache).clone() {
            return Ok(cached);
        }
        if !self.folder_id.is_empty() {
            self.verify_folder().await?;
            self.remember_folder(&self.folder_id);
            return Ok(self.folder_id.clone());
        }
        let action = t!("backup.gdrive.resolvingFolder");
        let query = format!(
            "name = '{}' and mimeType = '{}' and trashed = false and appProperties has {{ key='{}' and value='true' }}",
            escape_query(DEFAULT_FOLDER_NAME),
            FOLDER_MIME_TYPE,
            FOLDER_MARKER_KEY
        );
        let files = self.list_all_files(&query).await?;
        if let Some(folder) = files.into_iter().find(|file| !file.id.is_empty()) {
            self.remember_folder(&folder.id);
            return Ok(folder.id);
        }
        let metadata = serde_json::json!({
            "name": DEFAULT_FOLDER_NAME,
            "mimeType": FOLDER_MIME_TYPE,
            "appProperties": { FOLDER_MARKER_KEY: "true" },
        });
        let url = format!(
            "{}?fields=id&supportsAllDrives=true",
            self.endpoints.drive_api
        );
        let response = self
            .send_authorized(
                Method::POST,
                &url,
                Some("application/json; charset=UTF-8"),
                Some(metadata.to_string().as_bytes()),
                &[],
            )
            .await?;
        if !response.status().is_success() {
            return Err(response_error(response, &action).await);
        }
        let created: FileResource = read_json_limited(response, MAX_JSON_BODY_BYTES).await?;
        if created.id.is_empty() {
            return Err(t!("backup.gdrive.missingFolderId"));
        }
        self.remember_folder(&created.id);
        Ok(created.id)
    }

    /// Confirm a configured folder is actually reachable by this app. With the
    /// `drive.file` scope only app-created folders are visible, so an id copied
    /// from the Drive web UI usually 404s here; report that clearly instead of
    /// failing later during upload.
    async fn verify_folder(&self) -> Result<(), String> {
        let url = format!(
            "{}/{}?fields=id,mimeType&supportsAllDrives=true",
            self.endpoints.drive_api, self.folder_id
        );
        let response = self
            .send_authorized(Method::GET, &url, None, None, &[])
            .await?;
        let status = response.status();
        if status == StatusCode::NOT_FOUND {
            return Err(t!("backup.gdrive.folderNotAccessible"));
        }
        if !status.is_success() {
            let action = t!("backup.gdrive.resolvingFolder");
            return Err(response_error(response, &action).await);
        }
        let folder: FileResource = read_json_limited(response, MAX_JSON_BODY_BYTES).await?;
        if folder
            .mime_type
            .as_deref()
            .is_some_and(|mime_type| mime_type != FOLDER_MIME_TYPE)
        {
            return Err(t!("backup.gdrive.folderNotAFolder"));
        }
        Ok(())
    }

    fn remember_folder(&self, id: &str) {
        *lock_cache(&self.folder_cache) = Some(id.to_string());
    }

    async fn list_all_files(&self, query: &str) -> Result<Vec<FileResource>, String> {
        let action = t!("backup.gdrive.listingFiles");
        let mut files = Vec::new();
        let mut page_token: Option<String> = None;
        for _ in 0..MAX_LIST_PAGES {
            let url = drive_list_url(&self.endpoints.drive_api, query, page_token.as_deref());
            let response = self
                .send_authorized(Method::GET, &url, None, None, &[])
                .await?;
            if !response.status().is_success() {
                return Err(response_error(response, &action).await);
            }
            let page: FileListResponse = read_json_limited(response, MAX_JSON_BODY_BYTES).await?;
            files.extend(page.files);
            match page.next_page_token {
                Some(token) if !token.is_empty() => page_token = Some(token),
                _ => return Ok(files),
            }
        }
        Err(t!("backup.gdrive.listTooManyPages"))
    }

    async fn find_file(&self, folder_id: &str, name: &str) -> Result<Option<FileResource>, String> {
        let query = format!(
            "name = '{}' and '{}' in parents and trashed = false",
            escape_query(name),
            escape_query(folder_id)
        );
        let files = self.list_all_files(&query).await?;
        Ok(files
            .into_iter()
            .filter(|file| !file.id.is_empty())
            .max_by(|a, b| a.modified_time.cmp(&b.modified_time)))
    }

    async fn put_named(&self, folder: &str, name: &str, bytes: &[u8]) -> Result<(), String> {
        if !is_safe_file_name(name) {
            return Err(t!("backup.folder.backupInvalidFileName"));
        }
        let existing = self.find_file(folder, name).await?;
        let metadata = upload_metadata(folder, name, existing.as_ref());
        if bytes.len() > MULTIPART_LIMIT {
            return self
                .put_resumable(&metadata, bytes, existing.as_ref())
                .await;
        }
        let action = t!("backup.gdrive.uploadingBackup");
        let boundary = format!("vanta{}", uuid::Uuid::new_v4().simple());
        let body = build_multipart_body(&boundary, &metadata, bytes);
        let content_type = format!("multipart/related; boundary={boundary}");
        let (method, url) = upload_target(
            &self.endpoints.drive_upload_api,
            existing.as_ref(),
            "multipart",
        );
        let response = self
            .send_authorized(method, &url, Some(&content_type), Some(&body), &[])
            .await?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(response_error(response, &action).await)
        }
    }

    async fn put_resumable(
        &self,
        metadata: &str,
        bytes: &[u8],
        existing: Option<&FileResource>,
    ) -> Result<(), String> {
        let action = t!("backup.gdrive.uploadingBackup");
        let (method, url) = upload_target(&self.endpoints.drive_upload_api, existing, "resumable");
        let length = bytes.len().to_string();
        let headers = [
            ("X-Upload-Content-Type", "application/octet-stream"),
            ("X-Upload-Content-Length", length.as_str()),
        ];
        let response = self
            .send_authorized(
                method,
                &url,
                Some("application/json; charset=UTF-8"),
                Some(metadata.as_bytes()),
                &headers,
            )
            .await?;
        let status = response.status();
        if !status.is_success() {
            return Err(response_error(response, &action).await);
        }
        let location = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .map(str::to_string)
            .ok_or_else(|| t!("backup.gdrive.missingUploadLocation"))?;
        let response = self
            .send_authorized(
                Method::PUT,
                &location,
                Some("application/octet-stream"),
                Some(bytes),
                &[],
            )
            .await?;
        if response.status().is_success() {
            Ok(())
        } else {
            Err(response_error(response, &action).await)
        }
    }

    async fn get_named(&self, name: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
        if !is_safe_file_name(name) {
            return Err(t!("backup.folder.backupInvalidFileName"));
        }
        let action = t!("backup.gdrive.downloadingBackup");
        let folder = self.ensure_folder().await?;
        let file = self
            .find_file(&folder, name)
            .await?
            .ok_or_else(|| t!("backup.folder.backupFileNotFoundName", name = name))?;
        if let Some(size) = file
            .size
            .as_deref()
            .and_then(|value| value.parse::<u64>().ok())
        {
            if size > max_bytes as u64 {
                return Err(t!("backup.common.remoteBackupTooLarge"));
            }
        }
        let url = format!(
            "{}/{}?alt=media&supportsAllDrives=true",
            self.endpoints.drive_api, file.id
        );
        let response = self
            .send_authorized(Method::GET, &url, None, None, &[])
            .await?;
        let status = response.status();
        if status == StatusCode::NOT_FOUND {
            return Err(t!("backup.folder.backupFileNotFoundName", name = name));
        }
        if !status.is_success() {
            return Err(response_error(response, &action).await);
        }
        read_response_limited(response, max_bytes).await
    }

    async fn delete_named(&self, folder: &str, name: &str) -> Result<(), String> {
        if !is_safe_file_name(name) {
            return Err(t!("backup.folder.backupInvalidFileName"));
        }
        let Some(file) = self.find_file(folder, name).await? else {
            return Ok(());
        };
        self.delete_by_id(&file.id).await
    }

    async fn delete_by_id(&self, id: &str) -> Result<(), String> {
        let action = t!("backup.gdrive.deletingBackup");
        let url = format!("{}/{}?supportsAllDrives=true", self.endpoints.drive_api, id);
        let response = self
            .send_authorized(Method::DELETE, &url, None, None, &[])
            .await?;
        let status = response.status();
        if status.is_success() || status == StatusCode::NOT_FOUND {
            Ok(())
        } else {
            Err(response_error(response, &action).await)
        }
    }
}

#[async_trait]
impl BackupStore for GDriveStore {
    async fn probe(&self) -> Result<(), String> {
        let folder = self.ensure_folder().await?;
        let probe_name = format!(
            "vanta-probe-{}.tmp",
            &uuid::Uuid::new_v4().simple().to_string()[..8]
        );
        self.put_named(&folder, &probe_name, b"ok").await?;
        if let Err(err) = self.delete_named(&folder, &probe_name).await {
            eprintln!("[vanta] failed to delete Google Drive probe file: {err}");
        }
        Ok(())
    }

    async fn list(&self) -> Result<Vec<String>, String> {
        let folder = self.ensure_folder().await?;
        let files = self.list_all_files(&children_query(&folder)).await?;
        let mut seen = std::collections::HashSet::new();
        Ok(files
            .into_iter()
            .map(|file| file.name)
            .filter(|name| is_safe_file_name(name) && seen.insert(name.clone()))
            .collect())
    }

    async fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let folder = self.ensure_folder().await?;
        self.put_named(&folder, name, bytes).await
    }

    async fn get(&self, name: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
        self.get_named(name, max_bytes).await
    }

    async fn delete(&self, name: &str) -> Result<(), String> {
        let folder = self.ensure_folder().await?;
        self.delete_named(&folder, name).await
    }

    async fn delete_many(&self, names: &[String]) -> usize {
        if names.is_empty() {
            return 0;
        }
        let Ok(folder) = self.ensure_folder().await else {
            return 0;
        };
        let Ok(files) = self.list_all_files(&children_query(&folder)).await else {
            return 0;
        };
        let mut by_name: HashMap<String, Vec<String>> = HashMap::new();
        for file in files {
            if !file.id.is_empty() {
                by_name.entry(file.name).or_default().push(file.id);
            }
        }
        let mut pruned = 0usize;
        for name in names {
            let Some(ids) = by_name.get(name) else {
                pruned += 1;
                continue;
            };
            let mut all_deleted = true;
            for id in ids {
                if self.delete_by_id(id).await.is_err() {
                    all_deleted = false;
                }
            }
            if all_deleted {
                pruned += 1;
            }
        }
        pruned
    }
}

fn upload_metadata(folder: &str, name: &str, existing: Option<&FileResource>) -> String {
    if existing.is_some() {
        "{}".to_string()
    } else {
        serde_json::json!({ "name": name, "parents": [folder] }).to_string()
    }
}

fn upload_target(
    upload_api: &str,
    existing: Option<&FileResource>,
    upload_type: &str,
) -> (Method, String) {
    match existing {
        Some(file) => (
            Method::PATCH,
            format!(
                "{upload_api}/{}?uploadType={upload_type}&supportsAllDrives=true&fields=id",
                file.id
            ),
        ),
        None => (
            Method::POST,
            format!("{upload_api}?uploadType={upload_type}&supportsAllDrives=true&fields=id"),
        ),
    }
}

fn drive_list_url(base: &str, query: &str, page_token: Option<&str>) -> String {
    let mut url = Url::parse(base).expect("valid Google Drive API URL");
    {
        let mut pairs = url.query_pairs_mut();
        pairs
            .append_pair("q", query)
            .append_pair("fields", "nextPageToken,files(id,name,size,modifiedTime)")
            .append_pair("pageSize", "1000")
            .append_pair("supportsAllDrives", "true")
            .append_pair("includeItemsFromAllDrives", "true");
        if let Some(token) = page_token {
            pairs.append_pair("pageToken", token);
        }
    }
    url.to_string()
}

/// Escape single-quoted values in Drive `files.list` queries.
pub(crate) fn escape_query(value: &str) -> String {
    let mut escaped = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => escaped.push_str("\\\\"),
            '\'' => escaped.push_str("\\'"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

/// Build a `multipart/related` request body: JSON metadata part + media part.
pub(crate) fn build_multipart_body(boundary: &str, metadata_json: &str, bytes: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(bytes.len() + metadata_json.len() + boundary.len() * 3 + 128);
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(b"Content-Type: application/json; charset=UTF-8\r\n\r\n");
    body.extend_from_slice(metadata_json.as_bytes());
    body.extend_from_slice(b"\r\n");
    body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
    body.extend_from_slice(b"Content-Type: application/octet-stream\r\n\r\n");
    body.extend_from_slice(bytes);
    body.extend_from_slice(b"\r\n");
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    body
}

fn truncate_detail(value: &str) -> String {
    let trimmed = value.trim();
    let mut out: String = trimmed.chars().take(DETAIL_MAX_CHARS).collect();
    if trimmed.chars().count() > DETAIL_MAX_CHARS {
        out.push('…');
    }
    out
}

/// Translate a token endpoint error body into a localized message.
pub(crate) fn token_error_message(body: &str, status: StatusCode) -> String {
    #[derive(Deserialize)]
    struct TokenErrorBody {
        #[serde(default)]
        error: Option<String>,
        #[serde(default)]
        error_description: Option<String>,
    }
    let parsed: Option<TokenErrorBody> = serde_json::from_str(body).ok();
    let error = parsed
        .as_ref()
        .and_then(|item| item.error.clone())
        .unwrap_or_default();
    if error == "invalid_grant" {
        return t!("backup.gdrive.sessionExpired");
    }
    let detail = parsed
        .and_then(|item| item.error_description.or(item.error))
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
    t!(
        "backup.gdrive.authFailed",
        detail = truncate_detail(&detail)
    )
}

fn drive_error_message(body: &str) -> String {
    #[derive(Deserialize)]
    struct DriveErrorBody {
        #[serde(default)]
        error: Option<DriveError>,
    }
    #[derive(Deserialize)]
    struct DriveError {
        #[serde(default)]
        message: Option<String>,
        #[serde(default)]
        errors: Option<Vec<DriveErrorDetail>>,
        #[serde(default)]
        status: Option<String>,
    }
    #[derive(Deserialize)]
    struct DriveErrorDetail {
        #[serde(default)]
        reason: Option<String>,
    }
    let Ok(parsed) = serde_json::from_str::<DriveErrorBody>(body) else {
        return truncate_detail(body);
    };
    let Some(error) = parsed.error else {
        return truncate_detail(body);
    };
    let mut parts: Vec<String> = Vec::new();
    if let Some(message) = error.message.filter(|value| !value.trim().is_empty()) {
        parts.push(message);
    }
    if let Some(reason) = error
        .errors
        .and_then(|list| list.into_iter().find_map(|detail| detail.reason))
        .filter(|value| !value.is_empty())
    {
        parts.push(reason);
    }
    if parts.is_empty() {
        if let Some(status) = error.status.filter(|value| !value.is_empty()) {
            parts.push(status);
        }
    }
    truncate_detail(&parts.join(" / "))
}

async fn response_error(response: reqwest::Response, action: &str) -> String {
    let status = response.status();
    let body = read_error_body_limited(response).await;
    let detail = drive_error_message(&body);
    let lower = body.to_ascii_lowercase();
    match status {
        StatusCode::UNAUTHORIZED => t!("backup.gdrive.authFailed", detail = detail),
        StatusCode::TOO_MANY_REQUESTS => t!("backup.gdrive.rateLimited"),
        StatusCode::FORBIDDEN
            if lower.contains("ratelimitexceeded")
                || lower.contains("userratelimitexceeded")
                || lower.contains("dailylimitexceeded") =>
        {
            t!("backup.gdrive.rateLimited")
        }
        StatusCode::FORBIDDEN => t!("backup.gdrive.accessDenied", detail = detail),
        StatusCode::NOT_FOUND => t!("backup.gdrive.notFound", action = action),
        _ => t!(
            "backup.gdrive.requestFailed",
            action = action,
            detail = format!("HTTP {}: {}", status.as_u16(), detail)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_json_and_raw_secrets() {
        let parsed = parse_secret(r#"{"refreshToken":" rt ","clientSecret":"cs"}"#).unwrap();
        assert_eq!(parsed.refresh_token, "rt");
        assert_eq!(parsed.client_secret, "cs");
        let raw = parse_secret("rt").unwrap();
        assert_eq!(raw.refresh_token, "rt");
        assert!(raw.client_secret.is_empty());
        assert!(parse_secret("  ").is_err());
        assert!(parse_secret(r#"{"refreshToken":""}"#).is_err());
        assert!(parse_secret("{not json").is_err());
    }

    #[test]
    fn escapes_single_quotes_in_drive_queries() {
        assert_eq!(escape_query("a'b\\c"), "a\\'b\\\\c");
        assert_eq!(escape_query("plain_name-1.json"), "plain_name-1.json");
    }

    #[test]
    fn builds_multipart_related_body() {
        let body = build_multipart_body("BOUND", r#"{"name":"x"}"#, b"payload");
        let text = String::from_utf8_lossy(&body);
        assert!(text.starts_with("--BOUND\r\nContent-Type: application/json"));
        assert!(text.contains("\r\n\r\n{\"name\":\"x\"}\r\n--BOUND\r\n"));
        assert!(text.contains("Content-Type: application/octet-stream\r\n\r\npayload\r\n"));
        assert!(text.ends_with("--BOUND--\r\n"));
    }

    #[test]
    fn validates_ids_and_client_ids() {
        assert!(is_valid_folder_id("1AbC-_xyz"));
        assert!(!is_valid_folder_id("bad id"));
        assert!(!is_valid_folder_id(""));
        assert!(is_valid_client_id("123.apps.googleusercontent.com"));
        assert!(!is_valid_client_id("bad id"));
    }

    #[test]
    fn maps_token_and_drive_errors() {
        let expired = token_error_message(
            r#"{"error":"invalid_grant","error_description":"Token has been expired or revoked."}"#,
            StatusCode::BAD_REQUEST,
        );
        assert!(expired.contains("授权"));
        let other = token_error_message(r#"{"error":"invalid_client"}"#, StatusCode::UNAUTHORIZED);
        assert!(other.contains("invalid_client"));
        let detail = drive_error_message(
            r#"{"error":{"message":"File not found","errors":[{"reason":"notFound"}]}}"#,
        );
        assert_eq!(detail, "File not found / notFound");
    }

    #[test]
    fn rejects_invalid_configuration() {
        assert!(GDriveStore::new("", "", "", "rt").is_err());
        assert!(GDriveStore::new("", "cid", "", "").is_err());
        assert!(GDriveStore::new("bad id", "cid", "", "rt").is_err());
    }

    use std::sync::{Arc, Mutex as StdMutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    async fn fake_response(body: Vec<u8>, with_content_length: bool) -> reqwest::Response {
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
    async fn bounds_gdrive_metadata_and_error_bodies() {
        for with_content_length in [true, false] {
            let response = fake_response(vec![b'x'; 256], with_content_length).await;
            assert!(read_body_limited(response, 64).await.is_err());

            let response = fake_response(vec![b'x'; 256], with_content_length).await;
            assert!(read_json_limited::<serde_json::Value>(response, 64)
                .await
                .is_err());

            let response =
                fake_response(vec![b'x'; MAX_ERROR_BODY_BYTES + 1], with_content_length).await;
            assert!(read_error_body_limited(response).await.is_empty());
        }

        let response = fake_response(br#"{"ok":true}"#.to_vec(), true).await;
        let value: serde_json::Value = read_json_limited(response, 64).await.unwrap();
        assert_eq!(value["ok"], true);

        let response = fake_response(vec![b'x'; MAX_ERROR_BODY_BYTES + 1], false).await;
        let err = response_error(response, "test").await;
        assert!(err.len() < 1024);
    }

    #[derive(Default)]
    struct FakeDriveState {
        files: Vec<FakeFile>,
        next_id: u32,
        token_requests: u32,
        fail_next_unauthorized: bool,
        fail_next_rate_limit: bool,
        port: u16,
        next_upload: u32,
        pending_uploads: HashMap<String, PendingUpload>,
        extra_headers: Vec<(String, String)>,
        file_get_requests: u32,
    }

    struct PendingUpload {
        file_id: Option<String>,
        metadata: serde_json::Value,
    }

    struct FakeFile {
        id: String,
        name: String,
        parents: String,
        bytes: Vec<u8>,
        mime_type: String,
    }

    struct FakeDrive {
        port: u16,
        state: Arc<StdMutex<FakeDriveState>>,
    }

    impl FakeDrive {
        async fn start() -> Self {
            let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let state = Arc::new(StdMutex::new(FakeDriveState {
                port,
                ..FakeDriveState::default()
            }));
            let server_state = Arc::clone(&state);
            tokio::spawn(async move {
                while let Ok((stream, _)) = listener.accept().await {
                    let state = Arc::clone(&server_state);
                    tokio::spawn(async move {
                        let _ = handle_fake_connection(stream, state).await;
                    });
                }
            });
            Self { port, state }
        }

        fn endpoints(&self) -> GDriveEndpoints {
            GDriveEndpoints {
                token: format!("http://127.0.0.1:{}/token", self.port),
                drive_api: format!("http://127.0.0.1:{}/drive/v3/files", self.port),
                drive_upload_api: format!("http://127.0.0.1:{}/upload/drive/v3/files", self.port),
            }
        }

        fn store(&self, refresh_token: &str) -> GDriveStore {
            GDriveStore::new("", "test-client", "", refresh_token)
                .unwrap()
                .with_endpoints(self.endpoints())
        }
    }

    struct FakeRequest {
        method: String,
        path: String,
        query: Vec<(String, String)>,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    }

    async fn read_fake_request(stream: &mut TcpStream) -> std::io::Result<FakeRequest> {
        let mut buffer = Vec::new();
        let mut chunk = [0u8; 4096];
        let header_end;
        loop {
            let count = stream.read(&mut chunk).await?;
            if count == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "connection closed",
                ));
            }
            buffer.extend_from_slice(&chunk[..count]);
            if let Some(pos) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                header_end = pos + 4;
                break;
            }
        }
        let header_text = String::from_utf8_lossy(&buffer[..header_end]).to_string();
        let mut lines = header_text.split("\r\n");
        let request_line = lines.next().unwrap_or("");
        let mut parts = request_line.split_whitespace();
        let method = parts.next().unwrap_or("").to_string();
        let target = parts.next().unwrap_or("/").to_string();
        let (path, query_text) = target.split_once('?').unwrap_or((target.as_str(), ""));
        let query = url::form_urlencoded::parse(query_text.as_bytes())
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect::<Vec<_>>();
        let mut headers = Vec::new();
        for line in lines {
            if let Some((name, value)) = line.split_once(':') {
                headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
            }
        }
        let content_length = headers
            .iter()
            .find(|(name, _)| name == "content-length")
            .and_then(|(_, value)| value.parse::<usize>().ok())
            .unwrap_or(0);
        let mut body = buffer[header_end..].to_vec();
        while body.len() < content_length {
            let count = stream.read(&mut chunk).await?;
            if count == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..count]);
        }
        body.truncate(content_length);
        Ok(FakeRequest {
            method,
            path: path.to_string(),
            query,
            headers,
            body,
        })
    }

    async fn handle_fake_connection(
        mut stream: TcpStream,
        state: Arc<StdMutex<FakeDriveState>>,
    ) -> std::io::Result<()> {
        let request = read_fake_request(&mut stream).await?;
        let (status, content_type, body) = fake_route(&request, &state);
        let extra_headers = std::mem::take(&mut state.lock().unwrap().extra_headers);
        let mut header = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n",
            body.len()
        );
        for (name, value) in extra_headers {
            header.push_str(&format!("{name}: {value}\r\n"));
        }
        header.push_str("\r\n");
        stream.write_all(header.as_bytes()).await?;
        stream.write_all(&body).await?;
        stream.flush().await
    }

    fn query_param<'a>(request: &'a FakeRequest, key: &str) -> Option<&'a str> {
        request
            .query
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }

    fn json_response(status: &str, value: serde_json::Value) -> (String, String, Vec<u8>) {
        (
            status.to_string(),
            "application/json".to_string(),
            value.to_string().into_bytes(),
        )
    }

    fn file_json(file: &FakeFile) -> serde_json::Value {
        serde_json::json!({
            "id": file.id,
            "name": file.name,
            "size": file.bytes.len().to_string(),
            "modifiedTime": "2026-01-01T00:00:00Z",
            "mimeType": file.mime_type,
        })
    }

    fn extract_query_value(query: &str, prefix: &str) -> Option<String> {
        let start = query.find(prefix)? + prefix.len();
        let mut value = String::new();
        let mut chars = query[start..].chars();
        while let Some(ch) = chars.next() {
            match ch {
                '\\' => {
                    if let Some(next) = chars.next() {
                        value.push(next);
                    }
                }
                '\'' => return Some(value),
                _ => value.push(ch),
            }
        }
        None
    }

    fn extract_parent(query: &str) -> Option<String> {
        let end = query.find("' in parents")?;
        let start = query[..end].rfind('\'')?;
        Some(query[start + 1..end].to_string())
    }

    fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        haystack
            .windows(needle.len())
            .position(|window| window == needle)
    }

    fn parse_multipart(content_type: &str, body: &[u8]) -> (String, Vec<u8>) {
        let boundary = content_type
            .split("boundary=")
            .nth(1)
            .unwrap_or("")
            .trim()
            .to_string();
        let delimiter = format!("--{boundary}");
        let metadata_start = find_subslice(body, b"\r\n\r\n")
            .map(|pos| pos + 4)
            .unwrap_or(0);
        let separator = format!("\r\n{delimiter}\r\n");
        let metadata_end = find_subslice(body, separator.as_bytes()).unwrap_or(body.len());
        let metadata = String::from_utf8_lossy(&body[metadata_start..metadata_end]).to_string();
        let second_part_start = (metadata_end + separator.len()).min(body.len());
        let media_start = find_subslice(&body[second_part_start..], b"\r\n\r\n")
            .map(|pos| second_part_start + pos + 4)
            .unwrap_or(body.len());
        let closing = format!("\r\n{delimiter}--");
        let media_end = find_subslice(&body[media_start..], closing.as_bytes())
            .map(|pos| media_start + pos)
            .unwrap_or(body.len());
        (metadata, body[media_start..media_end].to_vec())
    }

    fn create_file(
        state: &mut FakeDriveState,
        metadata: &serde_json::Value,
        bytes: Vec<u8>,
    ) -> String {
        state.next_id += 1;
        let id = format!("id{}", state.next_id);
        let name = metadata["name"].as_str().unwrap_or("").to_string();
        let parents = metadata["parents"]
            .as_array()
            .and_then(|values| values.first())
            .and_then(|value| value.as_str())
            .unwrap_or("")
            .to_string();
        let mime_type = metadata["mimeType"]
            .as_str()
            .unwrap_or("application/octet-stream")
            .to_string();
        state.files.push(FakeFile {
            id: id.clone(),
            name,
            parents,
            bytes,
            mime_type,
        });
        id
    }

    fn fake_route(
        request: &FakeRequest,
        state: &Arc<StdMutex<FakeDriveState>>,
    ) -> (String, String, Vec<u8>) {
        if request.method == "POST" && request.path == "/token" {
            let mut guard = state.lock().unwrap();
            guard.token_requests += 1;
            let token = format!("token-{}", guard.token_requests);
            return json_response(
                "200 OK",
                serde_json::json!({ "access_token": token, "expires_in": 3600 }),
            );
        }
        let mut guard = state.lock().unwrap();
        if guard.fail_next_unauthorized {
            guard.fail_next_unauthorized = false;
            return json_response(
                "401 Unauthorized",
                serde_json::json!({ "error": { "message": "Invalid Credentials" } }),
            );
        }
        if guard.fail_next_rate_limit {
            guard.fail_next_rate_limit = false;
            return json_response(
                "429 Too Many Requests",
                serde_json::json!({ "error": { "message": "Rate Limit Exceeded" } }),
            );
        }
        let path = request.path.as_str();
        let upload_type = query_param(request, "uploadType").unwrap_or("");
        if upload_type == "resumable"
            && request.method == "POST"
            && path == "/upload/drive/v3/files"
        {
            let metadata: serde_json::Value =
                serde_json::from_slice(&request.body).unwrap_or_default();
            guard.next_upload += 1;
            let token = format!("up{}", guard.next_upload);
            let port = guard.port;
            guard.pending_uploads.insert(
                token.clone(),
                PendingUpload {
                    file_id: None,
                    metadata,
                },
            );
            guard.extra_headers.push((
                "Location".to_string(),
                format!("http://127.0.0.1:{port}/resumable/{token}"),
            ));
            return json_response("200 OK", serde_json::json!({}));
        }
        if upload_type == "resumable"
            && request.method == "PATCH"
            && path.starts_with("/upload/drive/v3/files/")
        {
            let file_id = path
                .trim_start_matches("/upload/drive/v3/files/")
                .to_string();
            let metadata: serde_json::Value =
                serde_json::from_slice(&request.body).unwrap_or_default();
            guard.next_upload += 1;
            let token = format!("up{}", guard.next_upload);
            let port = guard.port;
            guard.pending_uploads.insert(
                token.clone(),
                PendingUpload {
                    file_id: Some(file_id),
                    metadata,
                },
            );
            guard.extra_headers.push((
                "Location".to_string(),
                format!("http://127.0.0.1:{port}/resumable/{token}"),
            ));
            return json_response("200 OK", serde_json::json!({}));
        }
        if request.method == "PUT" && path.starts_with("/resumable/") {
            let token = path.trim_start_matches("/resumable/").to_string();
            let Some(pending) = guard.pending_uploads.remove(&token) else {
                return json_response(
                    "404 Not Found",
                    serde_json::json!({ "error": { "message": "Unknown upload" } }),
                );
            };
            let id = match pending.file_id {
                Some(id) => {
                    if let Some(file) = guard.files.iter_mut().find(|file| file.id == id) {
                        file.bytes = request.body.clone();
                    }
                    id
                }
                None => create_file(&mut guard, &pending.metadata, request.body.clone()),
            };
            return json_response("200 OK", serde_json::json!({ "id": id }));
        }
        if request.method == "GET" && path == "/drive/v3/files" {
            let query = query_param(request, "q").unwrap_or("");
            if query.contains("mimeType = 'application/vnd.google-apps.folder'") {
                let files: Vec<_> = guard
                    .files
                    .iter()
                    .filter(|file| file.name == "Vanta Backup" && file.parents.is_empty())
                    .map(file_json)
                    .collect();
                return json_response("200 OK", serde_json::json!({ "files": files }));
            }
            let name = extract_query_value(query, "name = '");
            let parent = extract_parent(query);
            let matching: Vec<_> = guard
                .files
                .iter()
                .filter(|file| {
                    parent
                        .as_deref()
                        .map_or(true, |value| file.parents == value)
                })
                .filter(|file| name.as_deref().map_or(true, |value| file.name == value))
                .collect();
            let mut response = serde_json::json!({ "files": Vec::<serde_json::Value>::new() });
            if name.is_none() {
                // Paginate plain folder listings two at a time to exercise pageToken handling.
                let start = query_param(request, "pageToken")
                    .and_then(|token| token.parse::<usize>().ok())
                    .unwrap_or(0);
                let files: Vec<_> = matching
                    .iter()
                    .skip(start)
                    .take(2)
                    .map(|file| file_json(file))
                    .collect();
                response["files"] = serde_json::Value::Array(files);
                if start + 2 < matching.len() {
                    response["nextPageToken"] = serde_json::Value::String((start + 2).to_string());
                }
            } else {
                response["files"] =
                    serde_json::Value::Array(matching.iter().map(|file| file_json(file)).collect());
            }
            return json_response("200 OK", response);
        }
        if request.method == "POST" && path == "/drive/v3/files" {
            let metadata: serde_json::Value =
                serde_json::from_slice(&request.body).unwrap_or_default();
            let id = create_file(&mut guard, &metadata, Vec::new());
            return json_response("200 OK", serde_json::json!({ "id": id }));
        }
        if request.method == "POST" && path == "/upload/drive/v3/files" {
            let content_type = request
                .headers
                .iter()
                .find(|(name, _)| name == "content-type")
                .map(|(_, value)| value.as_str())
                .unwrap_or("");
            let (metadata, media) = parse_multipart(content_type, &request.body);
            let metadata: serde_json::Value = serde_json::from_str(&metadata).unwrap_or_default();
            let id = create_file(&mut guard, &metadata, media);
            return json_response("200 OK", serde_json::json!({ "id": id }));
        }
        if request.method == "PATCH" && path.starts_with("/upload/drive/v3/files/") {
            let id = path
                .trim_start_matches("/upload/drive/v3/files/")
                .to_string();
            let content_type = request
                .headers
                .iter()
                .find(|(name, _)| name == "content-type")
                .map(|(_, value)| value.as_str())
                .unwrap_or("");
            let (_, media) = parse_multipart(content_type, &request.body);
            if let Some(file) = guard.files.iter_mut().find(|file| file.id == id) {
                file.bytes = media;
                return json_response("200 OK", serde_json::json!({ "id": id }));
            }
            return json_response(
                "404 Not Found",
                serde_json::json!({ "error": { "message": "File not found" } }),
            );
        }
        if request.method == "GET"
            && path.starts_with("/drive/v3/files/")
            && query_param(request, "alt").map_or(false, |value| value == "media")
        {
            let id = path.trim_start_matches("/drive/v3/files/");
            if let Some(file) = guard.files.iter().find(|file| file.id == id) {
                return (
                    "200 OK".to_string(),
                    "application/octet-stream".to_string(),
                    file.bytes.clone(),
                );
            }
            return json_response(
                "404 Not Found",
                serde_json::json!({ "error": { "message": "File not found" } }),
            );
        }
        if request.method == "GET" && path.starts_with("/drive/v3/files/") {
            guard.file_get_requests += 1;
            let id = path.trim_start_matches("/drive/v3/files/");
            if let Some(file) = guard.files.iter().find(|file| file.id == id) {
                return json_response("200 OK", file_json(file));
            }
            return json_response(
                "404 Not Found",
                serde_json::json!({ "error": { "message": "File not found" } }),
            );
        }
        if request.method == "DELETE" && path.starts_with("/drive/v3/files/") {
            let id = path.trim_start_matches("/drive/v3/files/");
            let before = guard.files.len();
            guard.files.retain(|file| file.id != id);
            if guard.files.len() < before {
                return (
                    "204 No Content".to_string(),
                    "application/json".to_string(),
                    Vec::new(),
                );
            }
            return json_response(
                "404 Not Found",
                serde_json::json!({ "error": { "message": "File not found" } }),
            );
        }
        json_response(
            "404 Not Found",
            serde_json::json!({ "error": { "message": "Unknown route" } }),
        )
    }

    #[tokio::test]
    async fn custom_folder_not_reachable_returns_clear_error() {
        let fake = FakeDrive::start().await;
        let store = GDriveStore::new("folder-not-mine", "test-client", "", "rt-missing")
            .unwrap()
            .with_endpoints(fake.endpoints());
        let err = store.probe().await.unwrap_err();
        assert!(err.contains("备份目录"), "unexpected error: {err}");
    }

    #[tokio::test]
    async fn custom_folder_pointing_at_file_is_rejected() {
        let fake = FakeDrive::start().await;
        {
            let mut state = fake.state.lock().unwrap();
            state.files.push(FakeFile {
                id: "a-file".to_string(),
                name: "notes.txt".to_string(),
                parents: String::new(),
                bytes: b"hi".to_vec(),
                mime_type: "text/plain".to_string(),
            });
        }
        let store = GDriveStore::new("a-file", "test-client", "", "rt-file")
            .unwrap()
            .with_endpoints(fake.endpoints());
        let err = store.probe().await.unwrap_err();
        assert!(err.contains("不是文件夹"), "unexpected error: {err}");
    }

    #[tokio::test]
    async fn custom_folder_is_verified_once_and_used() {
        let fake = FakeDrive::start().await;
        {
            let mut state = fake.state.lock().unwrap();
            state.files.push(FakeFile {
                id: "my-folder".to_string(),
                name: "My Backup".to_string(),
                parents: String::new(),
                bytes: Vec::new(),
                mime_type: "application/vnd.google-apps.folder".to_string(),
            });
        }
        let store = GDriveStore::new("my-folder", "test-client", "", "rt-custom")
            .unwrap()
            .with_endpoints(fake.endpoints());
        store.probe().await.unwrap();
        store.list().await.unwrap();
        store.put("snapshot.json", b"payload").await.unwrap();

        let state = fake.state.lock().unwrap();
        assert_eq!(state.file_get_requests, 1);
        assert!(state
            .files
            .iter()
            .any(|file| file.name == "snapshot.json" && file.parents == "my-folder"));
    }

    #[tokio::test]
    async fn store_round_trip_against_fake_drive() {
        let fake = FakeDrive::start().await;
        let store = fake.store("rt-roundtrip");

        store.probe().await.unwrap();
        {
            let state = fake.state.lock().unwrap();
            assert!(state.files.iter().any(|file| file.name == "Vanta Backup"));
            assert_eq!(state.files.len(), 1);
        }

        let name = "vanta-backup_dev1_1700000000000_rev1.json";
        store.put(name, b"first").await.unwrap();
        store.put(name, b"second").await.unwrap();
        assert_eq!(store.list().await.unwrap(), vec![name.to_string()]);
        assert_eq!(store.get(name, 1024).await.unwrap(), b"second");
        assert!(store.get(name, 2).await.unwrap_err().contains("大小上限"));

        // Duplicate names in the folder collapse to one list() entry.
        {
            let mut state = fake.state.lock().unwrap();
            let folder = state
                .files
                .iter()
                .find(|file| file.name == "Vanta Backup")
                .unwrap()
                .id
                .clone();
            state.next_id += 1;
            let id = format!("id{}", state.next_id);
            state.files.push(FakeFile {
                id,
                name: name.to_string(),
                parents: folder,
                bytes: b"dup".to_vec(),
                mime_type: "application/json".to_string(),
            });
        }
        assert_eq!(store.list().await.unwrap(), vec![name.to_string()]);

        store.delete(name).await.unwrap();
        store.delete(name).await.unwrap();
        assert!(store.list().await.unwrap().is_empty());

        // Batched retention resolves all names from a single folder listing.
        store
            .put("vanta-backup_dev1_1_rev1.json", b"a")
            .await
            .unwrap();
        store
            .put("vanta-backup_dev1_2_rev1.json", b"b")
            .await
            .unwrap();
        let pruned = store
            .delete_many(&[
                "vanta-backup_dev1_1_rev1.json".to_string(),
                "vanta-backup_dev1_2_rev1.json".to_string(),
                "vanta-backup_dev1_3_rev1.json".to_string(),
            ])
            .await;
        assert_eq!(pruned, 3);
        assert!(store.list().await.unwrap().is_empty());
        assert_eq!(fake.state.lock().unwrap().token_requests, 1);
    }

    #[tokio::test]
    async fn store_uses_resumable_upload_for_large_files_and_paginates_lists() {
        let fake = FakeDrive::start().await;
        let store = fake.store("rt-large");
        let big = vec![b'x'; MULTIPART_LIMIT + 1];
        let big_name = "vanta-backup_dev1_999_rev1.json";
        store.put(big_name, &big).await.unwrap();
        assert_eq!(store.get(big_name, big.len()).await.unwrap(), big);

        for index in 0..3 {
            store
                .put(&format!("vanta-backup_dev2_{index}_rev1.json"), b"x")
                .await
                .unwrap();
        }
        let listed = store.list().await.unwrap();
        assert_eq!(listed.len(), 4);
        assert!(listed.contains(&big_name.to_string()));
    }

    #[tokio::test]
    async fn store_refreshes_token_after_unauthorized_and_maps_rate_limit() {
        let fake = FakeDrive::start().await;
        let store = fake.store("rt-retry");
        fake.state.lock().unwrap().fail_next_unauthorized = true;
        assert!(store.list().await.unwrap().is_empty());
        assert_eq!(fake.state.lock().unwrap().token_requests, 2);

        fake.state.lock().unwrap().fail_next_rate_limit = true;
        let err = store.list().await.unwrap_err();
        assert!(err.contains("频繁"));
    }
}
