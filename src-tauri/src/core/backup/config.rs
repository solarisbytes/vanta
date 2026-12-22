use crate::core::backup::models::{BackupChannelView, BackupConfigView, PlatformHints};
use crate::core::paths::AppPaths;
use crate::core::storage::{JsonFile, LoadOutcome};
use crate::t;
use serde::{Deserialize, Serialize};
use std::fs;
#[cfg(target_os = "macos")]
use std::path::PathBuf;
use std::path::{Component, Path};
use url::Url;
use uuid::Uuid;
use zeroize::{Zeroize, Zeroizing};

pub const DEFAULT_INTERVAL_HOURS: u32 = 24;
pub const DEFAULT_KEEP_SNAPSHOTS: u32 = 3;

const KEYRING_SERVICE: &str = "io.github.solarisbytes.vanta";
pub const E2EE_PASSPHRASE_ACCOUNT: &str = "backup-e2ee-passphrase";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum AddressingStyle {
    #[default]
    Auto,
    Path,
    Virtual,
}

/// Per-backend non-secret configuration. Every variant declares its tag
/// explicitly so acronyms such as `S3` never depend on rename rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all_fields = "camelCase")]
pub enum BackendConfig {
    #[serde(rename = "webdav")]
    WebDav {
        #[serde(default)]
        server_url: String,
        #[serde(default)]
        username: String,
        #[serde(default = "default_remote_path")]
        remote_path: String,
    },
    #[serde(rename = "folder")]
    Folder {
        #[serde(default)]
        path: String,
    },
    #[serde(rename = "s3")]
    S3 {
        #[serde(default)]
        endpoint: String,
        #[serde(default = "default_s3_region")]
        region: String,
        #[serde(default)]
        bucket: String,
        #[serde(default = "default_remote_path")]
        prefix: String,
        #[serde(default)]
        access_key_id: String,
        #[serde(default)]
        addressing_style: AddressingStyle,
    },
    #[serde(rename = "gdrive")]
    GDrive {
        #[serde(default)]
        folder_id: String,
        #[serde(default)]
        account_email: String,
        /// Optional bring-your-own OAuth desktop client id; empty uses the built-in client.
        #[serde(default)]
        client_id: String,
    },
}

fn default_remote_path() -> String {
    "vanta-mihomo-backup".to_string()
}

fn default_s3_region() -> String {
    "auto".to_string()
}

impl Default for BackendConfig {
    fn default() -> Self {
        Self::WebDav {
            server_url: String::new(),
            username: String::new(),
            remote_path: default_remote_path(),
        }
    }
}

