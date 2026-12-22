use crate::core::models::{GeodataFileStatus, GeodataStatus};
use crate::t;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

/// Mihomo's MMDB-format GeoIP database (also what `GEOIP,` rules read by default).
pub const GEOIP_FILE: &str = "geoip.metadb";
/// Domain database backing `GEOSITE,` rules.
pub const GEOSITE_FILE: &str = "geosite.dat";
/// MMDB database backing `IP-ASN,` / `SRC-IP-ASN,` rules.
pub const ASN_FILE: &str = "ASN.mmdb";
/// Upstream asset name for the ASN database in MetaCubeX meta-rules-dat.
const ASN_UPSTREAM: &str = "GeoLite2-ASN.mmdb";

/// Core databases Mihomo needs when a profile references GEOIP/GEOSITE rules.
pub const BASE_GEODATA_FILES: [&str; 2] = [GEOIP_FILE, GEOSITE_FILE];
/// All Geo databases managed by the app. ASN is downloaded on demand.
pub const GEODATA_FILES: [&str; 3] = [GEOIP_FILE, GEOSITE_FILE, ASN_FILE];

pub const DEFAULT_GEODATA_BASE_URL: &str =
    "https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest";

/// Reject truncated payloads / HTML error pages before they overwrite a working database.
const MIN_DATABASE_BYTES: u64 = 512 * 1024;
/// Upper bound for offline local GeoData imports.
pub const MAX_LOCAL_GEODATA_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Debug)]
pub struct LocalGeodataSwap {
    target: PathBuf,
    prev: PathBuf,
    had_prev: bool,
}

impl LocalGeodataSwap {
    /// Remove the `.prev` backup after the caller has committed to the new
    /// database. Errors are surfaced instead of silently leaving a stale backup.
    pub fn commit(self) -> Result<(), String> {
        if !self.had_prev {
            return Ok(());
        }
        match fs::remove_file(&self.prev) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(t!(
                "geodata.replaceFileFailed",
                name = self.prev.display().to_string(),
                e = error
            )),
        }
    }

    /// Restore the previous database (or remove a newly added one), surfacing
    /// any filesystem failure so callers do not report a successful rollback
    /// when the new database is still active.
    pub fn rollback(self) -> Result<(), String> {
        if self.had_prev && self.prev.exists() {
            // Remove the replacement first: `rename` cannot overwrite an existing
            // destination on Windows, which would leave the new DB active after a
            // failed validation/reload while reporting an error to the user.
            remove_file_checked(&self.target, &self.target)?;
            fs::rename(&self.prev, &self.target).map_err(|error| {
                t!(
                    "geodata.replaceFileFailed",
                    name = self.target.display().to_string(),
                    e = error
                )
            })?;
            Ok(())
        } else {
            remove_file_checked(&self.target, &self.target)
        }
    }
}

fn remove_file_checked(path: &Path, name: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(t!(
            "geodata.replaceFileFailed",
            name = name.display().to_string(),
            e = error
        )),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum DatKind {
    GeoSite(Option<String>),
    GeoIp,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedLocalGeodata {
    pub file_name: &'static str,
    pub geosite_probe_code: Option<String>,
}

#[derive(Debug)]
pub struct PreparedLocalGeodata {
    pub file_name: &'static str,
    pub geosite_probe_code: Option<String>,
    staging_dir: PathBuf,
    staged_file: PathBuf,
    dest_dir: PathBuf,
}

impl PreparedLocalGeodata {
    pub fn validation_dir(&self) -> &Path {
        &self.staging_dir
    }

    pub fn install(self) -> Result<LocalGeodataSwap, String> {
        let canonical_name = self.file_name;
        let target = self.dest_dir.join(canonical_name);
        let prev = self.dest_dir.join(format!("{canonical_name}.prev"));
        let had_prev = target.exists();
        if had_prev {
            let _ = fs::remove_file(&prev);
            if let Err(err) = fs::rename(&target, &prev) {
                return Err(t!(
                    "geodata.replaceFileFailed",
                    name = canonical_name,
                    e = err
                ));
            }
        }
        if let Err(err) = fs::rename(&self.staged_file, &target) {
            let mut message = t!("geodata.replaceFileFailed", name = canonical_name, e = err);
            if had_prev && prev.exists() {
                if let Err(restore_err) = fs::rename(&prev, &target) {
                    message.push_str(&format!("; rollback: {restore_err}"));
                }
            }
            return Err(message);
        }
        Ok(LocalGeodataSwap {
            target,
            prev,
            had_prev,
        })
    }
}

impl Drop for PreparedLocalGeodata {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.staging_dir);
    }
}

fn is_safe_geosite_probe_code(code: &str) -> bool {
    !code.is_empty()
        && code.len() <= 64
        && code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'!'))
}

fn read_proto_varint(buf: &[u8], pos: &mut usize) -> Option<u64> {
    let mut result = 0u64;
    let mut shift = 0u32;
    while *pos < buf.len() && shift < 64 {
        let byte = buf[*pos];
        *pos += 1;
        result |= ((byte & 0x7f) as u64) << shift;
        if byte & 0x80 == 0 {
            return Some(result);
        }
        shift += 7;
    }
    None
}

fn read_proto_bytes<'a>(buf: &'a [u8], pos: &mut usize) -> Option<&'a [u8]> {
    let len = usize::try_from(read_proto_varint(buf, pos)?).ok()?;
    let end = pos.checked_add(len)?;
    if end > buf.len() {
        return None;
    }
    let slice = &buf[*pos..end];
    *pos = end;
    Some(slice)
}

fn skip_proto_field(buf: &[u8], pos: &mut usize, wire_type: u64) -> Option<()> {
    match wire_type {
        0 => {
            read_proto_varint(buf, pos)?;
            Some(())
        }
        1 => {
            *pos = pos.checked_add(8)?;
            (*pos <= buf.len()).then_some(())
        }
        2 => {
            read_proto_bytes(buf, pos)?;
            Some(())
        }
        5 => {
            *pos = pos.checked_add(4)?;
            (*pos <= buf.len()).then_some(())
        }
        _ => None,
    }
}

fn classify_dat_item(item: &[u8]) -> DatKind {
    let mut pos = 0usize;
    let mut has_domain_type = false;
    let mut has_domain_value = false;
    let mut has_cidr_ip = false;
    let mut has_cidr_prefix = false;

    while pos < item.len() {
        let Some(tag) = read_proto_varint(item, &mut pos) else {
            return DatKind::Unknown;
        };
        let field_num = tag >> 3;
        let wire_type = tag & 0x07;
        match (field_num, wire_type) {
            (1, 0) => {
                let Some(val) = read_proto_varint(item, &mut pos) else {
                    return DatKind::Unknown;
                };
                if val > 3 {
                    return DatKind::Unknown;
                }
                has_domain_type = true;
            }
            (2, 2) => {
                let Some(bytes) = read_proto_bytes(item, &mut pos) else {
                    return DatKind::Unknown;
                };
                if bytes.is_empty() || std::str::from_utf8(bytes).is_err() {
                    return DatKind::Unknown;
                }
                has_domain_value = true;
            }
            (1, 2) => {
                let Some(bytes) = read_proto_bytes(item, &mut pos) else {
                    return DatKind::Unknown;
                };
                if bytes.len() != 4 && bytes.len() != 16 {
                    return DatKind::Unknown;
                }
                has_cidr_ip = true;
            }
            (2, 0) => {
                let Some(prefix) = read_proto_varint(item, &mut pos) else {
                    return DatKind::Unknown;
                };
                if prefix > 128 {
                    return DatKind::Unknown;
                }
                has_cidr_prefix = true;
            }
            _ => {
                if skip_proto_field(item, &mut pos, wire_type).is_none() {
                    return DatKind::Unknown;
                }
            }
        }
    }

    if has_domain_value && !has_cidr_ip && !has_cidr_prefix {
        DatKind::GeoSite(None)
    } else if has_cidr_ip && !has_domain_type && !has_domain_value {
        DatKind::GeoIp
    } else {
        DatKind::Unknown
    }
}

