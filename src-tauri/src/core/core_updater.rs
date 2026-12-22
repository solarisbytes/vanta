use crate::core::storage::{atomic_write_text, JsonFile, LoadOutcome};
use crate::t;
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const DEFAULT_CORE_MANIFEST_URL: &str =
    "https://github.com/solarisbytes/vanta/releases/latest/download/core-manifest.json";

/// Minisign public key used to verify `core-manifest.json`.
/// Keep in sync with `plugins.updater.pubkey` in `src-tauri/tauri.conf.json`
/// (the key line after the `untrusted comment` header).
const CORE_MANIFEST_PUBKEY: &str = "RWSp2OChJahjulgyD5eOy+WewE9K8C9smL41qgmSJXKJgj030rzdwFTD";

/// Reject truncated payloads / HTML error pages before they replace a working binary.
const MIN_BINARY_BYTES: u64 = 1024 * 1024;

/// Persisted result of the last release check.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CoreUpdateState {
    #[serde(default)]
    pub last_checked_at: i64,
    #[serde(default)]
    pub latest_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag: String,
    pub asset_name: String,
    pub download_url: String,
    pub sha256: String,
    /// SHA-256 of the decompressed binary from the signed manifest. The privileged
    /// service installer only promotes a managed binary that matches this hash.
    pub binary_sha256: Option<String>,
}

pub fn core_manifest_url() -> String {
    #[cfg(debug_assertions)]
    if let Ok(value) = std::env::var("MIHOMO_CORE_MANIFEST_URL") {
        let value = value.trim().to_string();
        if !value.is_empty() {
            return value;
        }
    }
    DEFAULT_CORE_MANIFEST_URL.to_string()
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CoreManifest {
    version: String,
    #[serde(default)]
    assets: std::collections::BTreeMap<String, CoreManifestAsset>,
}

#[derive(Debug, Deserialize)]
struct CoreManifestAsset {
    name: String,
    sha256: String,
    url: String,
    #[serde(default, rename = "binarySha256")]
    binary_sha256: Option<String>,
}

pub fn verify_manifest_signature(manifest: &[u8], signature: &str) -> Result<(), String> {
    use base64::Engine;
    let public_key = minisign_verify::PublicKey::from_base64(CORE_MANIFEST_PUBKEY)
        .map_err(|e| t!("updater.core.manifestInvalidPublicKey", e = e))?;
    let raw = signature.trim();
    // `tauri signer sign` writes a base64-encoded minisign signature file;
    // accept raw minisign text too for local tooling.
    let decoded;
    let text = if raw.starts_with("untrusted comment") {
        raw
    } else {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(raw)
            .map_err(|e| t!("updater.core.manifestSignatureBase64", e = e))?;
        decoded = String::from_utf8(bytes)
            .map_err(|e| t!("updater.core.manifestSignatureNotUtf8", e = e))?;
        decoded.as_str()
    };
    let signature = minisign_verify::Signature::decode(text)
        .map_err(|e| t!("updater.core.manifestInvalidSignatureFormat", e = e))?;
    public_key
        .verify(manifest, &signature, false)
        .map_err(|e| t!("updater.core.manifestSignatureVerifyFailed", e = e))
}

fn validate_manifest_sha256(value: &str, label: &str) -> Result<String, String> {
    if value.len() != 64 || !value.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(t!("updater.core.manifestInvalidChecksum", label = label));
    }
    Ok(value.to_ascii_lowercase())
}

pub fn parse_manifest(manifest: &[u8], os: &str, arch: &str) -> Result<ReleaseInfo, String> {
    let parsed: CoreManifest = serde_json::from_slice(manifest)
        .map_err(|e| t!("updater.core.parseCoreManifestFailed", e = e))?;
    let key = format!("{os}-{arch}");
    let asset = parsed
        .assets
        .get(&key)
        .ok_or_else(|| t!("updater.core.manifestMissingPlatform", key = key))?;
    let binary_sha256 = match asset.binary_sha256.as_deref() {
        Some(value) => Some(validate_manifest_sha256(value, &key)?),
        None => None,
    };
    Ok(ReleaseInfo {
        tag: parsed.version,
        asset_name: asset.name.clone(),
        download_url: asset.url.clone(),
        sha256: validate_manifest_sha256(&asset.sha256, &key)?,
        binary_sha256,
    })
}