impl BackendConfig {
    /// Must stay identical to the serde tag for each variant.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::WebDav { .. } => "webdav",
            Self::Folder { .. } => "folder",
            Self::S3 { .. } => "s3",
            Self::GDrive { .. } => "gdrive",
        }
    }

    pub fn requires_secret(&self) -> bool {
        !matches!(self, Self::Folder { .. })
    }

    pub fn normalize(&mut self) {
        match self {
            Self::WebDav {
                server_url,
                username,
                remote_path,
            } => {
                *server_url = server_url.trim().to_string();
                *username = username.trim().to_string();
                *remote_path = remote_path.trim().trim_matches('/').to_string();
            }
            Self::Folder { path } => {
                *path = path.trim().to_string();
            }
            Self::S3 {
                endpoint,
                region,
                bucket,
                prefix,
                access_key_id,
                ..
            } => {
                *endpoint = endpoint.trim().trim_end_matches('/').to_string();
                *region = region.trim().to_string();
                *bucket = bucket.trim().to_string();
                *prefix = prefix.trim().trim_matches('/').to_string();
                *access_key_id = access_key_id.trim().to_string();
            }
            Self::GDrive {
                folder_id,
                account_email,
                client_id,
            } => {
                *folder_id = folder_id.trim().to_string();
                *account_email = account_email.trim().to_string();
                *client_id = client_id.trim().to_string();
            }
        }
    }

    /// Validate non-secret fields. Never creates directories.
    pub fn validate(&self, app_data_dir: &Path) -> Result<(), String> {
        match self {
            Self::WebDav {
                server_url,
                username,
                remote_path,
            } => {
                if server_url.trim().is_empty() {
                    crate::core::backup::webdav::parse_remote_segments(remote_path)?;
                    Ok(())
                } else {
                    crate::core::backup::webdav::WebDavClient::new(
                        server_url,
                        username,
                        "",
                        remote_path,
                    )
                    .map(|_| ())
                }
            }
            Self::Folder { path } => validate_folder_path(path, app_data_dir),
            Self::S3 {
                endpoint,
                region,
                bucket,
                prefix,
                access_key_id,
                ..
            } => {
                validate_s3_endpoint(endpoint)?;
                if !region.is_empty()
                    && (region.len() > 64
                        || !region
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                {
                    return Err(t!("backup.config.s3InvalidRegion"));
                }
                if !bucket.is_empty()
                    && (bucket.len() > 63
                        || !bucket
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_')))
                {
                    return Err(t!("backup.config.s3BucketNameInvalidChars"));
                }
                validate_s3_prefix(prefix)?;
                if access_key_id
                    .chars()
                    .any(|c| c.is_whitespace() || c.is_control())
                {
                    return Err(t!("backup.config.s3InvalidAccessKeyIdFormat"));
                }
                Ok(())
            }
            Self::GDrive {
                folder_id,
                client_id,
                ..
            } => {
                let folder_id = folder_id.trim();
                if !folder_id.is_empty()
                    && !crate::core::backup::gdrive::is_valid_folder_id(folder_id)
                {
                    return Err(t!("backup.config.gdriveInvalidFolderId"));
                }
                let client_id = client_id.trim();
                if !client_id.is_empty()
                    && !crate::core::backup::gdrive::is_valid_client_id(client_id)
                {
                    return Err(t!("backup.config.gdriveInvalidClientId"));
                }
                Ok(())
            }
        }
    }

    pub fn is_configured(&self) -> bool {
        match self {
            Self::WebDav { server_url, .. } => !server_url.trim().is_empty(),
            Self::Folder { path } => !path.trim().is_empty(),
            Self::S3 {
                region,
                bucket,
                access_key_id,
                ..
            } => {
                !region.trim().is_empty()
                    && !bucket.trim().is_empty()
                    && !access_key_id.trim().is_empty()
            }
            Self::GDrive { account_email, .. } => !account_email.trim().is_empty(),
        }
    }

    pub fn ensure_auto_backup_ready(&self, has_secret: bool) -> Result<(), String> {
        match self {
            Self::WebDav { server_url, .. } => {
                if server_url.trim().is_empty() {
                    return Err(t!("backup.config.autoBackupNeedsWebdavUrl"));
                }
                if !has_secret {
                    return Err(t!("backup.config.autoBackupNeedsWebdavPassword"));
                }
                Ok(())
            }
            Self::Folder { path } => {
                if path.trim().is_empty() {
                    return Err(t!("backup.config.autoBackupNeedsBackupFolder"));
                }
                Ok(())
            }
            Self::S3 {
                region,
                bucket,
                access_key_id,
                ..
            } => {
                if region.trim().is_empty() {
                    return Err(t!("backup.config.autoBackupNeedsS3Region"));
                }
                if bucket.trim().is_empty() {
                    return Err(t!("backup.config.autoBackupNeedsS3Bucket"));
                }
                if access_key_id.trim().is_empty() || !has_secret {
                    return Err(t!("backup.config.autoBackupNeedsS3Keys"));
                }
                Ok(())
            }
            Self::GDrive { account_email, .. } => {
                if account_email.trim().is_empty() || !has_secret {
                    return Err(t!("backup.config.autoBackupNeedsGdriveAuth"));
                }
                Ok(())
            }
        }
    }
}

impl std::fmt::Display for BackendConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let label = match self {
            Self::WebDav { .. } => "WebDAV".to_string(),
            Self::Folder { .. } => t!("backup.config.folderLabel"),
            Self::S3 { .. } => t!("backup.config.s3Compatible"),
            Self::GDrive { .. } => "Google Drive".to_string(),
        };
        f.write_str(&label)
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// One configured backup channel (a named backend + its own stored secret).
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupChannel {
    #[serde(default)]
    pub id: String,
    /// Optional display name. Empty falls back to the localized backend kind.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub backend: BackendConfig,
    /// Plaintext fallback secret, persisted only when the OS keyring is
    /// unavailable. Keyring-held secrets are loaded lazily into this field on
    /// first use.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub secret: String,
    /// Persisted marker: a secret exists in the OS keyring for this channel.
    #[serde(default, skip_serializing_if = "is_false")]
    pub has_keyring_secret: bool,
    #[serde(default)]
    pub last_backup_at: i64,
    #[serde(default)]
    pub last_error: Option<String>,
    /// In-memory: keyring lookup has been attempted for this process.
    #[serde(skip)]
    pub secret_loaded: bool,
    /// In-memory: the secret was supplied by the user and still needs writing
    /// to the keyring on the next save.
    #[serde(skip)]
    pub secret_dirty: bool,
    /// In-memory: the cached secret came from the keyring; never write it back
    /// to the plaintext fallback file.
    #[serde(skip)]
    pub secret_from_keyring: bool,
}

impl BackupChannel {
    fn new(id: String, name: String, backend: BackendConfig, secret: Option<&str>) -> Self {
        Self {
            id,
            name,
            backend,
            secret: secret.unwrap_or_default().to_string(),
            has_keyring_secret: false,
            last_backup_at: 0,
            last_error: None,
            secret_loaded: true,
            secret_dirty: secret.is_some(),
            secret_from_keyring: false,
        }
    }

    fn keyring_account(&self) -> Option<String> {
        keyring_account_for(&self.id, &self.backend)
    }

    pub fn has_secret(&self) -> bool {
        !self.secret.is_empty() || self.has_keyring_secret
    }

    fn clear_secret_state(&mut self) {
        self.secret.clear();
        self.has_keyring_secret = false;
        self.secret_dirty = false;
        self.secret_from_keyring = false;
        self.secret_loaded = true;
        self.last_error = None;
    }

    /// Fetch the secret from the OS keyring the first time it is actually
    /// needed, so app start-up never touches the credential store.
    pub fn ensure_secret_loaded(&mut self) -> Result<(), String> {
        if self.secret_loaded {
            return Ok(());
        }
        self.secret_loaded = true;
        if !self.secret.is_empty() {
            return Ok(());
        }
        if self.has_keyring_secret {
            if let Some(account) = self.keyring_account() {
                if let Some(value) = read_keyring_secret(&account)? {
                    self.secret = value;
                    self.secret_from_keyring = true;
                    return Ok(());
                }
            }
        }
        if self.has_keyring_secret && self.secret.is_empty() {
            // Stored flag out of sync (credential was removed from the keyring).
            self.has_keyring_secret = false;
        }
        Ok(())
    }
}

impl std::fmt::Debug for BackupChannel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackupChannel")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("backend", &self.backend)
            .field(
                "secret",
                if self.secret.is_empty() {
                    &""
                } else {
                    &"<redacted>"
                },
            )
            .field("last_backup_at", &self.last_backup_at)
            .field("last_error", &self.last_error)
            .finish()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupConfig {
    #[serde(default)]
    pub channels: Vec<BackupChannel>,
    #[serde(default)]
    pub auto_backup: bool,
    #[serde(default = "default_interval_hours")]
    pub interval_hours: u32,
    #[serde(default = "default_keep_snapshots")]
    pub keep_snapshots: u32,
    #[serde(default)]
    pub device_id: String,
    /// Timestamp of the last successful backup run (any channel).
    #[serde(default)]
    pub last_backup_at: i64,
    /// Summary error of the last backup run, if it failed (partially or fully).
    #[serde(default)]
    pub last_error: Option<String>,
    /// Timestamp of the last completed restore.
    #[serde(default)]
    pub last_restore_at: i64,
    /// Timestamp of the snapshot that was restored last.
    #[serde(default)]
    pub last_restore_snapshot_at: i64,
    /// Channel the last restore was read from.
    #[serde(default)]
    pub last_restore_channel_id: String,
    /// Enable end-to-end encryption (XChaCha20-Poly1305 + Argon2id) for remote snapshots.
    #[serde(default)]
    pub encryption_enabled: bool,
    /// Allow restoring legacy plaintext `.json` snapshots while E2EE is enabled.
    #[serde(default)]
    pub allow_plaintext_restore: bool,
    /// Indicator persisted in `backup.json`; the passphrase itself only lives in OS Keychain.
    #[serde(default)]
    pub has_encryption_passphrase: bool,
    /// Timestamp of the last passphrase rotation; snapshots older than this may need the old passphrase.
    #[serde(default)]
    pub passphrase_changed_at: i64,
    #[serde(skip)]
    pub encryption_passphrase: Zeroizing<String>,
    #[serde(skip)]
    pub passphrase_loaded: bool,
    #[serde(skip)]
    pub passphrase_dirty: bool,
    #[serde(skip)]
    pub passphrase_from_keyring: bool,
}

impl BackupConfig {
    pub fn ensure_encryption_passphrase_loaded(&mut self) -> Result<(), String> {
        if self.passphrase_loaded {
            return Ok(());
        }
        // Do not mark `passphrase_loaded` before the read succeeds: a locked or
        // transiently unavailable keychain must be retried on the next call.
        if self.encryption_passphrase.is_empty() && self.has_encryption_passphrase {
            if let Some(value) = read_keyring_secret(E2EE_PASSPHRASE_ACCOUNT)? {
                self.encryption_passphrase = Zeroizing::new(value);
                self.passphrase_from_keyring = true;
            } else if keyring_enabled() {
                self.has_encryption_passphrase = false;
            }
        }
        self.passphrase_loaded = true;
        Ok(())
    }
}

fn default_interval_hours() -> u32 {
    DEFAULT_INTERVAL_HOURS
}

fn default_keep_snapshots() -> u32 {
    DEFAULT_KEEP_SNAPSHOTS
}

impl Default for BackupConfig {
    fn default() -> Self {
        Self {
            channels: Vec::new(),
            auto_backup: false,
            interval_hours: DEFAULT_INTERVAL_HOURS,
            keep_snapshots: DEFAULT_KEEP_SNAPSHOTS,
            device_id: String::new(),
            last_backup_at: 0,
            last_error: None,
            last_restore_at: 0,
            last_restore_snapshot_at: 0,
            last_restore_channel_id: String::new(),
            encryption_enabled: true,
            allow_plaintext_restore: false,
            has_encryption_passphrase: false,
            passphrase_changed_at: 0,
            encryption_passphrase: Zeroizing::new(String::new()),
            passphrase_loaded: false,
            passphrase_dirty: false,
            passphrase_from_keyring: false,
        }
    }
}

/// Non-secret fields of a single channel upsert.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupChannelPatch {
    /// Client-generated channel id (`""` allocates a new one).
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub backend: BackendConfig,
    /// Non-empty = write to keyring for this channel; empty/None = unchanged.
    pub secret: Option<String>,
    /// Clear any stored secret for this channel before applying `secret`.
    #[serde(default)]
    pub clear_secret: bool,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BackupConfigPatch {
    pub upsert_channel: Option<BackupChannelPatch>,
    #[serde(default)]
    pub delete_channel_ids: Vec<String>,
    pub auto_backup: Option<bool>,
    pub interval_hours: Option<u32>,
    pub keep_snapshots: Option<u32>,
    pub encryption_enabled: Option<bool>,
    pub allow_plaintext_restore: Option<bool>,
    pub encryption_passphrase: Option<String>,
    #[serde(default)]
    pub clear_encryption_passphrase: bool,
}

// Unit tests must not touch the developer's real OS credential store.
fn keyring_enabled() -> bool {
    !cfg!(test)
}

fn keyring_entry(account: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEYRING_SERVICE, account).map_err(|err| err.to_string())
}