fn inspect_dat_bytes(buf: &[u8]) -> DatKind {
    let mut pos = 0usize;
    let mut entries_checked = 0usize;

    while pos < buf.len() && entries_checked < 16 {
        let Some(tag) = read_proto_varint(buf, &mut pos) else {
            return DatKind::Unknown;
        };
        if tag != 0x0a {
            return DatKind::Unknown;
        }
        let Some(entry_len) =
            read_proto_varint(buf, &mut pos).and_then(|n| usize::try_from(n).ok())
        else {
            return DatKind::Unknown;
        };
        if entry_len == 0 {
            return DatKind::Unknown;
        }
        let exact_end = pos.checked_add(entry_len);
        let entry_end = exact_end.map_or(buf.len(), |end| end.min(buf.len()));
        let entry_slice = &buf[pos..entry_end];

        let mut inner = 0usize;
        let mut entry_code: Option<String> = None;
        while inner < entry_slice.len() {
            let Some(field_tag) = read_proto_varint(entry_slice, &mut inner) else {
                break;
            };
            let field_num = field_tag >> 3;
            let wire_type = field_tag & 0x07;
            match (field_num, wire_type) {
                (1, 2) => {
                    let Some(bytes) = read_proto_bytes(entry_slice, &mut inner) else {
                        return DatKind::Unknown;
                    };
                    let Ok(code_str) = std::str::from_utf8(bytes) else {
                        return DatKind::Unknown;
                    };
                    entry_code = Some(code_str.to_string());
                }
                (2, 2) => {
                    let Some(bytes) = read_proto_bytes(entry_slice, &mut inner) else {
                        return DatKind::Unknown;
                    };
                    if bytes.is_empty() {
                        return DatKind::Unknown;
                    }
                    return match classify_dat_item(bytes) {
                        DatKind::GeoSite(_) => DatKind::GeoSite(
                            entry_code
                                .as_deref()
                                .map(str::trim)
                                .filter(|code| is_safe_geosite_probe_code(code))
                                .map(str::to_ascii_lowercase),
                        ),
                        DatKind::GeoIp => DatKind::GeoIp,
                        DatKind::Unknown => DatKind::Unknown,
                    };
                }
                _ => {
                    if skip_proto_field(entry_slice, &mut inner, wire_type).is_none() {
                        return DatKind::Unknown;
                    }
                }
            }
        }

        if entry_code.is_none() {
            return DatKind::Unknown;
        }
        match exact_end {
            Some(end) if end <= buf.len() => {
                pos = end;
                entries_checked += 1;
            }
            _ => return DatKind::Unknown,
        }
    }

    DatKind::Unknown
}

const MMDB_METADATA_MARKER: &[u8] = b"\xab\xcd\xefMaxMind.com";
const MMDB_METADATA_MAX_TAIL_BYTES: u64 = 128 * 1024;

fn read_local_err(path: &Path, e: std::io::Error) -> String {
    t!(
        "geodata.readLocalSourceFailed",
        name = path.display().to_string(),
        e = e
    )
}

fn has_mmdb_metadata_marker(path: &Path) -> Result<bool, String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = fs::File::open(path).map_err(|e| read_local_err(path, e))?;
    let len = file.metadata().map_err(|e| read_local_err(path, e))?.len();
    let start = len.saturating_sub(MMDB_METADATA_MAX_TAIL_BYTES);
    file.seek(SeekFrom::Start(start))
        .map_err(|e| read_local_err(path, e))?;
    let mut tail = Vec::with_capacity((len - start) as usize);
    file.read_to_end(&mut tail)
        .map_err(|e| read_local_err(path, e))?;
    Ok(tail
        .windows(MMDB_METADATA_MARKER.len())
        .any(|window| window == MMDB_METADATA_MARKER))
}

fn inspect_dat_file(path: &Path) -> Result<DatKind, String> {
    use std::io::Read;
    let mut file = fs::File::open(path).map_err(|e| read_local_err(path, e))?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0usize;
    while total < buf.len() {
        let read = file
            .read(&mut buf[total..])
            .map_err(|e| read_local_err(path, e))?;
        if read == 0 {
            break;
        }
        total += read;
    }
    Ok(inspect_dat_bytes(&buf[..total]))
}

fn normalized_local_extension(source_path: &Path) -> Option<String> {
    source_path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.to_ascii_lowercase())
        .filter(|ext| matches!(ext.as_str(), "metadb" | "dat" | "mmdb"))
}

pub fn detect_local_geodata_target(
    source_path: &Path,
    staged_path: &Path,
) -> Result<DetectedLocalGeodata, String> {
    let Some(ext) = normalized_local_extension(source_path) else {
        return Err(t!("geodata.unsupportedLocalFormat"));
    };

    match ext.as_str() {
        "metadb" | "mmdb" => {
            let reader = maxminddb::Reader::open_readfile(staged_path)
                .map_err(|_| t!("geodata.unrecognizedLocalDatabase"))?;
            let db_type = reader.metadata.database_type.to_ascii_uppercase();
            if db_type.contains("ASN") {
                Ok(DetectedLocalGeodata {
                    file_name: ASN_FILE,
                    geosite_probe_code: None,
                })
            } else if db_type.contains("META-GEOIP")
                || db_type.contains("SING-GEOIP")
                || db_type.contains("COUNTRY")
                || db_type.contains("CITY")
                || ext == "metadb"
            {
                Ok(DetectedLocalGeodata {
                    file_name: GEOIP_FILE,
                    geosite_probe_code: None,
                })
            } else {
                Err(t!("geodata.unrecognizedLocalDatabase"))
            }
        }
        "dat" => {
            if has_mmdb_metadata_marker(staged_path)? {
                return Err(t!("geodata.unrecognizedLocalDatabase"));
            }
            match inspect_dat_file(staged_path)? {
                DatKind::GeoSite(probe_code) => Ok(DetectedLocalGeodata {
                    file_name: GEOSITE_FILE,
                    geosite_probe_code: probe_code,
                }),
                DatKind::GeoIp => Err(t!("geodata.geoipDatNotSupported")),
                DatKind::Unknown => Err(t!("geodata.unrecognizedLocalDatabase")),
            }
        }
        _ => Err(t!("geodata.unsupportedLocalFormat")),
    }
}

pub fn prepare_local_geodata(
    dest_dir: &Path,
    source_path: &Path,
) -> Result<PreparedLocalGeodata, String> {
    if normalized_local_extension(source_path).is_none() {
        return Err(t!("geodata.unsupportedLocalFormat"));
    }
    let display_name = source_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("geodata");
    let mut source_options = fs::OpenOptions::new();
    source_options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        source_options.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        source_options.custom_flags(0x0020_0000);
    }
    let mut src = source_options.open(source_path).map_err(|e| {
        #[cfg(unix)]
        if e.raw_os_error() == Some(libc::ELOOP) {
            return t!("geodata.localSourceNotRegularFile", name = display_name);
        }
        t!("geodata.readLocalSourceFailed", name = display_name, e = e)
    })?;
    let meta = src
        .metadata()
        .map_err(|e| t!("geodata.readLocalSourceFailed", name = display_name, e = e))?;
    if !meta.is_file() {
        return Err(t!("geodata.localSourceNotRegularFile", name = display_name));
    }
    if meta.len() == 0 {
        return Err(t!("geodata.localSourceEmpty", name = display_name));
    }
    if meta.len() > MAX_LOCAL_GEODATA_BYTES {
        return Err(t!("geodata.fileTooLarge", name = display_name));
    }

    fs::create_dir_all(dest_dir).map_err(|e| t!("geodata.createDataDirFailed", e = e))?;
    let staging_dir = dest_dir.join(format!(".geodata-import-{}", uuid::Uuid::new_v4().simple()));
    fs::create_dir_all(&staging_dir).map_err(|e| t!("geodata.createDataDirFailed", e = e))?;

    let stage_result = (|| -> Result<PreparedLocalGeodata, String> {
        use std::io::Read;
        let raw_temp = staging_dir.join(".candidate");
        let mut dst = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&raw_temp)
            .map_err(|e| t!("geodata.writeFileFailed", name = display_name, e = e))?;
        let copied = std::io::copy(
            &mut src.by_ref().take(MAX_LOCAL_GEODATA_BYTES + 1),
            &mut dst,
        )
        .map_err(|e| t!("geodata.writeFileFailed", name = display_name, e = e))?;
        if copied == 0 {
            return Err(t!("geodata.localSourceEmpty", name = display_name));
        }
        if copied > MAX_LOCAL_GEODATA_BYTES {
            return Err(t!("geodata.fileTooLarge", name = display_name));
        }
        dst.sync_all()
            .map_err(|e| t!("geodata.writeFileFailed", name = display_name, e = e))?;
        drop(dst);

        let detected = detect_local_geodata_target(source_path, &raw_temp)?;
        let staged_file = staging_dir.join(detected.file_name);
        fs::rename(&raw_temp, &staged_file).map_err(|e| {
            t!(
                "geodata.replaceFileFailed",
                name = detected.file_name,
                e = e
            )
        })?;

        Ok(PreparedLocalGeodata {
            file_name: detected.file_name,
            geosite_probe_code: detected.geosite_probe_code,
            staging_dir: staging_dir.clone(),
            staged_file,
            dest_dir: dest_dir.to_path_buf(),
        })
    })();

    if stage_result.is_err() {
        let _ = fs::remove_dir_all(&staging_dir);
    }
    stage_result
}