fn state_file(root: &Path) -> JsonFile {
    JsonFile::standard(root.join("core-update.json"))
}

pub fn load_state(root: &Path) -> CoreUpdateState {
    match state_file(root).load() {
        LoadOutcome::Ok(state) | LoadOutcome::Recovered { value: state, .. } => state,
        LoadOutcome::Missing | LoadOutcome::Corrupt { .. } => CoreUpdateState::default(),
    }
}

pub fn save_state(root: &Path, state: &CoreUpdateState) -> Result<(), String> {
    state_file(root).save(state)
}

/// Extract the `vX.Y.Z` tag out of `mihomo -v` output.
///
/// Example: `Mihomo Meta v1.19.2 darwin arm64 with go1.23.5 ...` -> `v1.19.2`.
pub fn parse_version_tag(output: &str) -> Option<String> {
    output.split_whitespace().find_map(|token| {
        let cleaned = token.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.');
        let rest = cleaned.strip_prefix('v')?;
        let first = rest.split('.').next()?;
        if !first.is_empty() && first.chars().all(|c| c.is_ascii_digit()) {
            Some(cleaned.to_string())
        } else {
            None
        }
    })
}

fn version_parts(tag: &str) -> Option<Vec<u64>> {
    let trimmed = tag.trim().trim_start_matches('v');
    if trimmed.is_empty() {
        return None;
    }
    trimmed
        .split('.')
        .map(|part| part.parse::<u64>().ok())
        .collect()
}

/// Is `candidate` a newer version than `current`?
pub fn is_newer_version(candidate: &str, current: &str) -> bool {
    match (version_parts(candidate), version_parts(current)) {
        (Some(latest), Some(existing)) => {
            let len = latest.len().max(existing.len());
            for index in 0..len {
                let a = latest.get(index).copied().unwrap_or(0);
                let b = existing.get(index).copied().unwrap_or(0);
                if a != b {
                    return a > b;
                }
            }
            false
        }
        _ => {
            candidate.trim_start_matches('v') != current.trim_start_matches('v')
                && !current.trim().is_empty()
        }
    }
}