fn read_keyring_secret(account: &str) -> Result<Option<String>, String> {
    if !keyring_enabled() {
        return Ok(None);
    }
    match keyring_entry(account)?.get_password() {
        Ok(password) => Ok(Some(password)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(err) => Err(err.to_string()),
    }
}

fn write_keyring_secret(account: &str, secret: &str) -> Result<(), String> {
    if !keyring_enabled() {
        return Err("keyring disabled in tests".to_string());
    }
    let entry = keyring_entry(account)?;
    if secret.is_empty() {
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(err.to_string()),
        }
    } else {
        entry.set_password(secret).map_err(|err| err.to_string())
    }
}

pub(crate) fn delete_keyring_secret(account: &str) {
    if !keyring_enabled() {
        return;
    }
    if let Err(err) = write_keyring_secret(account, "") {
        eprintln!("[vanta] failed to delete backup secret from keyring: {err}");
    }
}

fn keyring_account_for(channel_id: &str, backend: &BackendConfig) -> Option<String> {
    match backend {
        BackendConfig::Folder { .. } => None,
        _ => Some(format!("backup-secret:{channel_id}:{}", backend.kind())),
    }
}

pub fn load_config(paths: &AppPaths) -> BackupConfig {
    let mut config = match JsonFile::secret(&paths.backup_file).load::<BackupConfig>() {
        LoadOutcome::Ok(value) | LoadOutcome::Recovered { value, .. } => value,
        LoadOutcome::Missing | LoadOutcome::Corrupt { .. } => BackupConfig::default(),
    };
    let mut dirty = !paths.backup_file.exists();
    // Never touch the OS keyring while loading: secrets are fetched lazily the
    // first time a channel is actually used (backup / test / restore).
    for channel in &mut config.channels {
        if !channel.backend.requires_secret() {
            channel.secret.clear();
            channel.has_keyring_secret = false;
            channel.secret_loaded = true;
        } else {
            channel.secret_loaded = !channel.secret.is_empty();
        }
    }
    if config.device_id.trim().is_empty() {
        config.device_id = Uuid::new_v4().simple().to_string();
        dirty = true;
    }
    if config.interval_hours == 0 {
        config.interval_hours = DEFAULT_INTERVAL_HOURS;
        dirty = true;
    }
    if config.keep_snapshots == 0 {
        config.keep_snapshots = DEFAULT_KEEP_SNAPSHOTS;
        dirty = true;
    }
    if dirty {
        let _ = save_config(paths, &mut config);
    }
    config
}

fn has_removed_or_changed_secret(
    previous: Option<&BackupConfig>,
    persisted: &BackupConfig,
) -> bool {
    let Some(previous) = previous else {
        return false;
    };
    previous.channels.iter().any(|old| {
        if old.secret.is_empty() {
            return false;
        }
        match persisted
            .channels
            .iter()
            .find(|channel| channel.id == old.id)
        {
            Some(current) => current.secret != old.secret,
            None => true,
        }
    })
}

enum PassphraseCommitError {
    KeyringRead(String),
    KeyringWrite(String),
    Save(String),
    SaveAndRollback { save: String, rollback: String },
}

/// Persist a changed E2EE passphrase by writing the new keyring value, then the
/// `backup.json` flag. If the file save fails, restore the previous keyring
/// value (including deleting it when none existed) so the keyring never points
/// at a passphrase the persisted configuration does not advertise.
fn save_with_keyring_passphrase<Read, Write, Save>(
    account: &str,
    new_passphrase: &str,
    read_secret: Read,
    mut write_secret: Write,
    save_file: Save,
) -> Result<(), PassphraseCommitError>
where
    Read: FnOnce(&str) -> Result<Option<String>, String>,
    Write: FnMut(&str, &str) -> Result<(), String>,
    Save: FnOnce() -> Result<(), String>,
{
    let previous = read_secret(account).map_err(PassphraseCommitError::KeyringRead)?;
    write_secret(account, new_passphrase).map_err(PassphraseCommitError::KeyringWrite)?;
    match save_file() {
        Ok(()) => Ok(()),
        Err(save_err) => match write_secret(account, previous.as_deref().unwrap_or("")) {
            Ok(()) => Err(PassphraseCommitError::Save(save_err)),
            Err(rollback_err) => Err(PassphraseCommitError::SaveAndRollback {
                save: save_err,
                rollback: rollback_err,
            }),
        },
    }
}

fn passphrase_commit_error_message(err: PassphraseCommitError) -> String {
    match err {
        PassphraseCommitError::KeyringRead(e) | PassphraseCommitError::KeyringWrite(e) => {
            t!("backup.config.savePassphraseKeyringFailed", e = e)
        }
        PassphraseCommitError::Save(e) => e,
        PassphraseCommitError::SaveAndRollback { save, rollback } => t!(
            "backup.config.savePassphraseKeyringFailed",
            e = format!("{rollback} ({save})")
        ),
    }
}

pub fn save_config(paths: &AppPaths, config: &mut BackupConfig) -> Result<(), String> {
    // Captured before saving: `JsonFile::save` rotates the previous primary into
    // `.bak`, so removals/changes must be detected against the pre-save state.
    let previous_persisted = fs::read_to_string(&paths.backup_file)
        .ok()
        .and_then(|raw| serde_json::from_str::<BackupConfig>(&raw).ok());
    let mut persisted = config.clone();
    let mut refresh_backup = false;
    for channel in &mut persisted.channels {
        if channel.secret_from_keyring {
            // Lazily loaded keyring secret: never write it back to the fallback file.
            if !channel.secret.is_empty() {
                refresh_backup = true;
            }
            channel.secret.clear();
            continue;
        }
        if !channel.secret_dirty || channel.secret.is_empty() {
            // Unchanged fallback plaintext (if any) persists as-is.
            continue;
        }
        match channel.keyring_account() {
            Some(account) => match write_keyring_secret(&account, &channel.secret) {
                Ok(()) => {
                    channel.has_keyring_secret = true;
                    channel.secret.clear();
                    channel.secret_dirty = false;
                    channel.secret_from_keyring = true;
                    refresh_backup = true;
                }
                Err(err) => {
                    eprintln!(
                        "[vanta] failed to store backup secret in keyring, falling back to 0600 file: {err}"
                    );
                    // Keep the secret in the 0600 file as a fallback, but retain
                    // `secret_dirty` so a transient keyring failure is retried on
                    // the next save instead of permanently downgrading the channel.
                    channel.has_keyring_secret = false;
                    channel.secret_dirty = true;
                    channel.secret_from_keyring = false;
                    refresh_backup = true;
                }
            },
            None => {
                if !channel.secret.is_empty() {
                    refresh_backup = true;
                }
                channel.secret.clear();
                channel.secret_dirty = false;
                channel.secret_from_keyring = false;
            }
        }
    }
    let file = JsonFile::secret(&paths.backup_file);
    if persisted.passphrase_dirty && !persisted.encryption_passphrase.is_empty() {
        if !keyring_enabled() {
            return Err(t!("backup.config.passphraseRequiresKeychain"));
        }
        save_with_keyring_passphrase(
            E2EE_PASSPHRASE_ACCOUNT,
            &persisted.encryption_passphrase,
            read_keyring_secret,
            write_keyring_secret,
            || file.save(&persisted),
        )
        .map_err(passphrase_commit_error_message)?;
        persisted.has_encryption_passphrase = true;
        persisted.passphrase_dirty = false;
        persisted.passphrase_from_keyring = true;
    } else {
        file.save(&persisted)?;
    }
    if refresh_backup || has_removed_or_changed_secret(previous_persisted.as_ref(), &persisted) {
        // The save rotated the previous primary into `.bak`, which may still hold
        // a migrated/removed plaintext secret. Mirror the freshly saved primary.
        file.refresh_backup();
    }
    for (live, stored) in config.channels.iter_mut().zip(persisted.channels.iter()) {
        live.secret_dirty = stored.secret_dirty;
        live.secret_from_keyring = stored.secret_from_keyring;
        live.has_keyring_secret = stored.has_keyring_secret;
    }
    config.has_encryption_passphrase = persisted.has_encryption_passphrase;
    config.passphrase_dirty = persisted.passphrase_dirty;
    config.passphrase_from_keyring = persisted.passphrase_from_keyring;
    Ok(())
}

