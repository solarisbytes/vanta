pub mod config;
pub mod crypto;
pub mod folder;
pub mod gdrive;
pub mod gdrive_auth;
pub mod models;
pub mod s3;
pub mod service;
pub mod webdav;

use crate::t;
use async_trait::async_trait;
use config::BackendConfig;
use std::path::Path;
use std::time::Duration;
use url::Url;

#[async_trait]
pub trait BackupStore: Send + Sync {
    /// Connectivity / auth / write check. Light side effects (a probe file) are
    /// allowed; the target directory does not have to exist beforehand.
    async fn probe(&self) -> Result<(), String>;

    /// Plain file names in the target directory, unordered. A missing directory
    /// or prefix yields an empty list rather than an error. Implementations
    /// filter temp/conflict files and resolve iCloud `.icloud` placeholders.
    async fn list(&self) -> Result<Vec<String>, String>;

    /// Write an object (overwrite allowed). Implicitly creates the target
    /// directory/prefix and must be atomic for a single object.
    async fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String>;

    /// Read an object with a hard `max_bytes` limit enforced while streaming.
    async fn get(&self, name: &str, max_bytes: usize) -> Result<Vec<u8>, String>;

    /// Delete an object. Missing objects are treated as success (idempotent).
    async fn delete(&self, name: &str) -> Result<(), String>;

    /// Batch delete; returns how many names were removed (missing names count as
    /// success, matching `delete`). Backends with expensive per-object lookups
    /// can override this to resolve all names in one listing call.
    async fn delete_many(&self, names: &[String]) -> usize {
        let mut pruned = 0usize;
        for name in names {
            if self.delete(name).await.is_ok() {
                pruned += 1;
            }
        }
        pruned
    }
}

/// Build a stateless store snapshot for one backend configuration.
pub fn store_from_config(
    backend: &BackendConfig,
    secret: &str,
    app_data_dir: &Path,
) -> Result<Box<dyn BackupStore>, String> {
    match backend {
        BackendConfig::WebDav {
            server_url,
            username,
            remote_path,
        } => {
            if server_url.trim().is_empty() {
                return Err(t!("backup.common.saveWebdavUrlFirst"));
            }
            let client = webdav::WebDavClient::new(server_url, username, secret, remote_path)?;
            Ok(Box::new(client))
        }
        BackendConfig::Folder { path } => {
            let store = folder::FolderStore::new(path, app_data_dir)?;
            Ok(Box::new(store))
        }
        BackendConfig::S3 {
            endpoint,
            region,
            bucket,
            prefix,
            access_key_id,
            addressing_style,
        } => {
            if secret.is_empty() {
                return Err(t!("backup.common.saveS3SecretKeyFirst"));
            }
            let store = s3::S3Store::new(
                endpoint,
                region,
                bucket,
                prefix,
                access_key_id,
                secret,
                *addressing_style,
            )?;
            Ok(Box::new(store))
        }
        BackendConfig::GDrive {
            folder_id,
            client_id,
            ..
        } => {
            let secret = gdrive::parse_secret(secret)?;
            let client_id = if client_id.trim().is_empty() {
                gdrive::default_client_id().to_string()
            } else {
                client_id.trim().to_string()
            };
            let client_secret = if !secret.client_secret.trim().is_empty() {
                secret.client_secret.trim()
            } else {
                gdrive::default_client_secret()
            };
            let store = gdrive::GDriveStore::new(
                folder_id,
                &client_id,
                client_secret,
                &secret.refresh_token,
            )?;
            Ok(Box::new(store))
        }
    }
}

/// Safe snapshot object names: ASCII alphanumerics plus `- _ .`, no `..`.
pub fn is_safe_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && !name.contains("..")
}

/// Returns true when the URL host is localhost or a loopback IPv4/IPv6 address.
pub(crate) fn is_loopback_host(url: &Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(host)) => host.eq_ignore_ascii_case("localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    }
}

/// Shared HTTP client for remote backup stores: 10s connect / 120s request timeout
/// and same-origin redirect policy (up to 5 hops) so credentials are never leaked cross-origin.
pub(crate) fn build_http_client(label: &str) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent("vanta-desktop/0.1.0")
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(120))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.stop();
            }
            if let Some(previous) = attempt.previous().last() {
                if previous.scheme() == attempt.url().scheme()
                    && previous.host_str() == attempt.url().host_str()
                    && previous.port_or_known_default() == attempt.url().port_or_known_default()
                {
                    attempt.follow()
                } else {
                    attempt.stop()
                }
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(|e| t!("backup.common.createClientFailed", label = label, e = e))
}

/// Stream an HTTP response body while enforcing a hard `max_bytes` limit.
pub(crate) async fn read_response_limited(
    mut response: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, String> {
    if let Some(length) = response.content_length() {
        if length > max_bytes as u64 {
            return Err(t!("backup.common.remoteBackupTooLarge"));
        }
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| t!("backup.folder.readBackupFileFailed", e = e))?
    {
        if bytes.len().saturating_add(chunk.len()) > max_bytes {
            return Err(t!("backup.common.remoteBackupTooLarge"));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}