pub(crate) fn http_client(timeout_secs: u64) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent(concat!("vanta-desktop/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| t!("updater.core.createDownloadClientFailed", e = e))
}

async fn fetch_manifest_and_signature() -> Result<(Vec<u8>, String), String> {
    let manifest_url = core_manifest_url();
    let signature_url = format!("{manifest_url}.sig");
    let client = http_client(30)?;

    let manifest_resp = client.get(&manifest_url).send().await.map_err(|e| {
        t!(
            "updater.core.fetchCoreManifestFailed",
            manifest_url = manifest_url,
            e = e
        )
    })?;
    if !manifest_resp.status().is_success() {
        return Err(t!(
            "updater.core.fetchCoreManifestHttpError",
            arg0 = manifest_resp.status()
        ));
    }
    const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
    let manifest_bytes = crate::core::read_response_bytes_limited(
        manifest_resp,
        MAX_MANIFEST_BYTES,
        || t!("updater.core.coreArchiveTooLarge"),
        |e| t!("updater.core.readCoreManifestFailed", e = e),
    )
    .await?;

    let signature_resp = client
        .get(&signature_url)
        .send()
        .await
        .map_err(|e| t!("updater.core.readManifestSignatureError", e = e))?;
    if !signature_resp.status().is_success() {
        return Err(t!(
            "updater.core.readManifestSignatureHttpError",
            arg0 = signature_resp.status()
        ));
    }
    const MAX_SIGNATURE_BYTES: usize = 64 * 1024;
    let signature_bytes = crate::core::read_response_bytes_limited(
        signature_resp,
        MAX_SIGNATURE_BYTES,
        || t!("updater.core.coreArchiveTooLarge"),
        |e| t!("updater.core.readManifestSignatureFailed", e = e),
    )
    .await?;
    let signature = String::from_utf8(signature_bytes)
        .map_err(|e| t!("updater.core.manifestSignatureNotUtf8", e = e))?;

    verify_manifest_signature(&manifest_bytes, &signature)?;
    Ok((manifest_bytes.to_vec(), signature))
}

fn manifest_cache_paths(root: &Path) -> (PathBuf, PathBuf) {
    (
        root.join("core-manifest.cache.json"),
        root.join("core-manifest.cache.json.sig"),
    )
}

fn store_verified_manifest_cache(
    root: &Path,
    manifest: &[u8],
    signature: &str,
) -> Result<(), String> {
    let manifest_text =
        std::str::from_utf8(manifest).map_err(|_| t!("updater.core.manifestCacheNotUtf8"))?;
    let (manifest_path, signature_path) = manifest_cache_paths(root);
    atomic_write_text(&signature_path, signature, false)?;
    atomic_write_text(&manifest_path, manifest_text, false)
}

pub fn load_verified_cached_manifest(root: &Path) -> Option<Vec<u8>> {
    let (manifest_path, signature_path) = manifest_cache_paths(root);
    let manifest = fs::read(&manifest_path).ok()?;
    let signature = fs::read_to_string(&signature_path).ok()?;
    verify_manifest_signature(&manifest, &signature).ok()?;
    Some(manifest)
}

/// Fetch and verify the signed manifest, caching the verified copy (with its
/// signature) so later offline checks can re-verify it against the embedded key.
pub async fn fetch_verified_manifest_cached(root: &Path) -> Result<Vec<u8>, String> {
    match fetch_manifest_and_signature().await {
        Ok((manifest, signature)) => {
            if let Err(err) = store_verified_manifest_cache(root, &manifest, &signature) {
                eprintln!("[vanta] failed to cache core manifest: {err}");
            }
            Ok(manifest)
        }
        Err(err) => match load_verified_cached_manifest(root) {
            Some(manifest) => Ok(manifest),
            None => Err(err),
        },
    }
}

/// Fetch the signed core manifest published with our GitHub Release and pick
/// this platform's asset. Fails closed when the signature or manifest is missing.
pub async fn fetch_latest_release(root: &Path) -> Result<ReleaseInfo, String> {
    let manifest_bytes = fetch_verified_manifest_cached(root).await?;
    parse_manifest(
        &manifest_bytes,
        std::env::consts::OS,
        std::env::consts::ARCH,
    )
}

/// Signed-manifest SHA-256 of this platform's decompressed core binary, used to
/// verify a self-updated core before the privileged service installs it. Returns
/// `None` when no managed binary exists or no signed manifest can be obtained.
pub async fn trusted_managed_binary_sha(root: &Path) -> Option<String> {
    let managed = root
        .join("bin")
        .join(crate::core::paths::sidecar_binary_name());
    if !managed.is_file() {
        return None;
    }
    let manifest = fetch_verified_manifest_cached(root).await.ok()?;
    parse_manifest(&manifest, std::env::consts::OS, std::env::consts::ARCH)
        .ok()
        .and_then(|info| info.binary_sha256)
}

#[cfg(any(target_os = "macos", target_os = "linux", test))]
pub fn sha256_file_hex(path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = fs::File::open(path)
        .map_err(|e| t!("updater.core.readFileFailed", arg0 = path.display(), e = e))?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|e| t!("updater.core.readFileFailed", arg0 = path.display(), e = e))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// Download and extract the release asset into `staging` (an executable on Unix).
pub async fn download_asset(release: &ReleaseInfo, staging: &Path) -> Result<(), String> {
    if !release
        .download_url
        .to_ascii_lowercase()
        .starts_with("https://")
    {
        return Err(t!("updater.core.coreDownloadUrlNotHttps"));
    }
    let client = http_client(180)?;
    let response = client
        .get(&release.download_url)
        .send()
        .await
        .map_err(|e| {
            t!(
                "updater.core.mihomoDownloadFailed",
                arg0 = release.tag,
                e = e
            )
        })?;
    if !response.status().is_success() {
        return Err(t!(
            "updater.core.mihomoDownloadHttpError",
            arg0 = release.tag,
            arg1 = response.status()
        ));
    }
    const MAX_CORE_DOWNLOAD_BYTES: usize = 128 * 1024 * 1024;
    let bytes = crate::core::read_response_bytes_limited(
        response,
        MAX_CORE_DOWNLOAD_BYTES,
        || t!("updater.core.coreArchiveTooLarge"),
        |e| {
            t!(
                "updater.core.readDownloadedMihomoFailed",
                arg0 = release.tag,
                e = e
            )
        },
    )
    .await?;

    let digest = sha256_hex(&bytes);
    if !digest.eq_ignore_ascii_case(&release.sha256) {
        return Err(t!(
            "updater.core.coreArchiveChecksumMismatch",
            arg0 = release.sha256,
            digest = digest
        ));
    }

    extract_payload(&release.asset_name, &bytes, staging)?;

    let len = fs::metadata(staging)
        .map_err(|e| t!("updater.core.inspectDownloadedCoreFailed", e = e))?
        .len();
    if len < MIN_BINARY_BYTES {
        let _ = fs::remove_file(staging);
        return Err(t!("updater.core.coreDownloadSizeAbnormal", len = len));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(staging, fs::Permissions::from_mode(0o755))
            .map_err(|e| t!("updater.core.chmodCoreFailed", e = e))?;
    }

    Ok(())
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Upper bound for decompressed core binaries to stop gzip/zip bombs.
const MAX_EXTRACTED_BYTES: u64 = 128 * 1024 * 1024;

fn copy_with_limit<R: std::io::Read, W: std::io::Write>(
    reader: &mut R,
    writer: &mut W,
    limit: u64,
) -> Result<u64, String> {
    let mut buffer = [0u8; 64 * 1024];
    let mut written = 0u64;
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|e| t!("updater.core.readArchiveContentsFailed", e = e))?;
        if read == 0 {
            break;
        }
        written = written.saturating_add(read as u64);
        if written > limit {
            return Err(t!("updater.core.decompressedCoreTooLarge"));
        }
        writer
            .write_all(&buffer[..read])
            .map_err(|e| t!("updater.core.writeCoreFileFailed", e = e))?;
    }
    Ok(written)
}