pub fn platform_hints() -> PlatformHints {
    #[cfg(target_os = "macos")]
    {
        let path = std::env::var_os("HOME").map(PathBuf::from).map(|home| {
            home.join("Library")
                .join("Mobile Documents")
                .join("com~apple~CloudDocs")
        });
        let available = path.as_ref().map(|p| p.is_dir()).unwrap_or(false);
        PlatformHints {
            icloud_drive_available: available,
            icloud_drive_path: if available {
                path.map(|p| p.to_string_lossy().into_owned())
            } else {
                None
            },
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        PlatformHints {
            icloud_drive_available: false,
            icloud_drive_path: None,
        }
    }
}

pub fn to_view(config: &BackupConfig) -> BackupConfigView {
    BackupConfigView {
        channels: config
            .channels
            .iter()
            .map(|channel| BackupChannelView {
                id: channel.id.clone(),
                name: channel.name.clone(),
                backend: channel.backend.clone(),
                has_secret: channel.has_secret(),
                secret_in_plaintext: channel.has_secret()
                    && !channel.has_keyring_secret
                    && !channel.secret_from_keyring,
                last_backup_at: channel.last_backup_at,
                last_error: channel.last_error.clone(),
            })
            .collect(),
        auto_backup: config.auto_backup,
        interval_hours: config.interval_hours,
        keep_snapshots: config.keep_snapshots,
        device_id: config.device_id.clone(),
        last_backup_at: config.last_backup_at,
        last_error: config.last_error.clone(),
        last_restore_at: config.last_restore_at,
        last_restore_snapshot_at: config.last_restore_snapshot_at,
        last_restore_channel_id: config.last_restore_channel_id.clone(),
        platform_hints: platform_hints(),
        gdrive_builtin_client: !crate::core::backup::gdrive::default_client_id()
            .trim()
            .is_empty(),
        encryption_enabled: config.encryption_enabled,
        allow_plaintext_restore: config.allow_plaintext_restore,
        has_encryption_passphrase: config.has_encryption_passphrase,
        passphrase_changed_at: config.passphrase_changed_at,
    }
}

fn validate_channel_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 64
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return Err(t!("backup.config.backupInvalidChannelId"));
    }
    Ok(())
}

#[cfg(test)]
pub fn apply_patch(
    config: &mut BackupConfig,
    patch: &BackupConfigPatch,
    app_data_dir: &Path,
) -> Result<(), String> {
    let removed_accounts = apply_patch_deferred(config, patch, app_data_dir)?;
    for account in removed_accounts {
        delete_keyring_secret(&account);
    }
    Ok(())
}

fn record_removed_account(accounts: &mut Vec<String>, account: Option<String>) {
    if let Some(account) = account {
        if !accounts.contains(&account) {
            accounts.push(account);
        }
    }
}

/// Apply `patch` to `config` without deleting removed keyring secrets yet, so
/// callers can commit the file to disk before executing irreversible side effects.
pub fn apply_patch_deferred(
    config: &mut BackupConfig,
    patch: &BackupConfigPatch,
    app_data_dir: &Path,
) -> Result<Vec<String>, String> {
    let mut candidate = config.clone();
    let mut removed_accounts: Vec<String> = Vec::new();

    for id in &patch.delete_channel_ids {
        if let Some(position) = candidate
            .channels
            .iter()
            .position(|channel| &channel.id == id)
        {
            let removed = candidate.channels.remove(position);
            record_removed_account(&mut removed_accounts, removed.keyring_account());
        }
    }

    if let Some(channel_patch) = &patch.upsert_channel {
        let mut backend = channel_patch.backend.clone();
        backend.normalize();
        let provided_secret = channel_patch
            .secret
            .as_deref()
            .filter(|value| !value.trim().is_empty());
        let name = channel_patch.name.trim().to_string();
        if name.chars().count() > 100 {
            return Err(t!("backup.config.backupChannelNameTooLong"));
        }
        let id = channel_patch.id.trim();
        if id.is_empty() {
            let mut generated = String::new();
            while generated.is_empty() || candidate.channels.iter().any(|c| c.id == generated) {
                generated = Uuid::new_v4().simple().to_string();
            }
            candidate.channels.push(BackupChannel::new(
                generated,
                name,
                backend,
                provided_secret,
            ));
        } else {
            validate_channel_id(id)?;
            if let Some(existing) = candidate
                .channels
                .iter_mut()
                .find(|channel| channel.id == id)
            {
                let kind_changed = existing.backend.kind() != backend.kind();
                if kind_changed {
                    record_removed_account(&mut removed_accounts, existing.keyring_account());
                    existing.clear_secret_state();
                }
                if channel_patch.clear_secret {
                    if provided_secret.is_none() {
                        record_removed_account(&mut removed_accounts, existing.keyring_account());
                    }
                    existing.clear_secret_state();
                }
                if let Some(secret) = provided_secret {
                    existing.secret = secret.to_string();
                    existing.has_keyring_secret = false;
                    existing.secret_dirty = true;
                    existing.secret_from_keyring = false;
                    existing.secret_loaded = true;
                }
                existing.name = name;
                existing.backend = backend;
            } else {
                candidate.channels.push(BackupChannel::new(
                    id.to_string(),
                    name,
                    backend,
                    provided_secret,
                ));
            }
        }
    }

    if let Some(value) = patch.auto_backup {
        candidate.auto_backup = value;
    }
    if let Some(value) = patch.interval_hours {
        if !(1..=720).contains(&value) {
            return Err(t!("backup.config.autoBackupIntervalRange"));
        }
        candidate.interval_hours = value;
    }
    if let Some(value) = patch.keep_snapshots {
        if !(1..=100).contains(&value) {
            return Err(t!("backup.config.remoteSnapshotKeepRange"));
        }
        candidate.keep_snapshots = value;
    }

    if let Some(value) = patch.allow_plaintext_restore {
        candidate.allow_plaintext_restore = value;
    }
    let new_passphrase = patch
        .encryption_passphrase
        .as_deref()
        .filter(|value| !value.is_empty());
    if patch.clear_encryption_passphrase && new_passphrase.is_none() {
        record_removed_account(
            &mut removed_accounts,
            Some(E2EE_PASSPHRASE_ACCOUNT.to_string()),
        );
        candidate.encryption_passphrase.zeroize();
        candidate.has_encryption_passphrase = false;
        candidate.passphrase_changed_at = 0;
        candidate.passphrase_dirty = false;
        candidate.passphrase_from_keyring = false;
        candidate.passphrase_loaded = true;
    }
    if let Some(pass) = new_passphrase {
        crate::core::backup::crypto::validate_passphrase_strength(pass)?;
        let unchanged =
            candidate.passphrase_loaded && candidate.encryption_passphrase.as_str() == pass;
        candidate.encryption_passphrase = Zeroizing::new(pass.to_string());
        candidate.has_encryption_passphrase = true;
        if !unchanged {
            candidate.passphrase_changed_at = chrono::Utc::now().timestamp_millis();
        }
        candidate.passphrase_dirty = true;
        candidate.passphrase_from_keyring = false;
        candidate.passphrase_loaded = true;
    }
    if let Some(value) = patch.encryption_enabled {
        candidate.encryption_enabled = value;
    }
    let enabling_encryption = patch.encryption_enabled == Some(true)
        || (patch.clear_encryption_passphrase && candidate.encryption_enabled);
    if enabling_encryption && !candidate.has_encryption_passphrase {
        return Err(t!("backup.config.encryptionRequiresPassphrase"));
    }

    for channel in &candidate.channels {
        channel.backend.validate(app_data_dir)?;
    }
    if candidate.auto_backup && !candidate.channels.iter().any(is_channel_configured) {
        if let Some(channel) = candidate.channels.first() {
            channel
                .backend
                .ensure_auto_backup_ready(channel.has_secret())?;
        }
        return Err(t!("backup.config.autoBackupNeedsChannel"));
    }
    if candidate.auto_backup && candidate.encryption_enabled && !candidate.has_encryption_passphrase
    {
        return Err(t!("backup.config.encryptionRequiresPassphrase"));
    }
    *config = candidate;
    Ok(removed_accounts)
}