/// Validate and atomically swap a user-selected local Geo database into `dest_dir`,
/// keeping the previous file as `<name>.prev` so callers can roll back on reload failure.
#[cfg(test)]
pub fn stage_local_geodata(
    dest_dir: &Path,
    source_path: &Path,
) -> Result<(&'static str, LocalGeodataSwap), String> {
    let prepared = prepare_local_geodata(dest_dir, source_path)?;
    let file_name = prepared.file_name;
    let swap = prepared.install()?;
    Ok((file_name, swap))
}

fn rule_has(rule: &str, prefixes: &[&str], tokens: &[&str]) -> bool {
    let normalized = rule
        .trim()
        .trim_start_matches(&['-', ' ', '"', '\''][..])
        .trim_end_matches(&['"', '\''][..])
        .trim();
    let upper = normalized.to_ascii_uppercase();
    prefixes.iter().any(|prefix| upper.starts_with(prefix))
        || tokens.iter().any(|token| upper.contains(token))
}

fn rule_references_geoip(rule: &str) -> bool {
    rule_has(rule, &["GEOIP,", "SRC-GEOIP,"], &["(GEOIP,", "(SRC-GEOIP,"])
}

fn rule_references_geosite(rule: &str) -> bool {
    rule_has(rule, &["GEOSITE,"], &["(GEOSITE,"])
}

fn rule_references_asn(rule: &str) -> bool {
    rule_has(
        rule,
        &["IP-ASN,", "SRC-IP-ASN,"],
        &["(IP-ASN,", "(SRC-IP-ASN,"],
    )
}

fn rule_references_geodata(rule: &str) -> bool {
    rule_references_geoip(rule) || rule_references_geosite(rule) || rule_references_asn(rule)
}

/// Does this synthesized config reference any geo database?
///
/// Mihomo hard-fails config loading for `GEOIP` / `GEOSITE` / `IP-ASN` rules when the
/// database is missing and cannot be downloaded, so startup strips geo rules into a
/// bootstrap config until the proxy is connected and the databases finish downloading.
pub fn references_geodata(yaml: &str) -> bool {
    yaml.lines().any(|line| {
        if rule_references_geodata(line) {
            return true;
        }
        let lower = line
            .trim()
            .trim_start_matches(&['-', ' ', '"', '\''][..])
            .to_ascii_lowercase();
        lower.contains("geosite:")
            || lower
                .strip_prefix("geoip:")
                .is_some_and(|value| value.trim() != "false")
    })
}

/// Does this synthesized config contain `IP-ASN` / `SRC-IP-ASN` rules?
pub fn references_asn(yaml: &str) -> bool {
    yaml.lines().any(rule_references_asn)
}

fn dns_entry_references_geosite(value: &serde_yaml_ng::Value) -> bool {
    value
        .as_str()
        .is_some_and(|s| s.to_ascii_lowercase().contains("geosite:"))
}

fn dns_entry_references_geoip(value: &serde_yaml_ng::Value) -> bool {
    value
        .as_str()
        .is_some_and(|s| s.to_ascii_lowercase().contains("geoip:"))
}

/// Files required by the given synthesized config. ASN is only included when the
/// profile actually references `IP-ASN` / `SRC-IP-ASN` rules.
pub fn required_files(yaml: &str) -> Vec<&'static str> {
    if !references_geodata(yaml) {
        return Vec::new();
    }
    let mut files = BASE_GEODATA_FILES.to_vec();
    if references_asn(yaml) {
        files.push(ASN_FILE);
    }
    files
}

/// Add a synthetic first rule referencing `file_name`'s database so a
/// `mihomo -t` validation loads/parses the database even when the active
/// profile has no rule that references it. Used when importing a local
/// database; the returned YAML is for validation only and must never be
/// written as the runtime config.
#[cfg(test)]
pub fn yaml_with_forced_geodata_reference(yaml: &str, file_name: &str) -> Result<String, String> {
    yaml_with_forced_geodata_reference_probe(yaml, file_name, None)
}

pub fn yaml_with_forced_geodata_reference_probe(
    yaml: &str,
    file_name: &str,
    geosite_code: Option<&str>,
) -> Result<String, String> {
    let probe_rule: String = match file_name {
        GEOIP_FILE => "GEOIP,CN,DIRECT".to_string(),
        GEOSITE_FILE => {
            let code = geosite_code
                .map(str::trim)
                .filter(|code| is_safe_geosite_probe_code(code))
                .unwrap_or("cn");
            format!("GEOSITE,{code},DIRECT")
        }
        ASN_FILE => "IP-ASN,13335,DIRECT".to_string(),
        _ => return Err(t!("geodata.invalidLocalFileName", name = file_name)),
    };
    let mut doc: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(yaml).map_err(|e| t!("geodata.stripTempGeoRulesFailed", e = e))?;
    let Some(root) = doc.as_mapping_mut() else {
        return Err(t!(
            "geodata.stripTempGeoRulesFailed",
            e = "config root is not a mapping"
        ));
    };
    let rules = root
        .entry(serde_yaml_ng::Value::from("rules"))
        .or_insert_with(|| serde_yaml_ng::Value::Sequence(Vec::new()));
    let Some(sequence) = rules.as_sequence_mut() else {
        return Err(t!(
            "geodata.stripTempGeoRulesFailed",
            e = "rules is not a sequence"
        ));
    };
    sequence.insert(0, serde_yaml_ng::Value::from(probe_rule));
    serde_yaml_ng::to_string(&doc).map_err(|e| t!("geodata.stripTempGeoRulesFailed", e = e))
}

/// Databases that a refresh should download. Manual updates include the optional ASN
/// database; automatic/bootstrap updates download it only when required by the profile
/// or already present on disk (so all databases stay on the same release).
pub fn download_targets(
    runtime_dir: &Path,
    yaml: &str,
    include_optional_asn: bool,
) -> Vec<&'static str> {
    if include_optional_asn {
        return GEODATA_FILES.to_vec();
    }
    let mut targets = BASE_GEODATA_FILES.to_vec();
    if references_asn(yaml) || runtime_dir.join(ASN_FILE).is_file() {
        targets.push(ASN_FILE);
    }
    targets
}

/// Strip geo-dependent rules and DNS geo filters for the missing databases only, so
/// Mihomo can start and connect before the proxy downloads them. Missing ASN strips
/// only ASN rules and leaves working GEOIP/GEOSITE rules intact.
pub fn strip_missing_geodata_references(yaml: &str, missing: &[&str]) -> Result<String, String> {
    if missing.is_empty() {
        return Ok(yaml.to_string());
    }
    let missing_geoip = missing.contains(&GEOIP_FILE);
    let missing_geosite = missing.contains(&GEOSITE_FILE);
    let missing_asn = missing.contains(&ASN_FILE);
    let mut doc: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(yaml).map_err(|e| t!("geodata.stripTempGeoRulesFailed", e = e))?;

    if let Some(root) = doc.as_mapping_mut() {
        if let Some(rules) = root.get_mut("rules").and_then(|v| v.as_sequence_mut()) {
            rules.retain(|entry| {
                let Some(rule) = entry.as_str() else {
                    return true;
                };
                !((missing_geoip && rule_references_geoip(rule))
                    || (missing_geosite && rule_references_geosite(rule))
                    || (missing_asn && rule_references_asn(rule)))
            });
        }

        if missing_geoip || missing_geosite {
            let depends_on_missing_dns_geodata = |value: &serde_yaml_ng::Value| {
                (missing_geosite && dns_entry_references_geosite(value))
                    || (missing_geoip && dns_entry_references_geoip(value))
            };
            if let Some(dns) = root.get_mut("dns").and_then(|v| v.as_mapping_mut()) {
                let mut drop_policy = false;
                if let Some(policy) = dns
                    .get_mut("nameserver-policy")
                    .and_then(|v| v.as_mapping_mut())
                {
                    policy.retain(|key, _| !depends_on_missing_dns_geodata(key));
                    drop_policy = policy.is_empty();
                }
                if drop_policy {
                    dns.remove("nameserver-policy");
                }

                if let Some(fake_ip_filter) = dns
                    .get_mut("fake-ip-filter")
                    .and_then(|v| v.as_sequence_mut())
                {
                    fake_ip_filter.retain(|entry| !depends_on_missing_dns_geodata(entry));
                }

                if let Some(filter) = dns
                    .get_mut("fallback-filter")
                    .and_then(|v| v.as_mapping_mut())
                {
                    // Mihomo defaults `fallback-filter.geoip` to true when omitted.
                    if missing_geoip {
                        filter.insert(
                            serde_yaml_ng::Value::String("geoip".to_string()),
                            serde_yaml_ng::Value::Bool(false),
                        );
                        filter.remove("geoip-code");
                    }
                    if missing_geosite {
                        filter.remove("geosite");
                    }
                } else if missing_geoip
                    && dns
                        .get("fallback")
                        .and_then(|v| v.as_sequence())
                        .is_some_and(|seq| !seq.is_empty())
                {
                    let mut filter = serde_yaml_ng::Mapping::new();
                    filter.insert(
                        serde_yaml_ng::Value::String("geoip".to_string()),
                        serde_yaml_ng::Value::Bool(false),
                    );
                    dns.insert(
                        serde_yaml_ng::Value::String("fallback-filter".to_string()),
                        serde_yaml_ng::Value::Mapping(filter),
                    );
                }
            }
        }
    }

    serde_yaml_ng::to_string(&doc).map_err(|e| t!("geodata.stripTempGeoRulesFailed", e = e))
}