/// Decompress a `.gz` or `.zip` release asset into `dest`.
pub fn extract_payload(asset_name: &str, bytes: &[u8], dest: &Path) -> Result<(), String> {
    if asset_name.ends_with(".gz") {
        extract_gzip(bytes, dest)
    } else if asset_name.ends_with(".zip") {
        extract_zip(bytes, dest)
    } else {
        Err(t!(
            "updater.core.unsupportedArchiveFormat",
            asset_name = asset_name
        ))
    }
}

fn extract_gzip(bytes: &[u8], dest: &Path) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| t!("updater.core.createCoreDirFailed", e = e))?;
    }
    let mut decoder = GzDecoder::new(Cursor::new(bytes));
    let mut out =
        fs::File::create(dest).map_err(|e| t!("updater.core.writeCoreFileFailed", e = e))?;
    if let Err(err) = copy_with_limit(&mut decoder, &mut out, MAX_EXTRACTED_BYTES) {
        drop(out);
        let _ = fs::remove_file(dest);
        return Err(t!("updater.core.gunzipCoreFailed", err = err));
    }
    out.sync_all()
        .map_err(|e| t!("updater.core.flushCoreFileFailed", e = e))?;
    Ok(())
}

fn extract_zip(bytes: &[u8], dest: &Path) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| t!("updater.core.createCoreDirFailed", e = e))?;
    }
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes))
        .map_err(|e| t!("updater.core.parseZipCoreFailed", e = e))?;

    let mut selected: Option<usize> = None;
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|e| t!("updater.core.readZipEntryFailed", e = e))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_ascii_lowercase();
        if selected.is_none() {
            selected = Some(index);
        }
        if name.ends_with(".exe") || name == "mihomo" || name.ends_with("/mihomo") {
            selected = Some(index);
            break;
        }
    }
    let index = selected.ok_or_else(|| t!("updater.core.zipNoExecutable"))?;
    let mut entry = archive
        .by_index(index)
        .map_err(|e| t!("updater.core.readZipCoreFileFailed", e = e))?;
    let mut out =
        fs::File::create(dest).map_err(|e| t!("updater.core.writeCoreFileFailed", e = e))?;
    if let Err(err) = copy_with_limit(&mut entry, &mut out, MAX_EXTRACTED_BYTES) {
        drop(out);
        let _ = fs::remove_file(dest);
        return Err(t!("updater.core.unzipCoreFailed", err = err));
    }
    out.sync_all()
        .map_err(|e| t!("updater.core.flushCoreFileFailed", e = e))?;
    Ok(())
}