/// Whether a single channel has enough configuration (including a secret when
/// required) to run a backup.
pub fn is_channel_configured(channel: &BackupChannel) -> bool {
    if !channel.backend.is_configured() {
        return false;
    }
    if channel.backend.requires_secret() && !channel.has_secret() {
        return false;
    }
    true
}

/// Whether at least one channel is configured well enough to run a backup.
/// Does not consider the `auto_backup` flag.
pub fn is_configured(config: &BackupConfig) -> bool {
    config.channels.iter().any(is_channel_configured)
}

pub(crate) fn validate_folder_path(path: &str, app_data_dir: &Path) -> Result<(), String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let candidate = Path::new(trimmed);
    if !candidate.is_absolute() {
        return Err(t!("backup.config.backupFolderNotAbsolute"));
    }
    if candidate
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(t!("backup.config.backupFolderPathTraversal"));
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(t!("backup.config.backupFolderPathInvalidChars"));
    }

    // Reject dangling symlinks inside the candidate path and compare the
    // nearest existing ancestor with the canonical app data dir; validation
    // must never create directories.
    let is_symlink = fs::symlink_metadata(candidate)
        .map(|meta| meta.file_type().is_symlink())
        .unwrap_or(false);
    if is_symlink {
        if let Ok(target) = fs::read_link(candidate) {
            let resolved = if target.is_absolute() {
                target
            } else {
                candidate.parent().unwrap_or(Path::new("/")).join(target)
            };
            if resolved.starts_with(app_data_dir) {
                return Err(t!("backup.config.backupFolderPointsInsideAppData"));
            }
        }
    }
    let mut probe = candidate.to_path_buf();
    loop {
        if probe.exists() {
            break;
        }
        match probe.parent() {
            Some(parent) => probe = parent.to_path_buf(),
            None => break,
        }
    }
    let canonical_probe = fs::canonicalize(&probe).unwrap_or(probe);
    let canonical_app_data =
        fs::canonicalize(app_data_dir).unwrap_or_else(|_| app_data_dir.to_path_buf());
    if canonical_probe.starts_with(&canonical_app_data) {
        return Err(t!("backup.config.backupFolderInsideAppData"));
    }
    Ok(())
}

fn validate_s3_endpoint(endpoint: &str) -> Result<(), String> {
    let trimmed = endpoint.trim();
    if trimmed.is_empty() {
        return Ok(());
    }
    let url = Url::parse(trimmed).map_err(|_| t!("backup.config.s3InvalidEndpoint"))?;
    match url.scheme() {
        "https" => {}
        "http" => {
            if !crate::core::backup::is_loopback_host(&url) {
                return Err(t!("backup.config.s3EndpointHttpsOnly"));
            }
        }
        _ => return Err(t!("backup.config.s3EndpointScheme")),
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(t!("backup.config.s3EndpointCredentials"));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(t!("backup.config.s3EndpointQueryOrFragment"));
    }
    if url.path() != "/" && !url.path().is_empty() {
        return Err(t!("backup.config.s3EndpointPath"));
    }
    Ok(())
}