/// Recognize Mihomo's geodata failures so the surfaced error can carry an actionable hint.
pub fn is_geodata_error(message: &str) -> bool {
    const NEEDLES: [&str; 9] = [
        "can't initial GeoIP",
        "can't initial GeoSite",
        "can't initial ASN",
        "can't download GeoSite.dat",
        "can't download MMDB",
        "can't download ASN",
        "Can't find GeoIP",
        "Can't find GeoSite",
        "Can't find ASN",
    ];
    NEEDLES.iter().any(|needle| message.contains(needle))
}

/// Return which Geo databases required by the config are missing from the runtime directory.
pub fn missing_geodata(runtime_dir: &Path, yaml: &str) -> Vec<&'static str> {
    required_files(yaml)
        .into_iter()
        .filter(|name| !runtime_dir.join(name).is_file())
        .collect()
}

/// Actionable suffix for the `mihomo -t` failure message.
pub fn missing_geodata_hint(missing: &[&str]) -> Option<String> {
    if missing.is_empty() {
        return None;
    }
    Some(t!(
        "geodata.missingGeoDatabases",
        arg0 = missing.join(" / ")
    ))
}

pub fn label_for(name: &str) -> &'static str {
    match name {
        GEOIP_FILE => "GeoIP",
        GEOSITE_FILE => "GeoSite",
        ASN_FILE => "ASN",
        _ => "Geo",
    }
}

/// Download base URL used for display and (in debug builds) mirror overrides.
/// Release builds always use the HTTPS default; actual downloads verify the
/// SHA-256 against the upstream `.sha256sum` asset.
pub fn geodata_base_url() -> String {
    #[cfg(debug_assertions)]
    if let Ok(value) = std::env::var("GEODATA_BASE_URL") {
        let value = value.trim().to_string();
        if value.starts_with("https://") {
            return value;
        }
    }
    DEFAULT_GEODATA_BASE_URL.to_string()
}

pub fn status(runtime_dir: &Path, auto_update: bool, interval_hours: u32) -> GeodataStatus {
    let files = GEODATA_FILES
        .iter()
        .map(|name| {
            let meta = fs::metadata(runtime_dir.join(name)).ok();
            GeodataFileStatus {
                name: (*name).to_string(),
                label: label_for(name).to_string(),
                present: meta.is_some(),
                optional: *name == ASN_FILE,
                size_bytes: meta.as_ref().map(|m| m.len()).unwrap_or(0),
                updated_at: meta
                    .and_then(|m| m.modified().ok())
                    .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                    .map(|elapsed| elapsed.as_millis() as i64)
                    .unwrap_or(0),
            }
        })
        .collect();

    GeodataStatus {
        files,
        auto_update,
        update_interval_hours: interval_hours,
        source: geodata_base_url(),
    }
}

/// Is a background refresh due? A missing base database always counts as due; ASN is
/// only required when the profile uses ASN rules, but once downloaded it is refreshed too.
pub fn is_geodata_due(runtime_dir: &Path, yaml: &str, interval_hours: u32, now_ms: i64) -> bool {
    if interval_hours == 0 {
        return false;
    }

    let mut oldest: Option<i64> = None;
    for name in download_targets(runtime_dir, yaml, false) {
        let Ok(meta) = fs::metadata(runtime_dir.join(name)) else {
            return true;
        };
        let Ok(modified) = meta.modified() else {
            return true;
        };
        let Ok(elapsed) = modified.duration_since(UNIX_EPOCH) else {
            return true;
        };
        let timestamp = elapsed.as_millis() as i64;
        oldest = Some(oldest.map_or(timestamp, |current| current.min(timestamp)));
    }

    match oldest {
        Some(timestamp) => {
            crate::core::interval::is_interval_due(timestamp, interval_hours, now_ms)
        }
        None => true,
    }
}

fn ensure_payload_size(name: &str, len: u64) -> Result<(), String> {
    if len < MIN_DATABASE_BYTES {
        return Err(t!("geodata.geodataUnexpectedSize", name = name, len = len));
    }
    Ok(())
}