/// Upper bound for a version probe so a wedged binary cannot stall status polls.
const VERSION_PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// First line of `mihomo -v`, used to show the version in status.
pub async fn read_version_output(bin: &Path) -> Option<String> {
    let mut command = tokio::process::Command::new(bin);
    command
        .arg("-v")
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    let output = tokio::time::timeout(VERSION_PROBE_TIMEOUT, command.output())
        .await
        .ok()?
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().next()?.trim().to_string();
    (!line.is_empty()).then_some(line)
}

pub async fn probe_version_tag(bin: &Path) -> Option<String> {
    read_version_output(bin)
        .await
        .as_deref()
        .and_then(parse_version_tag)
}

/// Verify a downloaded binary before it replaces the working one.
pub async fn verify_binary(
    bin: &Path,
    expected_tag: &str,
    runtime_dir: &Path,
    runtime_yaml: &Path,
) -> Result<(), String> {
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(15),
        tokio::process::Command::new(bin)
            .arg("-v")
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| t!("updater.core.newCoreVersionCheckTimeout"))?
    .map_err(|e| t!("updater.core.runNewCoreFailed", e = e))?;
    if !output.status.success() {
        return Err(t!(
            "updater.core.newCoreCannotRun",
            arg0 = String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let parsed = parse_version_tag(&text);
    let matches = match (
        parsed.as_deref().and_then(version_parts),
        version_parts(expected_tag),
    ) {
        (Some(actual), Some(expected)) => actual == expected,
        _ => false,
    };
    if !matches {
        return Err(t!(
            "updater.core.newCoreVersionMismatch",
            expected_tag = expected_tag,
            parsed = format!("{:?}", parsed)
        ));
    }

    if runtime_yaml.is_file() {
        let check = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            tokio::process::Command::new(bin)
                .arg("-t")
                .arg("-d")
                .arg(runtime_dir)
                .arg("-f")
                .arg(runtime_yaml)
                .kill_on_drop(true)
                .output(),
        )
        .await
        .map_err(|_| t!("updater.core.validateWithNewCoreTimeout"))?
        .map_err(|e| t!("updater.core.validateWithNewCoreFailed", e = e))?;
        if !check.status.success() {
            let stderr = String::from_utf8_lossy(&check.stderr);
            let stdout = String::from_utf8_lossy(&check.stdout);
            let detail = if !stderr.trim().is_empty() {
                stderr.trim().to_string()
            } else {
                stdout.trim().to_string()
            };
            return Err(t!("updater.core.newCoreRejectedConfig", detail = detail));
        }
    }

    Ok(())
}

pub fn prev_binary_path(target: &Path) -> PathBuf {
    let mut name = target.as_os_str().to_os_string();
    name.push(".prev");
    PathBuf::from(name)
}

/// Atomically swap `staged` into `target`, keeping the previous binary as `.prev`.
pub fn install_binary(staged: &Path, target: &Path) -> Result<Option<PathBuf>, String> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| t!("updater.core.createCoreDirFailed", e = e))?;
    }
    let prev = prev_binary_path(target);
    if prev.exists() {
        let _ = fs::remove_file(&prev);
    }
    let had_old = target.exists();
    if had_old {
        fs::rename(target, &prev)
            .map_err(|e| t!("updater.core.backupPreviousCoreFailed", e = e))?;
    }
    match fs::rename(staged, target) {
        Ok(()) => Ok(had_old.then_some(prev)),
        Err(err) => {
            if had_old {
                let _ = fs::rename(&prev, target);
            }
            Err(t!("updater.core.installNewCoreFailed", err = err))
        }
    }
}