fn validate_s3_prefix(prefix: &str) -> Result<(), String> {
    let trimmed = prefix.trim().trim_matches('/');
    if trimmed.is_empty() {
        return Ok(());
    }
    let mut segments = 0usize;
    for segment in trimmed.split('/') {
        segments += 1;
        if segment.is_empty() || segment == "." || segment == ".." || segment.contains('\\') {
            return Err(t!("backup.config.s3PrefixInvalidSegment"));
        }
        if segment.chars().count() > 200 {
            return Err(t!("backup.config.s3PrefixDirNameTooLong"));
        }
        if !segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~'))
        {
            return Err(t!("backup.config.s3PrefixInvalidChars"));
        }
    }
    if segments > 32 {
        return Err(t!("backup.config.s3PrefixTooDeep"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::paths::AppPaths;
    use std::fs;

    fn temp_paths(label: &str) -> AppPaths {
        let dir = std::env::temp_dir().join(format!(
            "vanta-backup-config-test-{label}-{}",
            Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).unwrap();
        AppPaths::resolve(dir).unwrap()
    }

    fn webdav_backend() -> BackendConfig {
        BackendConfig::WebDav {
            server_url: "https://dav.example.com/dav/".to_string(),
            username: "user".to_string(),
            remote_path: "backups".to_string(),
        }
    }

    fn s3_backend() -> BackendConfig {
        BackendConfig::S3 {
            endpoint: String::new(),
            region: "us-east-1".to_string(),
            bucket: "my-bucket".to_string(),
            prefix: "vanta-mihomo-backup".to_string(),
            access_key_id: "AKIA".to_string(),
            addressing_style: AddressingStyle::Auto,
        }
    }

    fn channel(id: &str, backend: BackendConfig, secret: &str) -> BackupChannel {
        BackupChannel {
            id: id.to_string(),
            name: String::new(),
            backend,
            secret: secret.to_string(),
            has_keyring_secret: false,
            last_backup_at: 0,
            last_error: None,
            secret_loaded: !secret.is_empty(),
            secret_dirty: false,
            secret_from_keyring: false,
        }
    }

    #[test]
    fn backend_kind_matches_serde_tags() {
        let samples = [
            (
                webdav_backend(),
                "webdav",
                r#"{"kind":"webdav","serverUrl":"https://dav.example.com/dav/","username":"user","remotePath":"backups"}"#,
            ),
            (
                BackendConfig::Folder {
                    path: "/tmp/backups".to_string(),
                },
                "folder",
                r#"{"kind":"folder","path":"/tmp/backups"}"#,
            ),
            (
                s3_backend(),
                "s3",
                r#"{"kind":"s3","endpoint":"","region":"us-east-1","bucket":"my-bucket","prefix":"vanta-mihomo-backup","accessKeyId":"AKIA","addressingStyle":"auto"}"#,
            ),
            (
                BackendConfig::GDrive {
                    folder_id: "folder".to_string(),
                    account_email: "a@example.com".to_string(),
                    client_id: String::new(),
                },
                "gdrive",
                r#"{"kind":"gdrive","folderId":"folder","accountEmail":"a@example.com","clientId":""}"#,
            ),
        ];
        for (backend, kind, expected_json) in samples {
            assert_eq!(backend.kind(), kind);
            let json = serde_json::to_string(&backend).unwrap();
            assert_eq!(json, expected_json);
            let parsed: BackendConfig = serde_json::from_str(&json).unwrap();
            assert_eq!(parsed, backend);
            let value: serde_json::Value = serde_json::from_str(&json).unwrap();
            assert_eq!(value["kind"], kind);
        }
    }

    #[test]
    fn new_configs_default_to_e2ee_but_legacy_missing_field_stays_plaintext() {
        assert!(BackupConfig::default().encryption_enabled);
        let legacy_missing: BackupConfig = serde_json::from_str("{}").unwrap();
        assert!(!legacy_missing.encryption_enabled);
        let legacy_false: BackupConfig =
            serde_json::from_str(r#"{"encryptionEnabled":false}"#).unwrap();
        assert!(!legacy_false.encryption_enabled);
        let enabled: BackupConfig = serde_json::from_str(r#"{"encryptionEnabled":true}"#).unwrap();
        assert!(enabled.encryption_enabled);
    }

    #[test]
    fn save_with_empty_secret_keeps_persisted_secret_out_of_file() {
        let paths = temp_paths("empty-secret");
        let mut config = BackupConfig {
            channels: vec![channel("chan1", webdav_backend(), "")],
            ..BackupConfig::default()
        };
        save_config(&paths, &mut config).unwrap();
        let raw = fs::read_to_string(&paths.backup_file).unwrap();
        assert!(!raw.contains("secret"));
        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn patch_validates_ranges_and_ignores_empty_secret() {
        let paths = temp_paths("patch");
        let mut config = BackupConfig {
            channels: vec![channel("chan1", webdav_backend(), "existing")],
            ..BackupConfig::default()
        };
        let err = apply_patch(
            &mut config,
            &BackupConfigPatch {
                interval_hours: Some(0),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap_err();
        assert!(err.contains("1 - 720"));
        let err = apply_patch(
            &mut config,
            &BackupConfigPatch {
                keep_snapshots: Some(101),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap_err();
        assert!(err.contains("1 - 100"));

        apply_patch(
            &mut config,
            &BackupConfigPatch {
                upsert_channel: Some(BackupChannelPatch {
                    id: "chan1".to_string(),
                    name: "Primary".to_string(),
                    backend: webdav_backend(),
                    secret: Some(String::new()),
                    clear_secret: false,
                }),
                interval_hours: Some(720),
                keep_snapshots: Some(1),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap();
        assert_eq!(config.channels[0].secret, "existing");
        assert_eq!(config.channels[0].name, "Primary");
        assert_eq!(config.interval_hours, 720);
        assert_eq!(config.keep_snapshots, 1);
        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn supports_multiple_channels_with_independent_secrets() {
        let paths = temp_paths("multi");
        let mut config = BackupConfig::default();
        apply_patch(
            &mut config,
            &BackupConfigPatch {
                upsert_channel: Some(BackupChannelPatch {
                    id: "webdav1".to_string(),
                    name: "Home".to_string(),
                    backend: webdav_backend(),
                    secret: Some("webdav-pass".to_string()),
                    clear_secret: false,
                }),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap();
        apply_patch(
            &mut config,
            &BackupConfigPatch {
                upsert_channel: Some(BackupChannelPatch {
                    id: "s31".to_string(),
                    name: String::new(),
                    backend: s3_backend(),
                    secret: Some("s3-secret".to_string()),
                    clear_secret: false,
                }),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap();
        assert_eq!(config.channels.len(), 2);
        assert_eq!(config.channels[0].secret, "webdav-pass");
        assert_eq!(config.channels[1].secret, "s3-secret");

        apply_patch(
            &mut config,
            &BackupConfigPatch {
                upsert_channel: Some(BackupChannelPatch {
                    id: "s31".to_string(),
                    name: "Cloud".to_string(),
                    backend: s3_backend(),
                    secret: None,
                    clear_secret: false,
                }),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap();
        assert_eq!(config.channels[1].secret, "s3-secret");

        apply_patch(
            &mut config,
            &BackupConfigPatch {
                upsert_channel: Some(BackupChannelPatch {
                    id: "s31".to_string(),
                    name: "Cloud".to_string(),
                    backend: webdav_backend(),
                    secret: None,
                    clear_secret: false,
                }),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap();
        assert!(config.channels[1].secret.is_empty());

        apply_patch(
            &mut config,
            &BackupConfigPatch {
                delete_channel_ids: vec!["webdav1".to_string()],
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap();
        assert_eq!(config.channels.len(), 1);
        assert_eq!(config.channels[0].id, "s31");
        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn auto_backup_requires_active_channel_fields_and_secret() {
        let paths = temp_paths("auto");
        let mut config = BackupConfig::default();
        let err = apply_patch(
            &mut config,
            &BackupConfigPatch {
                auto_backup: Some(true),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap_err();
        assert!(err.contains("备份渠道"));

        let err = apply_patch(
            &mut config,
            &BackupConfigPatch {
                upsert_channel: Some(BackupChannelPatch {
                    id: "chan1".to_string(),
                    name: String::new(),
                    backend: webdav_backend(),
                    secret: None,
                    clear_secret: false,
                }),
                auto_backup: Some(true),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap_err();
        assert!(err.contains("WebDAV 应用密码"));

        let err = apply_patch(
            &mut config,
            &BackupConfigPatch {
                upsert_channel: Some(BackupChannelPatch {
                    id: "folder1".to_string(),
                    name: String::new(),
                    backend: BackendConfig::Folder {
                        path: "/tmp/vanta-backup-test".to_string(),
                    },
                    secret: None,
                    clear_secret: false,
                }),
                auto_backup: Some(true),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap_err();
        assert!(err.contains("口令"));

        apply_patch(
            &mut config,
            &BackupConfigPatch {
                upsert_channel: Some(BackupChannelPatch {
                    id: "folder1".to_string(),
                    name: String::new(),
                    backend: BackendConfig::Folder {
                        path: "/tmp/vanta-backup-test".to_string(),
                    },
                    secret: None,
                    clear_secret: false,
                }),
                auto_backup: Some(true),
                encryption_passphrase: Some("correct-horse-battery".to_string()),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap();
        assert!(config.channels[0].secret.is_empty());
        assert!(config.auto_backup);
        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn upsert_rejects_long_name_and_ignores_whitespace_secret() {
        let paths = temp_paths("validation");
        let mut config = BackupConfig {
            channels: vec![channel("chan1", webdav_backend(), "existing")],
            ..BackupConfig::default()
        };
        let long_name = "x".repeat(101);
        let err = apply_patch(
            &mut config,
            &BackupConfigPatch {
                upsert_channel: Some(BackupChannelPatch {
                    id: "chan1".to_string(),
                    name: long_name,
                    backend: webdav_backend(),
                    secret: None,
                    clear_secret: false,
                }),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap_err();
        assert!(err.contains("名称过长"));

        apply_patch(
            &mut config,
            &BackupConfigPatch {
                upsert_channel: Some(BackupChannelPatch {
                    id: "chan1".to_string(),
                    name: "ok".to_string(),
                    backend: webdav_backend(),
                    secret: Some("   ".to_string()),
                    clear_secret: false,
                }),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap();
        assert_eq!(config.channels[0].secret, "existing");
        assert_eq!(config.channels[0].name, "ok");
        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn upsert_clear_secret_removes_stored_credential() {
        let paths = temp_paths("clear-secret");
        let mut config = BackupConfig {
            channels: vec![channel("chan1", webdav_backend(), "existing")],
            ..BackupConfig::default()
        };
        config.channels[0].has_keyring_secret = true;
        config.channels[0].last_error = Some("old error".to_string());
        let removed = apply_patch_deferred(
            &mut config,
            &BackupConfigPatch {
                upsert_channel: Some(BackupChannelPatch {
                    id: "chan1".to_string(),
                    name: "Primary".to_string(),
                    backend: webdav_backend(),
                    secret: None,
                    clear_secret: true,
                }),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap();
        assert_eq!(removed, vec!["backup-secret:chan1:webdav".to_string()]);
        assert!(config.channels[0].secret.is_empty());
        assert!(!config.channels[0].has_keyring_secret);
        assert!(!config.channels[0].has_secret());
        assert!(config.channels[0].last_error.is_none());
        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn upsert_clear_secret_keeps_replacement_secret() {
        let paths = temp_paths("replace-secret");
        let mut config = BackupConfig {
            channels: vec![channel("chan1", webdav_backend(), "existing")],
            ..BackupConfig::default()
        };
        config.channels[0].has_keyring_secret = true;
        let removed = apply_patch_deferred(
            &mut config,
            &BackupConfigPatch {
                upsert_channel: Some(BackupChannelPatch {
                    id: "chan1".to_string(),
                    name: "Primary".to_string(),
                    backend: webdav_backend(),
                    secret: Some("fresh".to_string()),
                    clear_secret: true,
                }),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap();
        assert!(removed.is_empty());
        assert_eq!(config.channels[0].secret, "fresh");
        assert!(config.channels[0].secret_dirty);
        assert!(!config.channels[0].has_keyring_secret);
        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn load_defers_keyring_secret_until_used() {
        let paths = temp_paths("lazy");
        let stored = serde_json::json!({
            "channels": [{
                "id": "chan1",
                "name": "Cloud",
                "backend": {
                    "kind": "webdav",
                    "serverUrl": "https://dav.example.com/dav/",
                    "username": "user",
                    "remotePath": "backups"
                },
                "hasKeyringSecret": true,
                "lastBackupAt": 500,
                "lastError": null
            }],
            "autoBackup": false,
            "intervalHours": 24,
            "keepSnapshots": 10,
            "deviceId": "device-1"
        });
        fs::write(
            &paths.backup_file,
            serde_json::to_string_pretty(&stored).unwrap(),
        )
        .unwrap();

        let mut config = load_config(&paths);
        let channel = &config.channels[0];
        assert!(channel.secret.is_empty());
        assert!(channel.has_keyring_secret);
        assert!(!channel.secret_loaded);
        assert!(channel.has_secret());
        assert!(is_configured(&config));
        assert_eq!(config.channels[0].last_backup_at, 500);

        let raw = fs::read_to_string(&paths.backup_file).unwrap();
        assert!(!raw.contains("secret"));

        // Loading the secret attempts the keyring only when the channel is used
        // (keyring is disabled under tests, so the stored flag is cleared).
        let channel = &mut config.channels[0];
        channel.ensure_secret_loaded().unwrap();
        assert!(channel.secret_loaded);
        assert!(!channel.has_keyring_secret);

        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn keyring_disabled_falls_back_to_0600_file_and_reloads_secret() {
        let paths = temp_paths("fallback");
        let mut config = BackupConfig {
            channels: vec![channel("chan1", webdav_backend(), "file-secret")],
            ..BackupConfig::default()
        };
        save_config(&paths, &mut config).unwrap();
        let raw = fs::read_to_string(&paths.backup_file).unwrap();
        assert!(raw.contains("file-secret"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&paths.backup_file)
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        let loaded = load_config(&paths);
        assert_eq!(loaded.channels[0].secret, "file-secret");
        assert_eq!(loaded.channels[0].backend.kind(), "webdav");
        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn folder_validation_rejects_relative_parent_and_app_data() {
        let paths = temp_paths("folder");
        assert!(validate_folder_path("relative/dir", &paths.root).is_err());
        assert!(validate_folder_path("/tmp/../etc", &paths.root).is_err());
        let inside = paths.root.join("nested").join("backup");
        let err = validate_folder_path(&inside.to_string_lossy(), &paths.root).unwrap_err();
        assert!(err.contains("应用数据目录"));
        assert!(!paths.root.join("nested").exists());
        let outside =
            std::env::temp_dir().join(format!("vanta-backup-outside-{}", Uuid::new_v4().simple()));
        assert!(validate_folder_path(&outside.to_string_lossy(), &paths.root).is_ok());
        assert!(!outside.exists());
        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn s3_validation_rejects_insecure_remote_http_and_bad_bucket() {
        let paths = temp_paths("s3");
        let mut config = BackupConfig::default();
        let err = apply_patch(
            &mut config,
            &BackupConfigPatch {
                upsert_channel: Some(BackupChannelPatch {
                    id: "s3a".to_string(),
                    name: String::new(),
                    backend: BackendConfig::S3 {
                        endpoint: "http://s3.example.com".to_string(),
                        region: "us-east-1".to_string(),
                        bucket: "bucket".to_string(),
                        prefix: "prefix".to_string(),
                        access_key_id: "AKIA".to_string(),
                        addressing_style: AddressingStyle::Auto,
                    },
                    secret: None,
                    clear_secret: false,
                }),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap_err();
        assert!(err.contains("https://"));
        let err = apply_patch(
            &mut config,
            &BackupConfigPatch {
                upsert_channel: Some(BackupChannelPatch {
                    id: "s3a".to_string(),
                    name: String::new(),
                    backend: BackendConfig::S3 {
                        endpoint: "http://localhost:9000".to_string(),
                        region: "us-east-1".to_string(),
                        bucket: "bad bucket".to_string(),
                        prefix: "prefix".to_string(),
                        access_key_id: "AKIA".to_string(),
                        addressing_style: AddressingStyle::Auto,
                    },
                    secret: None,
                    clear_secret: false,
                }),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap_err();
        assert!(err.contains("Bucket"));
        assert!(validate_s3_endpoint("http://[::1]:9000").is_ok());

        let redacted = BackupConfig {
            channels: vec![channel("chan1", webdav_backend(), "super-secret")],
            ..BackupConfig::default()
        };
        let debug_str = format!("{redacted:?}");
        assert!(!debug_str.contains("super-secret"));
        assert!(debug_str.contains("<redacted>"));

        let mut switch_err = BackupConfig {
            channels: vec![BackupChannel {
                last_error: Some("old webdav error".to_string()),
                ..channel("chan1", webdav_backend(), "")
            }],
            ..BackupConfig::default()
        };
        apply_patch(
            &mut switch_err,
            &BackupConfigPatch {
                upsert_channel: Some(BackupChannelPatch {
                    id: "chan1".to_string(),
                    name: String::new(),
                    backend: BackendConfig::Folder {
                        path: "/tmp/vanta-backup-switch".to_string(),
                    },
                    secret: None,
                    clear_secret: false,
                }),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap();
        assert!(switch_err.channels[0].last_error.is_none());
        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn gdrive_validates_ids_and_requires_authorization_for_auto_backup() {
        let paths = temp_paths("gdrive");
        let mut config = BackupConfig::default();
        let gdrive =
            |folder_id: &str, account_email: &str, client_id: &str| BackendConfig::GDrive {
                folder_id: folder_id.to_string(),
                account_email: account_email.to_string(),
                client_id: client_id.to_string(),
            };

        let err = apply_patch(
            &mut config,
            &BackupConfigPatch {
                upsert_channel: Some(BackupChannelPatch {
                    id: "gd1".to_string(),
                    name: String::new(),
                    backend: gdrive("bad id", "user@example.com", ""),
                    secret: Some("rt".to_string()),
                    clear_secret: false,
                }),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap_err();
        assert!(err.contains("目录 ID"));

        let err = apply_patch(
            &mut config,
            &BackupConfigPatch {
                upsert_channel: Some(BackupChannelPatch {
                    id: "gd1".to_string(),
                    name: String::new(),
                    backend: gdrive("", "user@example.com", "bad client"),
                    secret: Some("rt".to_string()),
                    clear_secret: false,
                }),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap_err();
        assert!(err.contains("Client ID"));

        // Without a connected account/secret the channel is not backup-ready.
        apply_patch(
            &mut config,
            &BackupConfigPatch {
                upsert_channel: Some(BackupChannelPatch {
                    id: "gd1".to_string(),
                    name: String::new(),
                    backend: gdrive("", "", ""),
                    secret: None,
                    clear_secret: false,
                }),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap();
        assert!(!is_channel_configured(&config.channels[0]));

        let err = apply_patch(
            &mut config,
            &BackupConfigPatch {
                auto_backup: Some(true),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap_err();
        assert!(err.contains("Google 账号"));

        apply_patch(
            &mut config,
            &BackupConfigPatch {
                upsert_channel: Some(BackupChannelPatch {
                    id: "gd1".to_string(),
                    name: String::new(),
                    backend: gdrive("folder_123", "user@example.com", ""),
                    secret: Some("{\"refreshToken\":\"rt\"}".to_string()),
                    clear_secret: false,
                }),
                auto_backup: Some(true),
                encryption_passphrase: Some("correct-horse-battery".to_string()),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap();
        assert!(is_channel_configured(&config.channels[0]));
        assert!(config.auto_backup);
        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn fallback_keyring_failure_retains_dirty_and_refreshes_backup() {
        let paths = temp_paths("fallback-dirty");
        let mut config = BackupConfig {
            channels: vec![channel("chan1", webdav_backend(), "old-secret")],
            ..BackupConfig::default()
        };
        config.channels[0].secret_dirty = true;
        save_config(&paths, &mut config).unwrap();

        config.channels[0].secret = "new-secret".to_string();
        config.channels[0].secret_dirty = true;
        save_config(&paths, &mut config).unwrap();

        let primary = fs::read_to_string(&paths.backup_file).unwrap();
        let backup = fs::read_to_string(paths.root.join("backup.json.bak")).unwrap();
        assert!(primary.contains("new-secret"));
        // The rotation copied the old secret into `.bak`; fallback saving must refresh it.
        assert!(backup.contains("new-secret"));
        assert!(!backup.contains("old-secret"));
        assert!(config.channels[0].secret_dirty);
        assert!(!config.channels[0].has_keyring_secret);
        assert!(!config.channels[0].secret_from_keyring);
        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn clearing_one_fallback_secret_refreshes_backup_residue() {
        let paths = temp_paths("residue");
        let mut config = BackupConfig {
            channels: vec![
                channel("chan1", webdav_backend(), "secret-one"),
                channel("chan2", webdav_backend(), "secret-two"),
            ],
            ..BackupConfig::default()
        };
        for channel in &mut config.channels {
            channel.secret_dirty = true;
        }
        save_config(&paths, &mut config).unwrap();

        config.channels[0].clear_secret_state();
        save_config(&paths, &mut config).unwrap();
        let primary = fs::read_to_string(&paths.backup_file).unwrap();
        let backup = fs::read_to_string(paths.root.join("backup.json.bak")).unwrap();
        assert!(!primary.contains("secret-one"));
        assert!(primary.contains("secret-two"));
        assert!(
            !backup.contains("secret-one"),
            "cleared channel secret must not survive in .bak: {backup}"
        );
        assert!(backup.contains("secret-two"));
        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn secret_state_change_detects_removal_replacement_and_deletion() {
        let previous = BackupConfig {
            channels: vec![
                channel("a", webdav_backend(), "secret-a"),
                channel("b", webdav_backend(), "secret-b"),
            ],
            ..BackupConfig::default()
        };
        let unchanged = previous.clone();
        assert!(!has_removed_or_changed_secret(Some(&previous), &unchanged));

        let mut cleared = previous.clone();
        cleared.channels[0].secret.clear();
        assert!(has_removed_or_changed_secret(Some(&previous), &cleared));

        let mut replaced = previous.clone();
        replaced.channels[1].secret = "rotated".to_string();
        assert!(has_removed_or_changed_secret(Some(&previous), &replaced));

        let mut deleted = previous.clone();
        deleted.channels.retain(|channel| channel.id != "b");
        assert!(has_removed_or_changed_secret(Some(&previous), &deleted));

        let no_secrets = BackupConfig {
            channels: vec![channel("a", webdav_backend(), "")],
            ..BackupConfig::default()
        };
        assert!(!has_removed_or_changed_secret(None, &no_secrets));
        assert!(!has_removed_or_changed_secret(
            Some(&no_secrets),
            &no_secrets
        ));
    }

    #[test]
    fn passphrase_commit_restores_previous_keyring_value_when_file_save_fails() {
        use std::cell::RefCell;
        use std::collections::HashMap;
        let keyring = RefCell::new(HashMap::from([(
            "account".to_string(),
            "old-pass".to_string(),
        )]));
        let result: Result<(), PassphraseCommitError> = save_with_keyring_passphrase(
            "account",
            "new-pass",
            |account| Ok(keyring.borrow().get(account).cloned()),
            |account, value| {
                let mut entries = keyring.borrow_mut();
                if value.is_empty() {
                    entries.remove(account);
                } else {
                    entries.insert(account.to_string(), value.to_string());
                }
                Ok(())
            },
            || Err("disk full".to_string()),
        );
        assert!(matches!(result, Err(PassphraseCommitError::Save(err)) if err == "disk full"));
        assert_eq!(
            keyring.borrow().get("account").map(String::as_str),
            Some("old-pass")
        );

        // Restoring succeeds when there was no previous keyring entry by deleting the new one.
        let keyring: RefCell<HashMap<String, String>> = RefCell::new(HashMap::new());
        let result: Result<(), PassphraseCommitError> = save_with_keyring_passphrase(
            "account",
            "new-pass",
            |account| Ok(keyring.borrow().get(account).cloned()),
            |account, value| {
                let mut entries = keyring.borrow_mut();
                if value.is_empty() {
                    entries.remove(account);
                } else {
                    entries.insert(account.to_string(), value.to_string());
                }
                Ok(())
            },
            || Err("disk full".to_string()),
        );
        assert!(matches!(result, Err(PassphraseCommitError::Save(err)) if err == "disk full"));
        assert!(keyring.borrow().is_empty());
    }

    #[test]
    fn passphrase_commit_succeeds_and_surfaces_rollback_failure() {
        use std::cell::RefCell;
        use std::collections::HashMap;
        let keyring = RefCell::new(HashMap::from([(
            "account".to_string(),
            "old-pass".to_string(),
        )]));
        let result: Result<(), PassphraseCommitError> = save_with_keyring_passphrase(
            "account",
            "new-pass",
            |account| Ok(keyring.borrow().get(account).cloned()),
            |account, value| {
                let mut entries = keyring.borrow_mut();
                if value.is_empty() {
                    entries.remove(account);
                } else {
                    entries.insert(account.to_string(), value.to_string());
                }
                Ok(())
            },
            || Ok(()),
        );
        assert!(result.is_ok());
        assert_eq!(
            keyring.borrow().get("account").map(String::as_str),
            Some("new-pass")
        );

        // Rollback failure retains both the original save error and the keyring error.
        let mut writes = 0;
        let result: Result<(), PassphraseCommitError> = save_with_keyring_passphrase(
            "account",
            "new-pass",
            |_| Ok(Some("old-pass".to_string())),
            |_, _| {
                writes += 1;
                if writes == 1 {
                    Ok(())
                } else {
                    Err("keyring locked".to_string())
                }
            },
            || Err("disk full".to_string()),
        );
        match result {
            Err(PassphraseCommitError::SaveAndRollback { save, rollback }) => {
                assert_eq!(save, "disk full");
                assert_eq!(rollback, "keyring locked");
                let message =
                    passphrase_commit_error_message(PassphraseCommitError::SaveAndRollback {
                        save,
                        rollback,
                    });
                assert!(message.contains("disk full"));
                assert!(message.contains("keyring locked"));
            }
            _ => panic!("expected SaveAndRollback"),
        }

        // Read/write errors before file persistence do not call the file save.
        let mut saved = false;
        let read_failed: Result<(), PassphraseCommitError> = save_with_keyring_passphrase(
            "account",
            "new-pass",
            |_| Err("read denied".to_string()),
            |_, _| Ok(()),
            || {
                saved = true;
                Ok(())
            },
        );
        assert!(matches!(
            read_failed,
            Err(PassphraseCommitError::KeyringRead(_))
        ));
        assert!(!saved);
    }

    #[test]
    fn passphrase_save_rejected_when_keyring_unavailable() {
        let paths = temp_paths("passphrase-flag");
        let mut config = BackupConfig {
            encryption_enabled: true,
            encryption_passphrase: Zeroizing::new("correct-horse-battery".to_string()),
            passphrase_dirty: true,
            ..BackupConfig::default()
        };
        let err = save_config(&paths, &mut config).unwrap_err();
        assert!(err.contains("钥匙串"));
        assert!(!paths.backup_file.exists());
        assert!(!config.has_encryption_passphrase);
        assert!(config.passphrase_dirty);
        let _ = fs::remove_dir_all(&paths.root);
    }

    #[test]
    fn passphrase_change_timestamp_tracks_rotations() {
        let paths = temp_paths("passphrase-rotated");
        let mut config = BackupConfig {
            encryption_enabled: true,
            ..BackupConfig::default()
        };
        apply_patch(
            &mut config,
            &BackupConfigPatch {
                encryption_passphrase: Some("correct-horse-battery".to_string()),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap();
        let first = config.passphrase_changed_at;
        assert!(first > 0);

        apply_patch(
            &mut config,
            &BackupConfigPatch {
                encryption_passphrase: Some("correct-horse-battery".to_string()),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap();
        assert_eq!(config.passphrase_changed_at, first);

        config.passphrase_changed_at = 1;
        apply_patch(
            &mut config,
            &BackupConfigPatch {
                encryption_passphrase: Some("another-horse-battery".to_string()),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap();
        assert!(config.passphrase_changed_at > 1);

        apply_patch(
            &mut config,
            &BackupConfigPatch {
                clear_encryption_passphrase: true,
                encryption_enabled: Some(false),
                ..BackupConfigPatch::default()
            },
            &paths.root,
        )
        .unwrap();
        assert_eq!(config.passphrase_changed_at, 0);
        let _ = fs::remove_dir_all(&paths.root);
    }
}