/// Remove staging dirs left behind by a crashed earlier download.
fn cleanup_stale_staging(dest: &Path) {
    let Ok(entries) = fs::read_dir(dest) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with(".geodata-staging-") {
            continue;
        }
        let stale = entry
            .metadata()
            .ok()
            .and_then(|meta| meta.modified().ok())
            .and_then(|modified| modified.elapsed().ok())
            .map(|age| age > Duration::from_secs(3600))
            .unwrap_or(false);
        if stale {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

fn geodata_urls_for_base(base: &str, name: &str) -> (String, String) {
    let base = base.trim_end_matches('/');
    (format!("{base}/{name}"), format!("{base}/{name}.sha256sum"))
}

fn upstream_asset(name: &str) -> &str {
    if name == ASN_FILE {
        ASN_UPSTREAM
    } else {
        name
    }
}

fn geodata_download_urls(name: &str) -> (String, String) {
    geodata_urls_for_base(&geodata_base_url(), upstream_asset(name))
}

/// Parse the SHA-256 out of an upstream `.sha256sum` asset (first 64-hex token).
fn parse_upstream_sha256(text: &str) -> Option<String> {
    text.split_whitespace()
        .find(|token| token.len() == 64 && token.chars().all(|c| c.is_ascii_hexdigit()))
        .map(|token| token.to_ascii_lowercase())
}

const MAX_CHECKSUM_BYTES: usize = 4096;

async fn fetch_upstream_checksum(
    client: &reqwest::Client,
    url: &str,
    name: &str,
) -> Result<String, String> {
    let response = client.get(url).send().await.map_err(|e| {
        t!(
            "geodata.readChecksumFileFailed",
            name = name,
            url = url,
            e = e
        )
    })?;
    if !response.status().is_success() {
        return Err(t!(
            "geodata.readChecksumFileHttpError",
            arg0 = response.status(),
            name = name,
            url = url
        ));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|e| t!("geodata.readChecksumResponseFailed", name = name, e = e))?;
    if bytes.len() > MAX_CHECKSUM_BYTES {
        return Err(t!("geodata.checksumTooLarge", name = name));
    }
    let text =
        std::str::from_utf8(&bytes).map_err(|_| t!("geodata.checksumNotUtf8", name = name))?;
    parse_upstream_sha256(text).ok_or_else(|| t!("geodata.invalidChecksumFormat", name = name))
}

struct CommittedDatabase {
    target: PathBuf,
    backup: PathBuf,
    had_prev: bool,
}

fn rollback_committed_databases(committed: &[CommittedDatabase]) -> Vec<String> {
    let mut errors = Vec::new();
    for entry in committed.iter().rev() {
        if let Err(error) = fs::remove_file(&entry.target) {
            if error.kind() != std::io::ErrorKind::NotFound {
                errors.push(format!("{}: {error}", entry.target.display()));
            }
        }
        if entry.had_prev {
            if let Err(error) = fs::rename(&entry.backup, &entry.target) {
                errors.push(format!("{}: {error}", entry.target.display()));
            }
        }
    }
    errors
}

/// Commit all staged databases as one logical replace: existing targets are
/// moved to private backups first, and any failure restores every already
/// replaced target (and removes newly created ones) before returning an error.
fn commit_staged_databases(
    staged: &[(PathBuf, PathBuf, &'static str)],
    staging: &Path,
) -> Result<Vec<&'static str>, String> {
    let mut committed: Vec<CommittedDatabase> = Vec::new();
    let mut downloaded: Vec<&'static str> = Vec::new();

    let result = (|| -> Result<(), String> {
        for (temp, target, name) in staged {
            let backup = staging.join(format!(".{name}.prev"));
            let _ = fs::remove_file(&backup);
            let had_prev = match fs::symlink_metadata(target) {
                Ok(meta) if meta.is_file() => true,
                Ok(_) => {
                    let rollback_errors = rollback_committed_databases(&committed);
                    let mut message = t!(
                        "geodata.replaceFileFailed",
                        name = name,
                        e = format!("{} is not a regular file", target.display())
                    );
                    if !rollback_errors.is_empty() {
                        message.push_str(&format!("; rollback: {}", rollback_errors.join("; ")));
                    }
                    return Err(message);
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
                Err(error) => {
                    let rollback_errors = rollback_committed_databases(&committed);
                    let mut message = t!("geodata.replaceFileFailed", name = name, e = error);
                    if !rollback_errors.is_empty() {
                        message.push_str(&format!("; rollback: {}", rollback_errors.join("; ")));
                    }
                    return Err(message);
                }
            };

            if had_prev {
                if let Err(error) = fs::rename(target, &backup) {
                    let rollback_errors = rollback_committed_databases(&committed);
                    let mut message = t!("geodata.replaceFileFailed", name = name, e = error);
                    if !rollback_errors.is_empty() {
                        message.push_str(&format!("; rollback: {}", rollback_errors.join("; ")));
                    }
                    return Err(message);
                }
            }

            if let Err(error) = fs::rename(temp, target) {
                let mut rollback_errors = rollback_committed_databases(&committed);
                if had_prev {
                    let _ = fs::remove_file(target);
                    if let Err(restore_error) = fs::rename(&backup, target) {
                        rollback_errors.push(format!("{}: {restore_error}", target.display()));
                    }
                }
                let mut message = t!("geodata.replaceFileFailed", name = name, e = error);
                if !rollback_errors.is_empty() {
                    message.push_str(&format!("; rollback: {}", rollback_errors.join("; ")));
                }
                return Err(message);
            }

            committed.push(CommittedDatabase {
                target: target.clone(),
                backup,
                had_prev,
            });
            downloaded.push(*name);
        }
        Ok(())
    })();

    match result {
        Ok(()) => {
            for entry in &committed {
                if entry.had_prev {
                    let _ = fs::remove_file(&entry.backup);
                }
            }
            let _ = fs::remove_dir_all(staging);
            Ok(downloaded)
        }
        Err(error) => {
            let _ = fs::remove_dir_all(staging);
            Err(error)
        }
    }
}

/// Download the requested databases into `dest` via the given proxy URL (when provided),
/// replacing each file atomically. Files not listed in `targets` are left untouched.
///
/// A failed download leaves the previous databases untouched, so a flaky network can
/// never downgrade the app from "working" to "core refuses to start".
pub async fn download_databases(
    dest: &Path,
    proxy_url: Option<&str>,
    targets: &[&'static str],
) -> Result<Vec<&'static str>, String> {
    fs::create_dir_all(dest).map_err(|e| t!("geodata.createDataDirFailed", e = e))?;

    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(180))
        .user_agent(concat!("vanta-desktop/", env!("CARGO_PKG_VERSION")));
    if let Some(proxy) = proxy_url {
        let reqwest_proxy = reqwest::Proxy::all(proxy)
            .map_err(|e| t!("geodata.configureProxyClientFailed", e = e))?;
        builder = builder.proxy(reqwest_proxy);
    }
    let client = builder
        .build()
        .map_err(|e| t!("updater.core.createDownloadClientFailed", e = e))?;

    // Geo databases come straight from the upstream meta-rules-dat release and are
    // verified against the matching upstream `.sha256sum` assets; they are independent
    // of our own app/core release manifest.
    // Stage into a private directory so an interrupted download never leaves partial files.
    let staging = dest.join(format!(
        ".geodata-staging-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    ));
    cleanup_stale_staging(dest);
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| t!("geodata.createTempDownloadDirFailed", e = e))?;
    struct StagingCleanup(PathBuf);
    impl Drop for StagingCleanup {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let _staging_cleanup = StagingCleanup(staging.clone());
    let mut staged: Vec<(PathBuf, PathBuf, &'static str)> = Vec::new();

    for name in targets.iter().copied() {
        let (url, checksum_url) = geodata_download_urls(name);
        let expected_sha = fetch_upstream_checksum(&client, &checksum_url, name).await?;
        let response = client.get(&url).send().await.map_err(|e| {
            t!(
                "geodata.geodataDownloadFailed",
                name = name,
                url = url,
                e = e
            )
        })?;
        if !response.status().is_success() {
            return Err(t!(
                "geodata.geodataDownloadHttpError",
                arg0 = response.status(),
                name = name,
                url = url
            ));
        }
        const MAX_GEODATA_BYTES: usize = 64 * 1024 * 1024;
        let bytes = crate::core::read_response_bytes_limited(
            response,
            MAX_GEODATA_BYTES,
            || t!("geodata.fileTooLarge", name = name),
            |e| t!("geodata.readResponseFailed", name = name, e = e),
        )
        .await?;
        let digest = crate::core::core_updater::sha256_hex(&bytes);
        if !digest.eq_ignore_ascii_case(&expected_sha) {
            return Err(t!(
                "geodata.checksumMismatch",
                name = name,
                expected_sha = expected_sha,
                digest = digest
            ));
        }
        ensure_payload_size(name, bytes.len() as u64)?;

        let temp = staging.join(name);
        fs::write(&temp, &bytes).map_err(|e| t!("geodata.writeFileFailed", name = name, e = e))?;
        staged.push((temp, dest.join(name), name));
    }

    // Commit only after every database downloaded successfully, so a flaky network
    // never leaves databases from two different releases on disk. The commit is
    // transactional: a failed rename restores every already-replaced database.
    commit_staged_databases(&staged, &staging)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("tmp")
            .join(format!("geodata-{tag}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn write(path: &Path, content: &str) {
        fs::write(path, content).expect("write fixture");
    }

    #[test]
    fn detects_geo_rules_and_dns_policies() {
        assert!(references_geodata(
            "rules:\n  - GEOIP,CN,DIRECT\n  - MATCH,PROXY\n"
        ));
        assert!(references_geodata(
            "rules:\n  - GEOSITE,youtube,PROXY\n  - MATCH,PROXY\n"
        ));
        assert!(references_geodata(
            "rules:\n  - IP-ASN,4134,DIRECT\n  - MATCH,PROXY\n"
        ));
        assert!(references_geodata(
            "rules:\n  - \"GEOSITE,netflix,PROXY\"\n  - MATCH,PROXY\n"
        ));
        assert!(references_geodata(
            "dns:\n  nameserver-policy:\n    \"geosite:cn\": 223.5.5.5\n"
        ));
        assert!(references_geodata(
            "dns:\n  fallback-filter:\n    geoip: true\n"
        ));
        assert!(!references_geodata(
            "rules:\n  - DOMAIN-SUFFIX,example.com,PROXY\n  - IP-CIDR,10.0.0.0/8,DIRECT\n  - MATCH,PROXY\n"
        ));
    }

    fn encode_mmdb_string(out: &mut Vec<u8>, s: &str) {
        let bytes = s.as_bytes();
        assert!(bytes.len() <= 28);
        out.push(0x40 | (bytes.len() as u8));
        out.extend_from_slice(bytes);
    }

    fn minimal_mmdb_bytes(database_type: &str) -> Vec<u8> {
        let mut out = vec![0u8; 6 + 16];
        out.extend_from_slice(b"\xab\xcd\xefMaxMind.com");
        out.push(0xe0 | 9);
        encode_mmdb_string(&mut out, "binary_format_major_version");
        out.extend_from_slice(&[0xa1, 2]);
        encode_mmdb_string(&mut out, "binary_format_minor_version");
        out.push(0xa0);
        encode_mmdb_string(&mut out, "build_epoch");
        out.extend_from_slice(&[0x00, 2]);
        encode_mmdb_string(&mut out, "database_type");
        encode_mmdb_string(&mut out, database_type);
        encode_mmdb_string(&mut out, "description");
        out.push(0xe0);
        encode_mmdb_string(&mut out, "ip_version");
        out.extend_from_slice(&[0xa1, 6]);
        encode_mmdb_string(&mut out, "languages");
        out.extend_from_slice(&[0x00, 4]);
        encode_mmdb_string(&mut out, "node_count");
        out.extend_from_slice(&[0xc1, 1]);
        encode_mmdb_string(&mut out, "record_size");
        out.extend_from_slice(&[0xa1, 24]);
        out
    }

    fn minimal_geosite_dat_bytes_for_code(code: &str, include_domain_type: bool) -> Vec<u8> {
        let mut domain = Vec::new();
        if include_domain_type {
            domain.extend_from_slice(&[0x08, 3]);
        }
        domain.push(0x12);
        domain.push(b"example.com".len() as u8);
        domain.extend_from_slice(b"example.com");

        let mut entry = Vec::new();
        entry.push(0x0a);
        entry.push(code.len() as u8);
        entry.extend_from_slice(code.as_bytes());
        entry.push(0x12);
        entry.push(domain.len() as u8);
        entry.extend_from_slice(&domain);

        let mut out = vec![0x0a, entry.len() as u8];
        out.extend_from_slice(&entry);
        out
    }

    fn minimal_geosite_dat_bytes(include_domain_type: bool) -> Vec<u8> {
        minimal_geosite_dat_bytes_for_code("cn", include_domain_type)
    }

    fn minimal_geoip_dat_bytes() -> Vec<u8> {
        let cidr = vec![0x0a, 4, 1, 0, 1, 0, 0x10, 24];
        let mut entry = vec![0x0a, 2, b'C', b'N', 0x12, cidr.len() as u8];
        entry.extend_from_slice(&cidr);
        let mut out = vec![0x0a, entry.len() as u8];
        out.extend_from_slice(&entry);
        out
    }

    #[test]
    fn stage_local_geodata_auto_detects_formats_and_rejects_invalid_files() {
        let dest = temp_dir("local-detect-dest");
        let src_dir = temp_dir("local-detect-src");

        let geoip = src_dir.join("custom-geoip.metadb");
        fs::write(&geoip, minimal_mmdb_bytes("Meta-geoip0")).unwrap();
        let (detected, swap) = stage_local_geodata(&dest, &geoip).unwrap();
        assert_eq!(detected, GEOIP_FILE);
        swap.commit().unwrap();

        let asn = src_dir.join("GeoLite2-ASN.mmdb");
        fs::write(&asn, minimal_mmdb_bytes("GeoLite2-ASN")).unwrap();
        let (detected, swap) = stage_local_geodata(&dest, &asn).unwrap();
        assert_eq!(detected, ASN_FILE);
        swap.commit().unwrap();

        let asn_as_metadb = src_dir.join("renamed-asn.metadb");
        fs::write(&asn_as_metadb, minimal_mmdb_bytes("GeoLite2-ASN")).unwrap();
        let (detected, swap) = stage_local_geodata(&dest, &asn_as_metadb).unwrap();
        assert_eq!(detected, ASN_FILE);
        swap.commit().unwrap();

        let country_mmdb = src_dir.join("Country.mmdb");
        fs::write(&country_mmdb, minimal_mmdb_bytes("GeoLite2-Country")).unwrap();
        let (detected, swap) = stage_local_geodata(&dest, &country_mmdb).unwrap();
        assert_eq!(detected, GEOIP_FILE);
        swap.commit().unwrap();

        let isp_mmdb = src_dir.join("GeoIP2-ISP.mmdb");
        fs::write(&isp_mmdb, minimal_mmdb_bytes("GeoIP2-ISP")).unwrap();
        assert!(stage_local_geodata(&dest, &isp_mmdb).is_err());

        let geosite_plain = src_dir.join("geosite-plain.dat");
        fs::write(&geosite_plain, minimal_geosite_dat_bytes(false)).unwrap();
        let (detected, swap) = stage_local_geodata(&dest, &geosite_plain).unwrap();
        assert_eq!(detected, GEOSITE_FILE);
        swap.commit().unwrap();

        let geoip_dat = src_dir.join("custom.dat");
        fs::write(&geoip_dat, minimal_geoip_dat_bytes()).unwrap();
        let err = stage_local_geodata(&dest, &geoip_dat).unwrap_err();
        assert!(err.contains(".metadb"), "unexpected error: {err}");

        let garbage_dat = src_dir.join("garbage.dat");
        write(&garbage_dat, "not-a-protobuf");
        assert!(stage_local_geodata(&dest, &garbage_dat).is_err());

        let mmdb_as_dat = src_dir.join("disguised.dat");
        fs::write(&mmdb_as_dat, minimal_mmdb_bytes("Meta-geoip0")).unwrap();
        assert!(stage_local_geodata(&dest, &mmdb_as_dat).is_err());

        let txt = src_dir.join("notes.txt");
        write(&txt, "hello");
        assert!(stage_local_geodata(&dest, &txt).is_err());

        let custom_geosite = src_dir.join("custom-only-openai.dat");
        fs::write(
            &custom_geosite,
            minimal_geosite_dat_bytes_for_code("OPENAI", true),
        )
        .unwrap();
        let prepared = prepare_local_geodata(&dest, &custom_geosite).unwrap();
        assert_eq!(prepared.file_name, GEOSITE_FILE);
        assert_eq!(prepared.geosite_probe_code.as_deref(), Some("openai"));
        let forced = yaml_with_forced_geodata_reference_probe(
            "rules:\n  - MATCH,DIRECT\n",
            prepared.file_name,
            prepared.geosite_probe_code.as_deref(),
        )
        .unwrap();
        assert!(forced.contains("GEOSITE,openai,DIRECT"), "forced: {forced}");
        let staging_dir = prepared.validation_dir().to_path_buf();
        assert!(staging_dir.join(GEOSITE_FILE).is_file());
        drop(prepared);
        assert!(!staging_dir.exists());

        let fallback_yaml = "\
dns:
  enable: true
  nameserver:
    - https://1.1.1.1/dns-query
  fallback:
    - https://8.8.8.8/dns-query
rules:
  - GEOSITE,openai,DIRECT
  - MATCH,DIRECT
";
        let stripped = strip_missing_geodata_references(fallback_yaml, &[GEOIP_FILE]).unwrap();
        let parsed: serde_yaml_ng::Value = serde_yaml_ng::from_str(&stripped).unwrap();
        assert_eq!(
            parsed["dns"]["fallback-filter"]["geoip"].as_bool(),
            Some(false)
        );

        let _ = fs::remove_dir_all(&dest);
        let _ = fs::remove_dir_all(&src_dir);
    }

    #[test]
    fn stage_local_geodata_validates_swaps_and_rolls_back() {
        let dest = temp_dir("local-dest");
        let src_dir = temp_dir("local-src");

        let unknown = src_dir.join("evil.yaml");
        write(&unknown, "data");
        assert!(stage_local_geodata(&dest, &unknown).is_err());

        let empty = src_dir.join("empty.dat");
        write(&empty, "");
        assert!(stage_local_geodata(&dest, &empty).is_err());

        let dir_with_ext = src_dir.join("folder.dat");
        fs::create_dir(&dir_with_ext).unwrap();
        assert!(stage_local_geodata(&dest, &dir_with_ext).is_err());

        let replacement = src_dir.join("new-geosite.dat");
        let replacement_bytes = minimal_geosite_dat_bytes(true);
        fs::write(&replacement, &replacement_bytes).unwrap();

        #[cfg(unix)]
        {
            let link = src_dir.join("link.dat");
            std::os::unix::fs::symlink(&replacement, &link).unwrap();
            assert!(stage_local_geodata(&dest, &link).is_err());
        }

        let existing = dest.join(GEOSITE_FILE);
        write(&existing, "old-content");
        let (detected, swap) = stage_local_geodata(&dest, &replacement).unwrap();
        assert_eq!(detected, GEOSITE_FILE);
        assert_eq!(fs::read(&existing).unwrap(), replacement_bytes);
        swap.rollback().unwrap();
        assert_eq!(fs::read_to_string(&existing).unwrap(), "old-content");

        let (detected, swap) = stage_local_geodata(&dest, &replacement).unwrap();
        assert_eq!(detected, GEOSITE_FILE);
        swap.commit().unwrap();
        assert_eq!(fs::read(&existing).unwrap(), replacement_bytes);
        assert!(!dest.join(format!("{GEOSITE_FILE}.prev")).exists());

        let _ = fs::remove_dir_all(&dest);
        let _ = fs::remove_dir_all(&src_dir);
    }

    #[test]
    fn commit_staged_databases_restores_earlier_targets_on_second_rename_failure() {
        let dest = temp_dir("commit-dest");
        let staging = dest.join(".geodata-staging-test");
        fs::create_dir_all(&staging).unwrap();
        write(&dest.join(GEOIP_FILE), "old-geoip");
        write(&dest.join(GEOSITE_FILE), "old-geosite");
        write(&staging.join(GEOIP_FILE), "new-geoip");
        write(&staging.join(GEOSITE_FILE), "new-geosite");

        // A directory at the second target is not a regular file and makes the
        // commit fail after the first database has already been replaced.
        fs::remove_file(dest.join(GEOSITE_FILE)).unwrap();
        fs::create_dir(dest.join(GEOSITE_FILE)).unwrap();

        let staged = vec![
            (staging.join(GEOIP_FILE), dest.join(GEOIP_FILE), GEOIP_FILE),
            (
                staging.join(GEOSITE_FILE),
                dest.join(GEOSITE_FILE),
                GEOSITE_FILE,
            ),
        ];
        let error = commit_staged_databases(&staged, &staging).unwrap_err();
        assert!(error.contains(GEOSITE_FILE), "error: {error}");
        assert_eq!(
            fs::read_to_string(dest.join(GEOIP_FILE)).unwrap(),
            "old-geoip",
            "the already-replaced first database must be restored"
        );
        assert!(dest.join(GEOSITE_FILE).is_dir());
        assert!(
            !staging.exists(),
            "staging (including private backups) must be cleaned after rollback"
        );
        let leftovers: Vec<String> = fs::read_dir(&dest)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .filter(|name| name.starts_with(".geodata-staging"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "leftover staging entries: {leftovers:?}"
        );
        let _ = fs::remove_dir_all(&dest);
    }

    #[test]
    fn commit_staged_databases_replaces_all_targets_and_removes_backups_on_success() {
        let dest = temp_dir("commit-ok");
        let staging = dest.join(".geodata-staging-test");
        fs::create_dir_all(&staging).unwrap();
        write(&dest.join(GEOIP_FILE), "old-geoip");
        write(&staging.join(GEOIP_FILE), "new-geoip");
        write(&staging.join(ASN_FILE), "new-asn");
        let staged = vec![
            (staging.join(GEOIP_FILE), dest.join(GEOIP_FILE), GEOIP_FILE),
            (staging.join(ASN_FILE), dest.join(ASN_FILE), ASN_FILE),
        ];
        let downloaded = commit_staged_databases(&staged, &staging).unwrap();
        assert_eq!(downloaded, vec![GEOIP_FILE, ASN_FILE]);
        assert_eq!(
            fs::read_to_string(dest.join(GEOIP_FILE)).unwrap(),
            "new-geoip"
        );
        assert_eq!(fs::read_to_string(dest.join(ASN_FILE)).unwrap(), "new-asn");
        assert!(!staging.exists());
        let leftovers: Vec<String> = fs::read_dir(&dest)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .filter(|name| name.starts_with(".geodata-staging"))
            .collect();
        assert!(leftovers.is_empty());
        let _ = fs::remove_dir_all(&dest);
    }

    #[test]
    fn forced_geodata_reference_adds_front_rule_and_rejects_unknown_names() {
        let yaml = "rules:\n  - DOMAIN-SUFFIX,example.com,DIRECT\n  - MATCH,DIRECT\n";
        for (file, expected) in [
            (GEOIP_FILE, "GEOIP,CN,DIRECT"),
            (GEOSITE_FILE, "GEOSITE,cn,DIRECT"),
            (ASN_FILE, "IP-ASN,13335,DIRECT"),
        ] {
            let forced = yaml_with_forced_geodata_reference(yaml, file).unwrap();
            let doc: serde_yaml_ng::Value = serde_yaml_ng::from_str(&forced).unwrap();
            let rules = doc["rules"].as_sequence().unwrap();
            assert_eq!(rules.first().and_then(|rule| rule.as_str()), Some(expected));
            assert!(forced.contains("DOMAIN-SUFFIX,example.com,DIRECT"));
            assert!(references_geodata(&forced));
        }
        assert!(yaml_with_forced_geodata_reference(yaml, "evil.dat").is_err());
    }

    #[test]
    fn detects_asn_rules_and_requirements() {
        let asn_yaml = "rules:\n  - IP-ASN,4134,DIRECT\n  - MATCH,PROXY\n";
        assert!(references_asn(asn_yaml));
        assert_eq!(
            required_files(asn_yaml),
            vec![GEOIP_FILE, GEOSITE_FILE, ASN_FILE]
        );

        let source_asn_yaml =
            "rules:\n  - AND,((SRC-IP-ASN,4837),(DST-PORT,443)),PROXY\n  - MATCH,PROXY\n";
        assert!(references_asn(source_asn_yaml));

        let base_yaml = "rules:\n  - GEOIP,CN,DIRECT\n  - MATCH,PROXY\n";
        assert!(!references_asn(base_yaml));
        assert_eq!(required_files(base_yaml), BASE_GEODATA_FILES.to_vec());
        assert!(required_files("rules:\n  - MATCH,DIRECT\n").is_empty());
    }

    #[test]
    fn recognizes_geodata_failures() {
        assert!(is_geodata_error(
            "can't initial GeoSite: can't download GeoSite.dat: Get \"...\": connect: connection refused"
        ));
        assert!(is_geodata_error(
            "can't initial GeoIP: can't download MMDB: timeout"
        ));
        assert!(is_geodata_error(
            "can't initial ASN: can't download ASN.mmdb: timeout"
        ));
        assert!(!is_geodata_error("proxy 1: invalid cipher"));
    }

    #[test]
    fn reports_missing_geodata_files() {
        let runtime = temp_dir("empty-runtime");
        let base_yaml = "rules:\n  - GEOIP,CN,DIRECT\n  - MATCH,PROXY\n";
        let asn_yaml = "rules:\n  - IP-ASN,4134,DIRECT\n  - MATCH,PROXY\n";
        let missing = missing_geodata(&runtime, base_yaml);

        assert_eq!(missing, BASE_GEODATA_FILES.to_vec());
        assert_eq!(missing_geodata(&runtime, asn_yaml), GEODATA_FILES.to_vec());
        assert!(missing_geodata(&runtime, "rules:\n  - MATCH,DIRECT\n").is_empty());
        let hint = missing_geodata_hint(&missing).expect("hint for missing files");
        assert!(hint.contains(GEOIP_FILE));
        assert!(hint.contains("Geo 数据"));

        write(&runtime.join(GEOIP_FILE), "geoip");
        assert_eq!(missing_geodata(&runtime, base_yaml), vec![GEOSITE_FILE]);

        write(&runtime.join(GEOSITE_FILE), "geosite");
        let complete = missing_geodata(&runtime, base_yaml);
        assert!(complete.is_empty());
        assert!(missing_geodata_hint(&complete).is_none());
        assert_eq!(missing_geodata(&runtime, asn_yaml), vec![ASN_FILE]);

        write(&runtime.join(ASN_FILE), "asn");
        assert!(missing_geodata(&runtime, asn_yaml).is_empty());

        let _ = fs::remove_dir_all(&runtime);
    }

    #[test]
    fn strips_only_asn_rules_when_only_asn_is_missing() {
        let yaml = r#"
dns:
  enable: true
  nameserver-policy:
    "geosite:cn": 223.5.5.5
rules:
  - GEOIP,CN,DIRECT
  - GEOSITE,youtube,PROXY
  - IP-ASN,4134,DIRECT
  - SRC-IP-ASN,4837,DIRECT
  - MATCH,PROXY
"#;
        let stripped = strip_missing_geodata_references(yaml, &[ASN_FILE]).expect("strip succeeds");
        assert!(!references_asn(&stripped), "stripped:\n{stripped}");
        assert!(stripped.contains("GEOIP,CN,DIRECT"));
        assert!(stripped.contains("GEOSITE,youtube,PROXY"));
        assert!(stripped.contains("geosite:cn"));
        assert!(stripped.contains("MATCH,PROXY"));
    }

    #[test]
    fn strips_geo_rules_and_dns_filters_for_bootstrap() {
        let yaml = r#"
mixed-port: 7897
dns:
  enable: true
  fake-ip-filter:
    - "+.lan"
    - "geosite:cn"
  nameserver-policy:
    "geosite:cn": 223.5.5.5
    "example.com": 1.1.1.1
  fallback-filter:
    geoip-code: CN
    geosite:
      - gfw
    ipcidr:
      - 240.0.0.0/4
rules:
  - DOMAIN-SUFFIX,example.com,PROXY
  - GEOIP,CN,DIRECT
  - GEOSITE,youtube,PROXY
  - IP-ASN,4134,DIRECT
  - AND,((GEOIP,CN),(DST-PORT,443)),DIRECT
  - MATCH,PROXY
"#;
        assert!(references_geodata(yaml));
        let stripped =
            strip_missing_geodata_references(yaml, &GEODATA_FILES).expect("strip succeeds");
        assert!(!references_geodata(&stripped), "stripped:\n{stripped}");
        assert!(stripped.contains("DOMAIN-SUFFIX,example.com,PROXY"));
        assert!(stripped.contains("MATCH,PROXY"));
        assert!(stripped.contains("+.lan"));
        assert!(stripped.contains("geoip: false"));
        assert!(stripped.contains("example.com"));
        assert!(stripped.contains("240.0.0.0/4"));
        let parsed: serde_yaml_ng::Value = serde_yaml_ng::from_str(&stripped).unwrap();
        let policy = parsed["dns"]["nameserver-policy"].as_mapping().unwrap();
        assert!(
            !policy.contains_key(serde_yaml_ng::Value::from("geosite:cn")),
            "geo-dependent policy entries must be removed"
        );
        assert!(policy.contains_key(serde_yaml_ng::Value::from("example.com")));
    }

    #[test]
    fn drops_nameserver_policy_when_all_entries_reference_geodata() {
        let yaml = r#"
dns:
  enable: true
  nameserver-policy:
    "geosite:cn": https://223.5.5.5/dns-query
rules:
  - MATCH,DIRECT
"#;
        let stripped =
            strip_missing_geodata_references(yaml, &GEODATA_FILES).expect("strip succeeds");
        let parsed: serde_yaml_ng::Value = serde_yaml_ng::from_str(&stripped).unwrap();
        assert!(
            parsed["dns"]
                .as_mapping()
                .unwrap()
                .get(serde_yaml_ng::Value::from("nameserver-policy"))
                .is_none(),
            "empty nameserver-policy must be removed, got:\n{stripped}"
        );
    }

    #[test]
    fn strips_geosite_fake_ip_filter_while_keeping_bypass_suffixes() {
        let yaml = r#"
dns:
  enable: true
  fake-ip-filter:
    - "geosite:cn"
    - "+.ts.net"
rules:
  - MATCH,DIRECT
"#;
        let stripped =
            strip_missing_geodata_references(yaml, &[GEOSITE_FILE]).expect("strip succeeds");
        let parsed: serde_yaml_ng::Value = serde_yaml_ng::from_str(&stripped).unwrap();
        let filters: Vec<&str> = parsed["dns"]["fake-ip-filter"]
            .as_sequence()
            .unwrap()
            .iter()
            .filter_map(serde_yaml_ng::Value::as_str)
            .collect();
        assert_eq!(filters, vec!["+.ts.net"]);
    }

    #[test]
    fn status_reports_presence_size_and_source() {
        let runtime = temp_dir("status");
        write(&runtime.join(GEOIP_FILE), "0123456789");

        let status = status(&runtime, true, 24);
        assert_eq!(status.files.len(), 3);
        assert_eq!(status.files[0].label, "GeoIP");
        assert!(status.files[0].present);
        assert_eq!(status.files[0].size_bytes, 10);
        assert!(status.files[0].updated_at > 0);
        assert!(!status.files[1].present);
        assert_eq!(status.files[1].size_bytes, 0);
        assert!(!status.files[0].optional);
        assert!(!status.files[1].optional);
        assert_eq!(status.files[2].label, "ASN");
        assert!(status.files[2].optional);
        assert!(!status.files[2].present);
        assert_eq!(status.files[2].size_bytes, 0);
        assert_eq!(status.update_interval_hours, 24);
        assert!(status.source.starts_with("http"));

        let _ = fs::remove_dir_all(&runtime);
    }

    #[test]
    fn due_rules_cover_missing_files_and_intervals() {
        let runtime = temp_dir("due");
        let asn_yaml = "rules:\n  - IP-ASN,4134,DIRECT\n  - MATCH,PROXY\n";
        assert!(
            is_geodata_due(&runtime, "", 24, 0),
            "missing databases are always due"
        );
        assert!(
            !is_geodata_due(&runtime, "", 0, i64::MAX),
            "interval 0 disables refreshes"
        );

        write(&runtime.join(GEOIP_FILE), "geoip");
        write(&runtime.join(GEOSITE_FILE), "geosite");
        let now = std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        assert!(!is_geodata_due(&runtime, "", 24, now));
        assert!(
            is_geodata_due(&runtime, asn_yaml, 24, now),
            "referenced ASN database must be downloaded"
        );
        assert!(is_geodata_due(&runtime, "", 1, now + 2 * 60 * 60 * 1000));

        write(&runtime.join(ASN_FILE), "asn");
        assert!(!is_geodata_due(&runtime, asn_yaml, 24, now));
        assert!(
            !is_geodata_due(&runtime, "", 24, now),
            "an existing fresh ASN database is refreshed together with the base files"
        );

        let _ = fs::remove_dir_all(&runtime);
    }

    #[test]
    fn download_targets_include_asn_only_when_manual_required_or_present() {
        let runtime = temp_dir("targets");
        let base_yaml = "rules:\n  - GEOIP,CN,DIRECT\n  - MATCH,PROXY\n";
        let asn_yaml = "rules:\n  - IP-ASN,4134,DIRECT\n  - MATCH,PROXY\n";

        assert_eq!(
            download_targets(&runtime, base_yaml, false),
            BASE_GEODATA_FILES.to_vec()
        );
        assert_eq!(
            download_targets(&runtime, base_yaml, true),
            GEODATA_FILES.to_vec()
        );
        assert_eq!(
            download_targets(&runtime, asn_yaml, false),
            GEODATA_FILES.to_vec()
        );

        write(&runtime.join(ASN_FILE), "asn");
        assert_eq!(
            download_targets(&runtime, base_yaml, false),
            GEODATA_FILES.to_vec()
        );

        let _ = fs::remove_dir_all(&runtime);
    }

    #[test]
    fn builds_upstream_urls_with_or_without_trailing_slash() {
        let expected = (
            "https://example.com/meta-rules-dat/geoip.metadb".to_string(),
            "https://example.com/meta-rules-dat/geoip.metadb.sha256sum".to_string(),
        );
        assert_eq!(
            geodata_urls_for_base("https://example.com/meta-rules-dat", GEOIP_FILE),
            expected
        );
        assert_eq!(
            geodata_urls_for_base("https://example.com/meta-rules-dat/", GEOIP_FILE),
            expected
        );
        let (url, checksum) = geodata_download_urls(GEOSITE_FILE);
        assert!(url.starts_with("https://"));
        assert_eq!(checksum, format!("{url}.sha256sum"));

        let (asn_url, asn_checksum) = geodata_download_urls(ASN_FILE);
        assert!(asn_url.ends_with("/GeoLite2-ASN.mmdb"));
        assert_eq!(asn_checksum, format!("{asn_url}.sha256sum"));
    }

    #[test]
    fn parses_upstream_sha256sum_formats() {
        let hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert_eq!(
            parse_upstream_sha256(&format!("{hash}  geoip.metadb\n")).as_deref(),
            Some(hash)
        );
        assert_eq!(parse_upstream_sha256(hash).as_deref(), Some(hash));
        assert_eq!(parse_upstream_sha256("not-a-hash"), None);
    }

    #[test]
    fn rejects_truncated_payloads() {
        assert!(ensure_payload_size(GEOIP_FILE, 1024).is_err());
        assert!(ensure_payload_size(GEOIP_FILE, 1024 * 1024).is_ok());
    }

    #[tokio::test]
    #[ignore = "downloads ~22 MB from the network"]
    async fn downloads_real_databases() {
        let runtime = temp_dir("download");
        let downloaded = download_databases(&runtime, None, &GEODATA_FILES)
            .await
            .expect("download succeeds");

        assert_eq!(downloaded, GEODATA_FILES.to_vec());
        for name in GEODATA_FILES {
            let len = fs::metadata(runtime.join(name)).expect("file exists").len();
            assert!(len > MIN_DATABASE_BYTES, "{name} looks truncated: {len}");
        }

        let _ = fs::remove_dir_all(&runtime);
    }
}