/// Undo `install_binary` after the new core failed to start.
pub fn rollback_binary(target: &Path, prev: Option<&Path>) {
    let _ = fs::remove_file(target);
    if let Some(previous) = prev {
        let _ = fs::rename(previous, target);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset_name_for_platform(tag: &str, os: &str, arch: &str) -> Option<String> {
        let arch_part = match arch {
            "x86_64" => "amd64",
            "aarch64" => "arm64",
            "x86" => "386",
            _ => return None,
        };
        if os == "windows" {
            return Some(format!("mihomo-windows-{arch_part}-{tag}.zip"));
        }
        let os_part = match os {
            "macos" => "darwin",
            "linux" => "linux",
            _ => return None,
        };
        Some(format!("mihomo-{os_part}-{arch_part}-{tag}.gz"))
    }

    #[test]
    fn parses_version_from_mihomo_output() {
        let line = "Mihomo Meta v1.19.2 darwin arm64 with go1.23.5 Sun Feb  9 13:20:49 UTC 2025";
        assert_eq!(parse_version_tag(line).as_deref(), Some("v1.19.2"));
        assert_eq!(parse_version_tag("no version here"), None);
    }

    #[test]
    fn compares_versions_numerically() {
        assert!(is_newer_version("v1.19.35", "v1.19.2"));
        assert!(is_newer_version("v1.20.0", "v1.19.35"));
        assert!(!is_newer_version("v1.19.2", "v1.19.2"));
        assert!(!is_newer_version("v1.19.2", "v1.19.35"));
        assert!(!is_newer_version("v1.9.0", "v1.10.0"));
    }

    #[test]
    fn parses_signed_manifest_and_platform_assets() {
        let manifest = br#"{
            "version": "v1.19.35",
            "assets": {
                "macos-aarch64": {
                    "name": "mihomo-darwin-arm64-v1.19.35.gz",
                    "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
                    "binarySha256": "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210",
                    "url": "https://example.com/core.gz"
                }
            }
        }"#;
        let release = parse_manifest(manifest, "macos", "aarch64").unwrap();
        assert_eq!(release.tag, "v1.19.35");
        assert_eq!(release.asset_name, "mihomo-darwin-arm64-v1.19.35.gz");
        assert_eq!(release.download_url, "https://example.com/core.gz");
        assert_eq!(
            release.binary_sha256.as_deref(),
            Some("fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210")
        );
        assert!(parse_manifest(manifest, "linux", "x86_64").is_err());
    }

    #[test]
    fn hashes_files_and_limits_decompression() {
        let dir = std::env::temp_dir().join(format!(
            "vanta-core-hash-test-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("abc.bin");
        fs::write(&file, b"abc").unwrap();
        assert_eq!(
            sha256_file_hex(&file).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        let mut writer = Vec::new();
        let mut reader = std::io::Cursor::new(vec![0u8; 64]);
        assert!(copy_with_limit(&mut reader, &mut writer, 32).is_err());
        let mut writer = Vec::new();
        let mut reader = std::io::Cursor::new(vec![0u8; 16]);
        assert_eq!(copy_with_limit(&mut reader, &mut writer, 32).unwrap(), 16);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn computes_sha256_hex() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn rejects_tampered_manifest_signature() {
        let manifest = br#"{"version":"v1","assets":{}}"#;
        assert!(verify_manifest_signature(manifest, "not a signature").is_err());
    }

    // Signature generated by `tauri signer sign` for the bytes `hello`
    // using the updater key whose public key is embedded above.
    // If the updater key rotates, regenerate this fixture.
    const SAMPLE_SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVTcDJPQ2hKYWhqdXYvYU40cXZBUlQyZkUzdEpXaE1SR2ZtLzBjMmoySHVHVDJ4TkpORyt3ZW5lcGpWTXNlUnNta1d1d2U5TGFpdDFCT0E5dld2d0ZZR0V0aGlmb0JubmdzPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDoxNzk3NDE2MTE4CWZpbGU6ZmlsZS50eHQKeFgvckN5ZGhUVEhxd3BxUXd5TzdCMkJHdlh6Q09RRHdrdHoxUE9YazdIRFVwNlY5VUorT1p4SC9vaGtYMHNNWDBHd0t4SkxJOHRPc0Z2bHBzekc0Q1E9PQo=";

    #[test]
    fn verifies_base64_minisign_signature() {
        assert!(verify_manifest_signature(b"hello", SAMPLE_SIGNATURE).is_ok());
        assert!(verify_manifest_signature(b"tampered", SAMPLE_SIGNATURE).is_err());
    }

    #[test]
    fn cached_manifest_is_reverified_before_use() {
        let dir = std::env::temp_dir().join(format!(
            "vanta-manifest-cache-test-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).unwrap();
        store_verified_manifest_cache(&dir, b"hello", SAMPLE_SIGNATURE).unwrap();
        assert_eq!(load_verified_cached_manifest(&dir).unwrap(), b"hello");

        let (manifest_path, _) = manifest_cache_paths(&dir);
        fs::write(&manifest_path, b"tampered").unwrap();
        assert!(load_verified_cached_manifest(&dir).is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn selects_platform_asset_names() {
        assert_eq!(
            asset_name_for_platform("v1.19.35", "macos", "aarch64").as_deref(),
            Some("mihomo-darwin-arm64-v1.19.35.gz")
        );
        assert_eq!(
            asset_name_for_platform("v1.19.35", "macos", "x86_64").as_deref(),
            Some("mihomo-darwin-amd64-v1.19.35.gz")
        );
        assert_eq!(
            asset_name_for_platform("v1.19.35", "windows", "x86_64").as_deref(),
            Some("mihomo-windows-amd64-v1.19.35.zip")
        );
        assert_eq!(
            asset_name_for_platform("v1.19.35", "linux", "aarch64").as_deref(),
            Some("mihomo-linux-arm64-v1.19.35.gz")
        );
        assert_eq!(asset_name_for_platform("v1.19.35", "plan9", "x86_64"), None);
    }

    #[test]
    fn extracts_gzip_payload() {
        use flate2::write::GzEncoder;
        use flate2::Compression;
        use std::io::Write;

        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(b"mihomo-binary").expect("encode");
        let bytes = encoder.finish().expect("finish");

        let dest = std::env::temp_dir().join(format!(
            "vanta-core-updater-test-{}-{}.bin",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        extract_payload("mihomo-darwin-arm64-v1.0.0.gz", &bytes, &dest).expect("extract");
        assert_eq!(fs::read(&dest).expect("read"), b"mihomo-binary");
        let _ = fs::remove_file(&dest);
    }

    #[test]
    fn swaps_and_rolls_back_binary() {
        let dir = std::env::temp_dir().join(format!(
            "vanta-core-install-test-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&dir).expect("mkdir");
        let target = dir.join("mihomo");
        let staged = dir.join("staged");
        fs::write(&target, b"old").expect("write old");
        fs::write(&staged, b"new").expect("write new");

        let prev = install_binary(&staged, &target).expect("install");
        assert!(prev.is_some());
        assert_eq!(fs::read(&target).expect("read"), b"new");

        rollback_binary(&target, prev.as_deref());
        assert_eq!(fs::read(&target).expect("read"), b"old");

        let _ = fs::remove_dir_all(&dir);
    }
}
