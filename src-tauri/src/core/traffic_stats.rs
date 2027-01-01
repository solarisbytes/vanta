use crate::core::manager::CoreManager;
use crate::core::models::{
    MihomoConnectionItem, MihomoConnectionsSnapshot, RunningAppInfo, TrafficDay,
    TrafficDimensionRow, TrafficQuarter, TrafficQuarters, TrafficStats,
};
use crate::core::window_state::refresh_main_window_activity;
use crate::t;
use chrono::{DateTime, Duration as ChronoDuration, Local, NaiveDate, Timelike};
use rusqlite::{params, Connection};
use serde::{Deserialize, Deserializer};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

const DB_FILE: &str = "traffic.db";
pub const TRAFFIC_RETENTION_DAYS: i64 = 365;
const COLLECT_INTERVAL: Duration = Duration::from_secs(1);
const PRUNE_INTERVAL: Duration = Duration::from_secs(60);
/// While the window is hidden/minimized, poll only every Nth 1 s tick (the
/// snapshot is still emitted at that cadence so the tray summary stays fresh).
/// Cumulative counters still aggregate for long-lived connections, while
/// short-lived connections may be missed in the per-domain breakdown.
const HIDDEN_COLLECT_EVERY: u32 = 5;
const SAMPLE_TIMEOUT: Duration = Duration::from_millis(900);
const QUARTER_MINUTES: u16 = 15;
const QUARTERS_PER_DAY: u16 = 96;
const OTHER_KEY: &str = "__other__";
const MAX_KEYS_PER_DAY_DIMENSION: usize = 200;
const MAX_DIMENSION_KEY_CHARS: usize = 160;
const MAX_RUNNING_APPS: usize = 100;
/// Pending writes only exist while SQLite writes are failing. Bound both the
/// dimension-key count and the number of queued day/quarter buckets so a
/// permanently broken database cannot grow memory without limit.
const MAX_PENDING_DIMENSION_KEYS: usize = MAX_KEYS_PER_DAY_DIMENSION;
const MAX_PENDING_BUCKETS: usize = 8;

fn open_db(root: &Path) -> Result<Connection, String> {
    open_db_with_wait(
        &root.join(DB_FILE),
        std::time::Instant::now() + Duration::from_secs(10),
        || std::thread::sleep(Duration::from_millis(50)),
    )
}

fn open_db_with_wait<F: FnMut()>(
    db_path: &Path,
    deadline: std::time::Instant,
    mut wait: F,
) -> Result<Connection, String> {
    loop {
        let conn = Connection::open(db_path)
            .map_err(|e| t!("core.trafficStats.openTrafficDbFailed", e = e))?;
        conn.busy_timeout(Duration::from_secs(2))
            .map_err(|e| t!("core.trafficStats.setTrafficDbTimeoutFailed", e = e))?;
        let initialized = (|| -> Result<(), rusqlite::Error> {
            conn.query_row("PRAGMA journal_mode = WAL;", [], |row| {
                row.get::<_, String>(0)
            })?;
            conn.execute_batch(
                "PRAGMA synchronous = NORMAL;
                 CREATE TABLE IF NOT EXISTS traffic_daily_total (
                     day TEXT PRIMARY KEY NOT NULL,
                     upload INTEGER NOT NULL,
                     download INTEGER NOT NULL
                 );
                 CREATE TABLE IF NOT EXISTS traffic_daily_dimension (
                     day TEXT NOT NULL,
                     dimension TEXT NOT NULL,
                     key TEXT NOT NULL,
                     upload INTEGER NOT NULL,
                     download INTEGER NOT NULL,
                     PRIMARY KEY (day, dimension, key)
                 );
                 CREATE INDEX IF NOT EXISTS idx_traffic_dimension_day
                     ON traffic_daily_dimension(day);
                 CREATE TABLE IF NOT EXISTS traffic_quarter_hour_total (
                     quarter TEXT PRIMARY KEY NOT NULL,
                     upload INTEGER NOT NULL,
                     download INTEGER NOT NULL
                 );",
            )?;
            Ok(())
        })();
        match initialized {
            Ok(()) => return Ok(conn),
            Err(rusqlite::Error::SqliteFailure(code, _))
                if matches!(
                    code.code,
                    rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
                ) && std::time::Instant::now() < deadline =>
            {
                wait();
            }
            Err(err) => return Err(t!("core.trafficStats.initTrafficDbFailed", e = err)),
        }
    }
}

fn to_sql_int(value: u64) -> i64 {
    value.min(i64::MAX as u64) as i64
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DimensionDelta {
    dimension: &'static str,
    key: String,
    upload: u64,
    download: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct TrafficDelta {
    upload: u64,
    download: u64,
    dimensions: Vec<DimensionDelta>,
}

impl TrafficDelta {
    fn is_empty(&self) -> bool {
        self.upload == 0 && self.download == 0 && self.dimensions.is_empty()
    }

    fn merge(&mut self, other: TrafficDelta) {
        self.upload = self.upload.saturating_add(other.upload);
        self.download = self.download.saturating_add(other.download);
        for dimension in other.dimensions {
            if dimension.upload == 0 && dimension.download == 0 {
                continue;
            }
            if let Some(existing) = self
                .dimensions
                .iter_mut()
                .find(|item| item.dimension == dimension.dimension && item.key == dimension.key)
            {
                existing.upload = existing.upload.saturating_add(dimension.upload);
                existing.download = existing.download.saturating_add(dimension.download);
                continue;
            }
            if self.dimensions.len() < MAX_PENDING_DIMENSION_KEYS {
                self.dimensions.push(dimension);
                continue;
            }
            // At the cap, fold into the per-dimension overflow bucket. If that
            // bucket does not exist yet, evict one other entry and fold its
            // amounts too so no billed bytes are lost.
            if let Some(other) = self
                .dimensions
                .iter_mut()
                .find(|item| item.dimension == dimension.dimension && item.key == OTHER_KEY)
            {
                other.upload = other.upload.saturating_add(dimension.upload);
                other.download = other.download.saturating_add(dimension.download);
                continue;
            }
            let evict_index = self
                .dimensions
                .iter()
                .rposition(|item| item.dimension == dimension.dimension && item.key != OTHER_KEY)
                .or_else(|| {
                    self.dimensions
                        .iter()
                        .rposition(|item| item.key != OTHER_KEY)
                });
            if let Some(index) = evict_index {
                let evicted = self.dimensions.swap_remove(index);
                self.dimensions.push(DimensionDelta {
                    dimension: dimension.dimension,
                    key: OTHER_KEY.to_string(),
                    upload: evicted.upload.saturating_add(dimension.upload),
                    download: evicted.download.saturating_add(dimension.download),
                });
            } else if let Some(existing) = self.dimensions.first_mut() {
                // All slots are already overflow buckets for other dimensions.
                existing.upload = existing.upload.saturating_add(dimension.upload);
                existing.download = existing.download.saturating_add(dimension.download);
            }
        }
        self.dimensions
            .sort_by(|a, b| a.dimension.cmp(b.dimension).then_with(|| a.key.cmp(&b.key)));
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DatedTrafficDelta {
    day: String,
    quarter: String,
    delta: TrafficDelta,
}

/// Deltas whose SQLite write failed. They stay here (bounded) until a later
/// write succeeds, so a transient DB error cannot drop billed traffic.
#[derive(Debug, Default)]
struct PendingTraffic {
    buckets: Vec<DatedTrafficDelta>,
}

impl PendingTraffic {
    fn is_empty(&self) -> bool {
        self.buckets.is_empty()
    }

    fn merge(&mut self, day: &str, quarter: &str, delta: TrafficDelta) {
        if delta.is_empty() {
            return;
        }
        if let Some(bucket) = self
            .buckets
            .iter_mut()
            .find(|bucket| bucket.day == day && bucket.quarter == quarter)
        {
            bucket.delta.merge(delta);
            return;
        }
        if self.buckets.len() >= MAX_PENDING_BUCKETS {
            // Keep the bytes even during a multi-day outage; once the cap is
            // reached, later deltas fold into the oldest bucket.
            if let Some(oldest) = self.buckets.first_mut() {
                oldest.delta.merge(delta);
            }
            return;
        }
        self.buckets.push(DatedTrafficDelta {
            day: day.to_string(),
            quarter: quarter.to_string(),
            delta,
        });
    }

    fn snapshot(&self) -> Vec<DatedTrafficDelta> {
        self.buckets.clone()
    }

    fn clear(&mut self) {
        self.buckets.clear();
    }
}

#[derive(Default)]
struct DimensionKeySet {
    keys: HashSet<String>,
    non_other: usize,
}

impl DimensionKeySet {
    fn resolve(&mut self, key: &str) -> String {
        if key == OTHER_KEY {
            return OTHER_KEY.to_string();
        }
        if self.keys.contains(key) {
            return key.to_string();
        }
        if self.non_other >= MAX_KEYS_PER_DAY_DIMENSION {
            return OTHER_KEY.to_string();
        }
        self.non_other += 1;
        self.keys.insert(key.to_string());
        key.to_string()
    }
}

fn apply_delta_in_transaction(
    tx: &rusqlite::Transaction<'_>,
    day: &str,
    quarter: &str,
    delta: &TrafficDelta,
) -> Result<(), String> {
    tx.execute(
        "INSERT INTO traffic_daily_total (day, upload, download)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(day) DO UPDATE SET
             upload = upload + excluded.upload,
             download = download + excluded.download",
        params![day, to_sql_int(delta.upload), to_sql_int(delta.download)],
    )
    .map_err(|e| t!("core.trafficStats.writeDailyTrafficFailed", e = e))?;
    tx.execute(
        "INSERT INTO traffic_quarter_hour_total (quarter, upload, download)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(quarter) DO UPDATE SET
             upload = upload + excluded.upload,
             download = download + excluded.download",
        params![
            quarter,
            to_sql_int(delta.upload),
            to_sql_int(delta.download)
        ],
    )
    .map_err(|e| t!("core.trafficStats.write15mTrafficFailed", e = e))?;

    for dimension in &delta.dimensions {
        if dimension.upload == 0 && dimension.download == 0 {
            continue;
        }
        tx.execute(
            "INSERT INTO traffic_daily_dimension (day, dimension, key, upload, download)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(day, dimension, key) DO UPDATE SET
                 upload = upload + excluded.upload,
                 download = download + excluded.download",
            params![
                day,
                dimension.dimension,
                dimension.key,
                to_sql_int(dimension.upload),
                to_sql_int(dimension.download),
            ],
        )
        .map_err(|e| t!("core.trafficStats.writeTrafficBreakdownFailed", e = e))?;
    }
    Ok(())
}

#[cfg(test)]
fn record_delta(root: &Path, day: &str, quarter: &str, delta: &TrafficDelta) -> Result<(), String> {
    let mut conn = open_db(root)?;
    let tx = conn
        .transaction()
        .map_err(|e| t!("core.trafficStats.beginTrafficWriteFailed", e = e))?;
    apply_delta_in_transaction(&tx, day, quarter, delta)?;
    tx.commit()
        .map_err(|e| t!("core.trafficStats.commitTrafficWriteFailed", e = e))
}

fn record_delta_batch(root: &Path, batch: &[DatedTrafficDelta]) -> Result<(), String> {
    if batch.is_empty() {
        return Ok(());
    }
    let mut conn = open_db(root)?;
    let tx = conn
        .transaction()
        .map_err(|e| t!("core.trafficStats.beginTrafficWriteFailed", e = e))?;
    for bucket in batch {
        apply_delta_in_transaction(&tx, &bucket.day, &bucket.quarter, &bucket.delta)?;
    }
    tx.commit()
        .map_err(|e| t!("core.trafficStats.commitTrafficWriteFailed", e = e))
}

fn parse_quarter_key(key: &str) -> Option<u16> {
    let (_, clock) = key.split_once('T')?;
    let (hour, minute) = clock.split_once(':')?;
    let hour: u16 = hour.parse().ok()?;
    let minute: u16 = minute.parse().ok()?;
    if hour >= 24 || minute >= 60 || !minute.is_multiple_of(QUARTER_MINUTES) {
        return None;
    }
    Some(hour * 60 + minute)
}

fn load_quarter_rows(conn: &Connection, day: &str) -> Result<Vec<TrafficQuarter>, String> {
    let start = format!("{day}T00:00");
    let end = format!("{day}T23:45");
    let mut stmt = conn
        .prepare(
            "SELECT quarter, upload, download
             FROM traffic_quarter_hour_total
             WHERE quarter >= ?1 AND quarter <= ?2",
        )
        .map_err(|e| t!("core.trafficStats.read15mTrafficFailed", e = e))?;
    let rows = stmt
        .query_map(params![start, end], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })
        .map_err(|e| t!("core.trafficStats.read15mTrafficFailed", e = e))?;

    let mut stored: HashMap<u16, TrafficQuarter> = HashMap::new();
    for row in rows {
        let (key, upload, download) =
            row.map_err(|e| t!("core.trafficStats.read15mTrafficFailed", e = e))?;
        let start_minute = parse_quarter_key(&key)
            .ok_or_else(|| t!("core.trafficStats.invalid15mStatsKey", key = key))?;
        stored.insert(
            start_minute,
            TrafficQuarter {
                start_minute,
                upload: upload.max(0) as u64,
                download: download.max(0) as u64,
            },
        );
    }

    Ok((0..QUARTERS_PER_DAY)
        .map(|slot| {
            let start_minute = slot * QUARTER_MINUTES;
            stored.remove(&start_minute).unwrap_or(TrafficQuarter {
                start_minute,
                upload: 0,
                download: 0,
            })
        })
        .collect())
}

struct DimensionRows {
    host: Vec<TrafficDimensionRow>,
    egress: Vec<TrafficDimensionRow>,
    rule: Vec<TrafficDimensionRow>,
    process: Vec<TrafficDimensionRow>,
}

fn load_dimension_rows(conn: &Connection, start: &str, end: &str) -> Result<DimensionRows, String> {
    let mut stmt = conn
        .prepare(
            "SELECT dimension, key, SUM(upload), SUM(download)
             FROM traffic_daily_dimension
             WHERE day >= ?1 AND day <= ?2
             GROUP BY dimension, key
             ORDER BY SUM(upload) + SUM(download) DESC, key ASC",
        )
        .map_err(|e| t!("core.trafficStats.readTrafficBreakdownFailed", e = e))?;
    let rows = stmt
        .query_map(params![start, end], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })
        .map_err(|e| t!("core.trafficStats.readTrafficBreakdownFailed", e = e))?;

    let mut host = Vec::new();
    let mut egress = Vec::new();
    let mut rule = Vec::new();
    let mut process = Vec::new();
    for row in rows {
        let (dimension, key, upload, download) =
            row.map_err(|e| t!("core.trafficStats.readTrafficBreakdownFailed", e = e))?;
        let item = TrafficDimensionRow {
            key: localized_dimension_key(key),
            upload: upload.max(0) as u64,
            download: download.max(0) as u64,
        };
        match dimension.as_str() {
            "host" => host.push(item),
            "egress" => egress.push(item),
            "rule" => rule.push(item),
            "process" => process.push(item),
            _ => {}
        }
    }
    Ok(DimensionRows {
        host,
        egress,
        rule,
        process,
    })
}

fn load_traffic_stats_for_end(
    root: &Path,
    end: NaiveDate,
    days: u32,
) -> Result<TrafficStats, String> {
    let days = days.clamp(1, 3650);
    let start = end - ChronoDuration::days(i64::from(days) - 1);
    let start_text = start.format("%Y-%m-%d").to_string();
    let end_text = end.format("%Y-%m-%d").to_string();
    let conn = open_db(root)?;

    let stored = {
        let mut stmt = conn
            .prepare(
                "SELECT day, upload, download
                 FROM traffic_daily_total
                 WHERE day >= ?1 AND day <= ?2",
            )
            .map_err(|e| t!("core.trafficStats.readDailyTrafficFailed", e = e))?;
        let rows = stmt
            .query_map(params![&start_text, &end_text], |row| {
                Ok(TrafficDay {
                    day: row.get(0)?,
                    upload: row.get::<_, i64>(1)?.max(0) as u64,
                    download: row.get::<_, i64>(2)?.max(0) as u64,
                })
            })
            .map_err(|e| t!("core.trafficStats.readDailyTrafficFailed", e = e))?;
        let mut map = HashMap::new();
        for row in rows {
            let day = row.map_err(|e| t!("core.trafficStats.readDailyTrafficFailed", e = e))?;
            map.insert(day.day.clone(), day);
        }
        map
    };

    let mut daily = Vec::with_capacity(days as usize);
    let mut total_upload = 0u64;
    let mut total_download = 0u64;
    for offset in 0..days {
        let day = (start + ChronoDuration::days(i64::from(offset)))
            .format("%Y-%m-%d")
            .to_string();
        let item = stored.get(&day).cloned().unwrap_or(TrafficDay {
            day,
            upload: 0,
            download: 0,
        });
        total_upload = total_upload.saturating_add(item.upload);
        total_download = total_download.saturating_add(item.download);
        daily.push(item);
    }

    let dims = load_dimension_rows(&conn, &start_text, &end_text)?;
    Ok(TrafficStats {
        days: daily,
        host: dims.host,
        egress: dims.egress,
        rule: dims.rule,
        process: dims.process,
        total_upload,
        total_download,
    })
}

/// Reads the local daily rollup. Days without samples are returned as zero rows.
pub fn load_traffic_stats(root: &Path, days: u32) -> Result<TrafficStats, String> {
    load_traffic_stats_for_end(root, Local::now().date_naive(), days)
}

/// Reads 96 fifteen-minute buckets for a local calendar day. Defaults to today.
pub fn load_traffic_quarters(root: &Path, day: Option<&str>) -> Result<TrafficQuarters, String> {
    let target = match day {
        Some(raw) => NaiveDate::parse_from_str(raw.trim(), "%Y-%m-%d")
            .map_err(|_| t!("core.trafficStats.invalidTrafficDate"))?,
        None => Local::now().date_naive(),
    };
    if target > Local::now().date_naive() {
        return Err(t!("core.trafficStats.futureTrafficDate"));
    }
    let day_text = target.format("%Y-%m-%d").to_string();
    let conn = open_db(root)?;
    let quarters = load_quarter_rows(&conn, &day_text)?;
    let total_upload = quarters
        .iter()
        .fold(0u64, |sum, item| sum.saturating_add(item.upload));
    let total_download = quarters
        .iter()
        .fold(0u64, |sum, item| sum.saturating_add(item.download));
    Ok(TrafficQuarters {
        day: day_text,
        quarters,
        total_upload,
        total_download,
    })
}

pub fn clear_traffic_stats(root: &Path) -> Result<(), String> {
    let mut conn = open_db(root)?;
    let tx = conn
        .transaction()
        .map_err(|e| t!("core.trafficStats.beginTrafficClearFailed", e = e))?;
    tx.execute("DELETE FROM traffic_daily_dimension", [])
        .map_err(|e| t!("core.trafficStats.clearTrafficBreakdownFailed", e = e))?;
    tx.execute("DELETE FROM traffic_daily_total", [])
        .map_err(|e| t!("core.trafficStats.clearDailyTrafficFailed", e = e))?;
    tx.execute("DELETE FROM traffic_quarter_hour_total", [])
        .map_err(|e| t!("core.trafficStats.clear15mTrafficFailed", e = e))?;
    tx.commit()
        .map_err(|e| t!("core.trafficStats.commitTrafficClearFailed", e = e))
}

fn prune_traffic_history(root: &Path, today: NaiveDate) -> Result<(), String> {
    let cutoff_day = (today - ChronoDuration::days(TRAFFIC_RETENTION_DAYS))
        .format("%Y-%m-%d")
        .to_string();
    let cutoff_quarter = format!("{cutoff_day}T00:00");
    let mut conn = open_db(root)?;
    let tx = conn
        .transaction()
        .map_err(|e| t!("core.trafficStats.beginTrafficClearFailed", e = e))?;
    tx.execute(
        "DELETE FROM traffic_daily_dimension WHERE day < ?1",
        params![cutoff_day.as_str()],
    )
    .map_err(|e| t!("core.trafficStats.clearTrafficBreakdownFailed", e = e))?;
    tx.execute(
        "DELETE FROM traffic_daily_total WHERE day < ?1",
        params![cutoff_day.as_str()],
    )
    .map_err(|e| t!("core.trafficStats.clearDailyTrafficFailed", e = e))?;
    tx.execute(
        "DELETE FROM traffic_quarter_hour_total WHERE quarter < ?1",
        params![cutoff_quarter.as_str()],
    )
    .map_err(|e| t!("core.trafficStats.clear15mTrafficFailed", e = e))?;
    tx.commit()
        .map_err(|e| t!("core.trafficStats.commitTrafficClearFailed", e = e))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SessionKey {
    started_at_ms: i64,
    controller_port: u16,
    controller_secret: String,
}

#[derive(Debug, Clone, Copy, Default)]
struct TrafficTotals {
    upload: u64,
    download: u64,
}

#[derive(Debug, Clone)]
struct ConnectionBaseline {
    upload: u64,
    download: u64,
    sampled_at_ms: u64,
}

#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct RawSnapshot {
    #[serde(default)]
    upload_total: Option<u64>,
    #[serde(default)]
    download_total: Option<u64>,
    #[serde(default)]
    connections: Option<Vec<RawConnection>>,
}

impl RawSnapshot {
    /// Reject partial/error-shaped responses instead of treating missing totals as
    /// zero and re-baselining the collector (which would double-count the next sample).
    fn into_parts(self) -> Option<(u64, u64, Vec<RawConnection>)> {
        let upload_total = self.upload_total?;
        let download_total = self.download_total?;
        Some((
            upload_total,
            download_total,
            self.connections.unwrap_or_default(),
        ))
    }
}

#[derive(Debug, Deserialize, Default, Clone)]
#[serde(rename_all = "camelCase")]
struct RawConnection {
    #[serde(default)]
    id: String,
    #[serde(default)]
    metadata: RawMetadata,
    #[serde(default)]
    upload: u64,
    #[serde(default)]
    download: u64,
    #[serde(default)]
    start: Option<String>,
    #[serde(default, deserialize_with = "vec_or_empty")]
    chains: Vec<String>,
    #[serde(default)]
    rule: String,
    #[serde(default)]
    rule_payload: String,
}

#[derive(Debug, Deserialize, Default, Clone)]
struct RawMetadata {
    #[serde(default)]
    network: String,
    #[serde(rename = "type", default)]
    connection_type: String,
    #[serde(rename = "sourceIP", default)]
    source_ip: String,
    #[serde(rename = "sourcePort", default, deserialize_with = "string_or_number")]
    source_port: String,
    #[serde(rename = "destinationIP", default)]
    destination_ip: String,
    #[serde(
        rename = "destinationPort",
        default,
        deserialize_with = "string_or_number"
    )]
    destination_port: String,
    #[serde(default)]
    host: String,
    #[serde(default)]
    process: String,
    #[serde(rename = "processPath", default)]
    process_path: String,
}

fn vec_or_empty<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<Vec<String>>::deserialize(deserializer)?.unwrap_or_default())
}

fn string_or_number<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(match value {
        serde_json::Value::String(text) => text,
        serde_json::Value::Number(number) => number.to_string(),
        _ => String::new(),
    })
}

fn join_host_port(host: &str, port: &str) -> String {
    let host = host.trim();
    let port = port.trim();
    if host.is_empty() {
        return "-".to_string();
    }
    if port.is_empty() {
        return host.to_string();
    }
    if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// Stable database key for rows with no host/egress. Never localise before writing;
/// translate at display boundaries with [`localized_unknown`].
const UNKNOWN_LABEL: &str = "未知";

fn localized_unknown(value: String) -> String {
    if value == UNKNOWN_LABEL {
        t!("core.trafficStats.unknown")
    } else {
        value
    }
}

fn localized_dimension_key(value: String) -> String {
    if value == OTHER_KEY {
        t!("core.trafficStats.other")
    } else {
        localized_unknown(value)
    }
}

fn truncate_key(value: String) -> String {
    if value.chars().count() <= MAX_DIMENSION_KEY_CHARS {
        value
    } else {
        value.chars().take(MAX_DIMENSION_KEY_CHARS).collect()
    }
}

fn rule_label(rule: &str, rule_payload: &str) -> String {
    let rule = rule.trim();
    if rule.is_empty() {
        return UNKNOWN_LABEL.to_string();
    }
    let payload = rule_payload.trim();
    if payload.is_empty() {
        truncate_key(rule.to_string())
    } else {
        truncate_key(format!("{rule},{payload}"))
    }
}

fn process_label(metadata: &RawMetadata) -> String {
    let name = metadata.process.trim();
    if !name.is_empty() {
        return truncate_key(name.to_string());
    }
    let path = metadata.process_path.trim();
    if !path.is_empty() {
        if let Some(file_name) = Path::new(path).file_name().and_then(|s| s.to_str()) {
            let trimmed = file_name.trim();
            if !trimmed.is_empty() {
                return truncate_key(trimmed.to_string());
            }
        }
        return truncate_key(path.to_string());
    }
    UNKNOWN_LABEL.to_string()
}

fn extract_running_apps(connections: &[RawConnection]) -> Vec<RunningAppInfo> {
    let mut by_name: HashMap<String, (Option<String>, usize)> = HashMap::new();
    for conn in connections {
        let name = process_label(&conn.metadata);
        if name == UNKNOWN_LABEL || name.is_empty() {
            continue;
        }
        let valid_path = {
            let raw = conn.metadata.process_path.trim();
            if !raw.is_empty() && Path::new(raw).is_file() {
                Some(raw.to_string())
            } else {
                None
            }
        };
        let entry = by_name.entry(name).or_insert((None, 0));
        entry.1 = entry.1.saturating_add(1);
        if entry.0.is_none() && valid_path.is_some() {
            entry.0 = valid_path;
        }
    }
    let mut apps: Vec<RunningAppInfo> = by_name
        .into_iter()
        .map(
            |(process_name, (process_path, connection_count))| RunningAppInfo {
                process_name,
                process_path,
                connection_count,
            },
        )
        .collect();
    apps.sort_by(|a, b| {
        b.connection_count
            .cmp(&a.connection_count)
            .then_with(|| a.process_name.cmp(&b.process_name))
    });
    apps.truncate(MAX_RUNNING_APPS);
    apps
}

/// Returns active processes observed in Mihomo's current `/connections` snapshot.
/// Never scans `/Applications` or other host directories.
pub async fn list_running_apps(core: &CoreManager) -> Result<Vec<RunningAppInfo>, String> {
    let Some((controller_port, controller_secret, _)) = core.traffic_session().await else {
        return Ok(Vec::new());
    };
    let url = format!("http://127.0.0.1:{controller_port}/connections");
    let mut req = core.http_client.get(&url).timeout(Duration::from_secs(2));
    if !controller_secret.is_empty() {
        req = req.bearer_auth(&controller_secret);
    }
    let response = match req.send().await {
        Ok(resp) if resp.status().is_success() => resp,
        _ => return Ok(Vec::new()),
    };
    let raw: RawSnapshot = match response.json().await {
        Ok(snapshot) => snapshot,
        Err(_) => return Ok(Vec::new()),
    };
    let connections = raw.connections.unwrap_or_default();
    Ok(extract_running_apps(&connections))
}

fn host_label(metadata: &RawMetadata) -> String {
    let host = metadata
        .host
        .trim()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if !host.is_empty() {
        return host;
    }
    if metadata.destination_ip.trim().is_empty() {
        return UNKNOWN_LABEL.to_string();
    }
    join_host_port(&metadata.destination_ip, &metadata.destination_port)
}

/// Mihomo reports `chains` node-first (e.g. `[node, innerGroup, outerGroup]`),
/// so the first non-empty hop is the concrete outbound that carried the traffic.
fn egress_label(chains: &[String]) -> String {
    chains
        .iter()
        .map(|name| name.trim())
        .find(|name| !name.is_empty())
        .unwrap_or(UNKNOWN_LABEL)
        .to_string()
}

fn parse_start_ms(start: Option<&str>, now_ms: u64) -> u64 {
    start
        .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
        .and_then(|value| u64::try_from(value.timestamp_millis()).ok())
        .unwrap_or(now_ms)
}

fn rate_per_second(delta: u64, elapsed_ms: u64) -> u64 {
    let seconds = (elapsed_ms.max(200) as f64) / 1000.0;
    (delta as f64 / seconds).round().min(u64::MAX as f64) as u64
}

fn connection_view(
    connection: &RawConnection,
    now_ms: u64,
    upload_speed: u64,
    download_speed: u64,
) -> MihomoConnectionItem {
    let metadata = &connection.metadata;
    let network = metadata.network.trim().to_ascii_lowercase();
    MihomoConnectionItem {
        id: connection.id.clone(),
        host: localized_unknown(host_label(metadata)),
        network: if network.is_empty() {
            "tcp".to_string()
        } else {
            network
        },
        connection_type: if metadata.connection_type.is_empty() {
            "Unknown".to_string()
        } else {
            metadata.connection_type.clone()
        },
        source_ip: if metadata.source_ip.trim().is_empty() {
            "-".to_string()
        } else {
            join_host_port(&metadata.source_ip, &metadata.source_port)
        },
        destination_ip: if metadata.destination_ip.trim().is_empty() {
            "-".to_string()
        } else {
            join_host_port(&metadata.destination_ip, &metadata.destination_port)
        },
        rule: if connection.rule.is_empty() {
            "MATCH".to_string()
        } else {
            connection.rule.clone()
        },
        rule_payload: connection.rule_payload.clone(),
        chains: connection.chains.clone(),
        upload: connection.upload,
        download: connection.download,
        upload_speed,
        download_speed,
        start_time: parse_start_ms(connection.start.as_deref(), now_ms),
        closed: false,
        process: if metadata.process.trim().is_empty() {
            None
        } else {
            Some(metadata.process.clone())
        },
        process_path: if metadata.process_path.trim().is_empty() {
            None
        } else {
            Some(metadata.process_path.clone())
        },
    }
}

#[derive(Default)]
struct CollectorCore {
    session: Option<SessionKey>,
    totals: Option<TrafficTotals>,
    connections: HashMap<String, ConnectionBaseline>,
    /// Per-day/dimension key sets live in memory for the process lifetime;
    /// crossing midnight resets cardinality naturally without SQLite prewarm.
    dimension_keys: HashMap<&'static str, DimensionKeySet>,
    key_day: Option<String>,
    /// Deltas that have not been persisted yet (failed SQLite writes).
    pending: PendingTraffic,
    /// Last write error; used to log only when the failure first appears/changes.
    last_write_error: Option<String>,
}

struct CollectorOutput {
    snapshot: MihomoConnectionsSnapshot,
    delta: TrafficDelta,
}

impl CollectorCore {
    fn reset(&mut self) {
        self.session = None;
        self.totals = None;
        self.connections.clear();
    }

    fn ingest(
        &mut self,
        session: SessionKey,
        upload_total: u64,
        download_total: u64,
        connections: Vec<RawConnection>,
        now_ms: u64,
        day: &str,
    ) -> CollectorOutput {
        if self.key_day.as_deref() != Some(day) {
            self.dimension_keys.clear();
            self.key_day = Some(day.to_string());
        }
        let fresh_session = self.session.as_ref() != Some(&session);
        let counters_reset = self
            .totals
            .map(|totals| upload_total < totals.upload || download_total < totals.download)
            .unwrap_or(true);

        if fresh_session || counters_reset {
            // Never guess across a core restart or a new collector session. The
            // current snapshot becomes the new baseline and is not billed.
            let active = connections
                .iter()
                .map(|connection| connection_view(connection, now_ms, 0, 0))
                .collect();
            self.connections = connections
                .iter()
                .map(|connection| {
                    (
                        connection.id.clone(),
                        ConnectionBaseline {
                            upload: connection.upload,
                            download: connection.download,
                            sampled_at_ms: now_ms,
                        },
                    )
                })
                .collect();
            self.session = Some(session);
            self.totals = Some(TrafficTotals {
                upload: upload_total,
                download: download_total,
            });
            return CollectorOutput {
                snapshot: MihomoConnectionsSnapshot {
                    download_total,
                    upload_total,
                    active,
                },
                delta: TrafficDelta::default(),
            };
        }

        let previous_totals = self.totals.unwrap_or_default();
        let delta_upload = upload_total.saturating_sub(previous_totals.upload);
        let delta_download = download_total.saturating_sub(previous_totals.download);
        let mut next_connections = HashMap::with_capacity(connections.len());
        let mut dimensions: HashMap<(&'static str, String), (u64, u64)> = HashMap::new();
        let mut active = Vec::with_capacity(connections.len());

        for connection in &connections {
            let previous = self.connections.get(&connection.id);
            let (upload_speed, download_speed) = match previous {
                Some(previous) => {
                    let elapsed_ms = now_ms.saturating_sub(previous.sampled_at_ms).max(200);
                    (
                        rate_per_second(
                            connection.upload.saturating_sub(previous.upload),
                            elapsed_ms,
                        ),
                        rate_per_second(
                            connection.download.saturating_sub(previous.download),
                            elapsed_ms,
                        ),
                    )
                }
                None => (0, 0),
            };

            if let Some(previous) = previous {
                let upload = connection.upload.saturating_sub(previous.upload);
                let download = connection.download.saturating_sub(previous.download);
                if upload > 0 || download > 0 {
                    add_dimension(
                        &mut dimensions,
                        "host",
                        host_label(&connection.metadata),
                        upload,
                        download,
                    );
                    add_dimension(
                        &mut dimensions,
                        "egress",
                        egress_label(&connection.chains),
                        upload,
                        download,
                    );
                    add_dimension(
                        &mut dimensions,
                        "rule",
                        rule_label(&connection.rule, &connection.rule_payload),
                        upload,
                        download,
                    );
                    add_dimension(
                        &mut dimensions,
                        "process",
                        process_label(&connection.metadata),
                        upload,
                        download,
                    );
                }
            }

            active.push(connection_view(
                connection,
                now_ms,
                upload_speed,
                download_speed,
            ));
            next_connections.insert(
                connection.id.clone(),
                ConnectionBaseline {
                    upload: connection.upload,
                    download: connection.download,
                    sampled_at_ms: now_ms,
                },
            );
        }

        self.totals = Some(TrafficTotals {
            upload: upload_total,
            download: download_total,
        });
        self.connections = next_connections;

        let mut resolved_dimensions: HashMap<(&'static str, String), (u64, u64)> = HashMap::new();
        for ((dimension, key), (upload, download)) in dimensions {
            let truncated = truncate_key(key);
            let target_key = self
                .dimension_keys
                .entry(dimension)
                .or_default()
                .resolve(&truncated);
            let entry = resolved_dimensions
                .entry((dimension, target_key))
                .or_insert((0, 0));
            entry.0 = entry.0.saturating_add(upload);
            entry.1 = entry.1.saturating_add(download);
        }
        let mut dimensions: Vec<DimensionDelta> = resolved_dimensions
            .into_iter()
            .map(|((dimension, key), (upload, download))| DimensionDelta {
                dimension,
                key,
                upload,
                download,
            })
            .collect();
        dimensions.sort_by(|a, b| a.dimension.cmp(b.dimension).then_with(|| a.key.cmp(&b.key)));

        CollectorOutput {
            snapshot: MihomoConnectionsSnapshot {
                download_total,
                upload_total,
                active,
            },
            delta: TrafficDelta {
                upload: delta_upload,
                download: delta_download,
                dimensions,
            },
        }
    }
}

fn add_dimension(
    dimensions: &mut HashMap<(&'static str, String), (u64, u64)>,
    dimension: &'static str,
    key: String,
    upload: u64,
    download: u64,
) {
    let entry = dimensions.entry((dimension, key)).or_insert((0, 0));
    entry.0 = entry.0.saturating_add(upload);
    entry.1 = entry.1.saturating_add(download);
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// Whether the current hidden tick should poll: the first hidden tick, then
/// one in every [`HIDDEN_COLLECT_EVERY`] ticks.
fn hidden_tick_due(phase: &mut u32) -> bool {
    let due = *phase == 0;
    *phase = (*phase + 1) % HIDDEN_COLLECT_EVERY;
    due
}

#[derive(Default)]
struct DailyPruneState {
    pruned_day: Option<String>,
    last_error: Option<String>,
}

impl DailyPruneState {
    fn should_attempt(&self, day: &str) -> bool {
        self.pruned_day.as_deref() != Some(day)
    }

    fn record_success(&mut self, day: &str) {
        self.pruned_day = Some(day.to_string());
        self.last_error = None;
    }

    fn record_failure(&mut self, error: &str) -> bool {
        if self.last_error.as_deref() == Some(error) {
            return false;
        }
        self.last_error = Some(error.to_string());
        true
    }
}

fn spawn_traffic_pruner(core: Arc<CoreManager>) {
    tauri::async_runtime::spawn(async move {
        let mut ticker = tokio::time::interval(PRUNE_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut state = DailyPruneState::default();
        loop {
            ticker.tick().await;
            let today = Local::now().date_naive();
            let today_text = today.format("%Y-%m-%d").to_string();
            if !state.should_attempt(&today_text) {
                continue;
            }
            let root = core.paths.root.clone();
            let result =
                tokio::task::spawn_blocking(move || prune_traffic_history(&root, today)).await;
            let error = match result {
                Ok(Ok(())) => {
                    state.record_success(&today_text);
                    None
                }
                Ok(Err(error)) => Some(error),
                Err(error) => Some(error.to_string()),
            };
            if let Some(error) = error {
                if state.record_failure(&error) {
                    eprintln!("[vanta] 清理过期流量统计失败: {error}");
                }
            }
        }
    });
}

/// The single consumer of Mihomo's connection list. It fans the live snapshot
/// out to the UI while recording only deltas of cumulative counters locally.
pub fn spawn_collector(app: AppHandle, core: Arc<CoreManager>) {
    spawn_traffic_pruner(core.clone());
    tauri::async_runtime::spawn(async move {
        let client = match reqwest::Client::builder().timeout(SAMPLE_TIMEOUT).build() {
            Ok(client) => client,
            Err(error) => {
                eprintln!("[vanta] 初始化流量采集客户端失败: {error}");
                return;
            }
        };
        let mut ticker = tokio::time::interval(COLLECT_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        ticker.tick().await;
        let mut collector = CollectorCore::default();
        let mut hidden_phase: u32 = 0;

        loop {
            ticker.tick().await;
            let window_active = refresh_main_window_activity(&app).await;
            if window_active {
                hidden_phase = 0;
            } else if !hidden_tick_due(&mut hidden_phase) {
                continue;
            }
            let Some((controller_port, controller_secret, started_at_ms)) =
                core.traffic_session().await
            else {
                collector.reset();
                continue;
            };

            let url = format!("http://127.0.0.1:{controller_port}/connections");
            let response = match client
                .get(&url)
                .bearer_auth(&controller_secret)
                .send()
                .await
            {
                Ok(response) if response.status().is_success() => response,
                _ => continue,
            };
            let raw = match response.json::<RawSnapshot>().await {
                Ok(raw) => raw,
                Err(_) => continue,
            };
            let Some((upload_total, download_total, connections)) = raw.into_parts() else {
                continue;
            };

            let now = Local::now();
            let day = now.format("%Y-%m-%d").to_string();
            let quarter = format!(
                "{}:{:02}",
                now.format("%Y-%m-%dT%H"),
                (now.minute() / u32::from(QUARTER_MINUTES)) * u32::from(QUARTER_MINUTES)
            );
            let now_ms = unix_ms();
            let output = collector.ingest(
                SessionKey {
                    started_at_ms,
                    controller_port,
                    controller_secret,
                },
                upload_total,
                download_total,
                connections,
                now_ms,
                &day,
            );
            // Emitted on every poll (including the 1/5 hidden cadence) so the
            // tray's current-exit summary keeps tracking background traffic.
            let _ = app.emit("connections-snapshot", &output.snapshot);

            collector.pending.merge(&day, &quarter, output.delta);
            if !collector.pending.is_empty() {
                let root = core.paths.root.clone();
                // Retry all pending buckets plus the new delta in one SQLite
                // transaction. `pending` is left untouched until success, so a
                // failed write is retried/merged on the next tick rather than
                // billing the same bytes twice.
                let batch = collector.pending.snapshot();
                let write_result =
                    tokio::task::spawn_blocking(move || record_delta_batch(&root, &batch)).await;
                let error = match write_result {
                    Ok(Ok(())) => {
                        collector.pending.clear();
                        collector.last_write_error = None;
                        None
                    }
                    Ok(Err(error)) => Some(error),
                    Err(error) => Some(error.to_string()),
                };
                if let Some(error) = error {
                    if collector.last_write_error.as_deref() != Some(error.as_str()) {
                        eprintln!("[vanta] 写入流量统计失败: {error}");
                        collector.last_write_error = Some(error);
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_ticks_sample_once_then_every_fifth_tick() {
        let mut phase = 0;
        let decisions: Vec<bool> = (0..11).map(|_| hidden_tick_due(&mut phase)).collect();
        assert_eq!(
            decisions,
            vec![true, false, false, false, false, true, false, false, false, false, true]
        );
    }
    use std::fs;
    use std::path::PathBuf;

    fn temp_root() -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "vanta-traffic-test-{}",
            uuid::Uuid::new_v4().simple()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn session() -> SessionKey {
        SessionKey {
            started_at_ms: 1_000,
            controller_port: 9_097,
            controller_secret: "secret".to_string(),
        }
    }

    fn raw_connection(
        id: &str,
        upload: u64,
        download: u64,
        host: &str,
        egress: &str,
    ) -> RawConnection {
        RawConnection {
            id: id.to_string(),
            metadata: RawMetadata {
                network: "TCP".to_string(),
                connection_type: "HTTP".to_string(),
                source_ip: "127.0.0.1".to_string(),
                source_port: "12345".to_string(),
                destination_ip: "203.0.113.10".to_string(),
                destination_port: "443".to_string(),
                host: host.to_string(),
                process: String::new(),
                process_path: String::new(),
            },
            upload,
            download,
            start: None,
            chains: vec![egress.to_string(), "Proxy".to_string()],
            rule: "MATCH".to_string(),
            rule_payload: String::new(),
        }
    }

    fn snapshot(
        upload_total: u64,
        download_total: u64,
        connections: Vec<RawConnection>,
    ) -> (u64, u64, Vec<RawConnection>) {
        (upload_total, download_total, connections)
    }

    fn ingest(
        collector: &mut CollectorCore,
        session: SessionKey,
        (upload, download, connections): (u64, u64, Vec<RawConnection>),
        now_ms: u64,
    ) -> CollectorOutput {
        collector.ingest(session, upload, download, connections, now_ms, "2026-12-15")
    }

    fn dimension<'a>(
        dimensions: &'a [DimensionDelta],
        dimension: &str,
        key: &str,
    ) -> Option<&'a DimensionDelta> {
        dimensions
            .iter()
            .find(|item| item.dimension == dimension && item.key == key)
    }

    #[test]
    fn first_snapshot_is_baseline_then_observed_deltas_are_attributed() {
        let mut collector = CollectorCore::default();
        let first = ingest(
            &mut collector,
            session(),
            snapshot(
                100,
                200,
                vec![raw_connection("a", 10, 20, "Example.COM.", "NodeA")],
            ),
            1_000,
        );
        assert_eq!(first.delta.upload, 0);
        assert_eq!(first.delta.download, 0);
        assert!(first.delta.dimensions.is_empty());
        assert_eq!(first.snapshot.active[0].host, "example.com");
        assert_eq!(first.snapshot.active[0].upload_speed, 0);

        let second = ingest(
            &mut collector,
            session(),
            snapshot(
                150,
                260,
                vec![
                    raw_connection("a", 30, 50, "example.com", "NodeA"),
                    raw_connection("b", 5, 5, "new.example", "DIRECT"),
                ],
            ),
            2_000,
        );
        assert_eq!(second.delta.upload, 50);
        assert_eq!(second.delta.download, 60);
        let a = second
            .snapshot
            .active
            .iter()
            .find(|item| item.id == "a")
            .unwrap();
        assert_eq!(a.upload_speed, 20);
        assert_eq!(a.download_speed, 30);
        assert_eq!(a.upload, 30);
        assert_eq!(a.download, 50);
        assert_eq!(
            dimension(&second.delta.dimensions, "host", "example.com").unwrap(),
            &DimensionDelta {
                dimension: "host",
                key: "example.com".to_string(),
                upload: 20,
                download: 30,
            }
        );
        assert_eq!(
            dimension(&second.delta.dimensions, "egress", "NodeA")
                .unwrap()
                .upload,
            20
        );
        assert!(dimension(&second.delta.dimensions, "host", "new.example").is_none());
        assert_eq!(
            dimension(&second.delta.dimensions, "rule", "MATCH")
                .unwrap()
                .download,
            30
        );
        assert_eq!(
            dimension(&second.delta.dimensions, "process", UNKNOWN_LABEL)
                .unwrap()
                .upload,
            20
        );
        assert_eq!(second.delta.dimensions.len(), 4);
    }

    #[test]
    fn counter_reset_and_new_session_rebaseline_without_counting() {
        let mut collector = CollectorCore::default();
        ingest(
            &mut collector,
            session(),
            snapshot(100, 200, vec![raw_connection("a", 10, 20, "a.com", "N")]),
            1_000,
        );
        let restarted = ingest(
            &mut collector,
            session(),
            snapshot(40, 70, vec![raw_connection("b", 4, 7, "b.com", "N")]),
            2_000,
        );
        assert_eq!(restarted.delta.upload, 0);
        assert_eq!(restarted.delta.download, 0);
        assert!(restarted.delta.dimensions.is_empty());
        assert_eq!(restarted.snapshot.active[0].download_speed, 0);

        let after_restart = ingest(
            &mut collector,
            session(),
            snapshot(50, 80, vec![raw_connection("b", 14, 17, "b.com", "N")]),
            3_000,
        );
        assert_eq!(after_restart.delta.upload, 10);
        assert_eq!(after_restart.delta.download, 10);

        let new_session = ingest(
            &mut collector,
            SessionKey {
                started_at_ms: 2_000,
                ..session()
            },
            snapshot(500, 600, vec![raw_connection("c", 10, 20, "c.com", "N")]),
            4_000,
        );
        assert_eq!(new_session.delta.upload, 0);
        assert_eq!(new_session.delta.download, 0);
        assert!(new_session.delta.dimensions.is_empty());
    }

    #[test]
    fn missing_host_falls_back_to_destination_and_port() {
        let metadata = RawMetadata {
            destination_ip: "2001:db8::1".to_string(),
            destination_port: "443".to_string(),
            ..RawMetadata::default()
        };
        assert_eq!(host_label(&metadata), "[2001:db8::1]:443");
    }

    #[test]
    fn egress_label_uses_first_non_empty_chain_entry() {
        let chains = vec![String::new(), "Node".to_string(), "Select".to_string()];
        assert_eq!(egress_label(&chains), "Node");
        assert_eq!(egress_label(&[]), "未知");
    }

    #[test]
    fn parses_mihomo_snapshot_field_names_and_flexible_ports() {
        let raw: RawSnapshot = serde_json::from_str(
            r#"{
                "uploadTotal": 12,
                "downloadTotal": 34,
                "connections": [{
                    "id": "c1",
                    "metadata": {
                        "network": "tcp",
                        "type": "HTTP",
                        "sourceIP": "127.0.0.1",
                        "sourcePort": 51234,
                        "destinationIP": "203.0.113.5",
                        "destinationPort": "443",
                        "host": "Example.COM",
                        "process": "curl",
                        "processPath": "/usr/bin/curl"
                    },
                    "upload": 5,
                    "download": 6,
                    "start": "2026-12-15T10:00:00Z",
                    "chains": null,
                    "rule": "MATCH",
                    "rulePayload": ""
                }]
            }"#,
        )
        .unwrap();
        assert_eq!(raw.upload_total, Some(12));
        assert_eq!(raw.download_total, Some(34));
        let connection = raw.connections.as_ref().unwrap().first().unwrap();
        assert_eq!(connection.start.as_deref(), Some("2026-12-15T10:00:00Z"));
        assert!(connection.chains.is_empty());
        let view = connection_view(connection, 1_000, 0, 0);
        assert_eq!(view.host, "example.com");
        assert_eq!(view.source_ip, "127.0.0.1:51234");
        assert_eq!(view.destination_ip, "203.0.113.5:443");
        assert_eq!(view.process.as_deref(), Some("curl"));
        assert_eq!(view.process_path.as_deref(), Some("/usr/bin/curl"));
        assert_eq!(view.start_time, 1_797_328_800_000);

        let empty: RawSnapshot =
            serde_json::from_str(r#"{"uploadTotal":0,"downloadTotal":0,"connections":null}"#)
                .unwrap();
        assert!(empty.connections.is_none());
    }

    #[test]
    fn daily_rollups_accumulate_fill_missing_days_and_clear() {
        let root = temp_root();
        let end = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        record_delta(
            &root,
            "2026-12-14",
            "2026-12-14T22:15",
            &TrafficDelta {
                upload: 3,
                download: 4,
                dimensions: vec![DimensionDelta {
                    dimension: "host",
                    key: "example.com".to_string(),
                    upload: 3,
                    download: 4,
                }],
            },
        )
        .unwrap();
        record_delta(
            &root,
            "2026-12-15",
            "2026-12-15T14:00",
            &TrafficDelta {
                upload: 10,
                download: 20,
                dimensions: vec![
                    DimensionDelta {
                        dimension: "host",
                        key: "example.com".to_string(),
                        upload: 7,
                        download: 11,
                    },
                    DimensionDelta {
                        dimension: "egress",
                        key: "NodeA".to_string(),
                        upload: 10,
                        download: 20,
                    },
                ],
            },
        )
        .unwrap();
        record_delta(
            &root,
            "2026-12-15",
            "2026-12-15T14:15",
            &TrafficDelta {
                upload: 5,
                download: 6,
                dimensions: vec![DimensionDelta {
                    dimension: "host",
                    key: "example.com".to_string(),
                    upload: 5,
                    download: 6,
                }],
            },
        )
        .unwrap();

        let stats = load_traffic_stats_for_end(&root, end, 7).unwrap();
        assert_eq!(stats.days.len(), 7);
        assert_eq!(stats.days[5].day, "2026-12-14");
        assert_eq!(stats.days[5].upload, 3);
        assert_eq!(stats.days[5].download, 4);
        assert_eq!(stats.days[6].day, "2026-12-15");
        assert_eq!(stats.days[6].upload, 15);
        assert_eq!(stats.days[6].download, 26);
        assert_eq!(stats.days[0].upload, 0);
        assert_eq!(stats.total_upload, 18);
        assert_eq!(stats.total_download, 30);
        assert_eq!(stats.host.len(), 1);
        assert_eq!(stats.host[0].key, "example.com");
        assert_eq!(stats.host[0].upload, 15);
        assert_eq!(stats.host[0].download, 21);
        assert_eq!(stats.egress.len(), 1);
        assert_eq!(stats.egress[0].download, 20);
        let today = load_traffic_quarters(&root, Some("2026-12-15")).unwrap();
        assert_eq!(today.day, "2026-12-15");
        assert_eq!(today.quarters.len(), 96);
        assert_eq!(today.quarters[56].start_minute, 14 * 60);
        assert_eq!(today.quarters[56].upload, 10);
        assert_eq!(today.quarters[56].download, 20);
        assert_eq!(today.quarters[57].start_minute, 14 * 60 + 15);
        assert_eq!(today.quarters[57].upload, 5);
        assert_eq!(today.quarters[57].download, 6);
        assert_eq!(today.quarters[55].upload, 0);
        assert_eq!(today.quarters[88].start_minute, 22 * 60);
        assert_eq!(today.quarters[95].start_minute, 23 * 60 + 45);
        assert_eq!(today.total_upload, 15);
        assert_eq!(today.total_download, 26);

        let previous = load_traffic_quarters(&root, Some("2026-12-14")).unwrap();
        assert_eq!(previous.quarters[89].start_minute, 22 * 60 + 15);
        assert_eq!(previous.quarters[89].upload, 3);
        assert_eq!(previous.quarters[89].download, 4);
        assert_eq!(previous.quarters[56].upload, 0);

        let missing = load_traffic_quarters(&root, Some("2026-12-13")).unwrap();
        assert_eq!(missing.total_upload, 0);
        assert_eq!(missing.total_download, 0);
        assert!(load_traffic_quarters(&root, Some("not-a-date")).is_err());
        let tomorrow = (Local::now().date_naive() + ChronoDuration::days(1))
            .format("%Y-%m-%d")
            .to_string();
        assert!(load_traffic_quarters(&root, Some(&tomorrow)).is_err());

        clear_traffic_stats(&root).unwrap();
        let empty = load_traffic_stats_for_end(&root, end, 7).unwrap();
        let empty_quarters = load_traffic_quarters(&root, Some("2026-12-15")).unwrap();
        assert_eq!(empty.total_upload, 0);
        assert_eq!(empty.total_download, 0);
        assert_eq!(empty.days.len(), 7);
        assert_eq!(empty_quarters.quarters.len(), 96);
        assert!(empty_quarters
            .quarters
            .iter()
            .all(|quarter| quarter.upload == 0 && quarter.download == 0));
        assert!(empty.host.is_empty());
        assert!(empty.egress.is_empty());
        assert!(empty.rule.is_empty());
        assert!(empty.process.is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn failed_write_keeps_pending_delta_and_merges_into_next_write() {
        let root = temp_root();
        // Point the DB at a path whose parent is a regular file so open_db fails.
        let blocked_root = root.join("blocked");
        fs::write(&blocked_root, "not a directory").unwrap();

        let mut pending = PendingTraffic::default();
        pending.merge(
            "2026-12-15",
            "2026-12-15T10:00",
            TrafficDelta {
                upload: 10,
                download: 20,
                dimensions: vec![DimensionDelta {
                    dimension: "host",
                    key: "example.com".to_string(),
                    upload: 10,
                    download: 20,
                }],
            },
        );
        let first_attempt = pending.snapshot();
        assert!(record_delta_batch(&blocked_root, &first_attempt).is_err());
        // The failed write must not clear pending state.
        assert!(!pending.is_empty());

        // The next collector tick adds its new delta to the same quarter.
        pending.merge(
            "2026-12-15",
            "2026-12-15T10:00",
            TrafficDelta {
                upload: 5,
                download: 7,
                dimensions: vec![
                    DimensionDelta {
                        dimension: "host",
                        key: "example.com".to_string(),
                        upload: 5,
                        download: 7,
                    },
                    DimensionDelta {
                        dimension: "egress",
                        key: "NodeA".to_string(),
                        upload: 5,
                        download: 7,
                    },
                ],
            },
        );
        let retry = pending.snapshot();
        assert_eq!(retry.len(), 1);
        assert_eq!(retry[0].day, "2026-12-15");
        assert_eq!(retry[0].quarter, "2026-12-15T10:00");
        assert_eq!(retry[0].delta.upload, 15);
        assert_eq!(retry[0].delta.download, 27);
        let host = dimension(&retry[0].delta.dimensions, "host", "example.com").unwrap();
        assert_eq!((host.upload, host.download), (15, 27));
        let egress = dimension(&retry[0].delta.dimensions, "egress", "NodeA").unwrap();
        assert_eq!((egress.upload, egress.download), (5, 7));

        // A successful retry persists the combined amounts exactly once.
        record_delta_batch(&root, &retry).unwrap();
        pending.clear();
        assert!(pending.is_empty());
        let end = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        let stats = load_traffic_stats_for_end(&root, end, 1).unwrap();
        assert_eq!(stats.total_upload, 15);
        assert_eq!(stats.total_download, 27);
        assert_eq!(stats.host[0].upload, 15);
        assert_eq!(stats.host[0].download, 27);
        assert_eq!(stats.egress[0].upload, 5);
        let quarters = load_traffic_quarters(&root, Some("2026-12-15")).unwrap();
        assert_eq!(quarters.quarters[40].upload, 15);
        assert_eq!(quarters.quarters[40].download, 27);

        // A second successful flush must not re-bill the earlier bucket.
        record_delta_batch(
            &root,
            &[DatedTrafficDelta {
                day: "2026-12-15".to_string(),
                quarter: "2026-12-15T10:00".to_string(),
                delta: TrafficDelta::default(),
            }],
        )
        .unwrap();
        let stats = load_traffic_stats_for_end(&root, end, 1).unwrap();
        assert_eq!(stats.total_upload, 15);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn pending_delta_dimensions_and_buckets_stay_bounded_without_losing_bytes() {
        let mut pending = PendingTraffic::default();
        let mut expected_dimension_upload = 0u64;
        for index in 0..(MAX_PENDING_DIMENSION_KEYS + 50) {
            let bytes = index as u64 + 1;
            expected_dimension_upload += bytes;
            pending.merge(
                "2026-12-15",
                "2026-12-15T10:00",
                TrafficDelta {
                    upload: bytes,
                    download: bytes,
                    dimensions: vec![DimensionDelta {
                        dimension: "host",
                        key: format!("h{index}.example"),
                        upload: bytes,
                        download: bytes,
                    }],
                },
            );
        }
        let batch = pending.snapshot();
        assert_eq!(batch.len(), 1);
        let delta = &batch[0].delta;
        assert!(delta.dimensions.len() <= MAX_PENDING_DIMENSION_KEYS);
        assert_eq!(delta.upload, expected_dimension_upload);
        assert_eq!(
            delta.dimensions.iter().map(|item| item.upload).sum::<u64>(),
            expected_dimension_upload
        );
        assert!(delta.dimensions.iter().any(|item| item.key == OTHER_KEY));

        // More day/quarter buckets than the cap: bytes are preserved by folding
        // into the oldest bucket, while the bucket count stays bounded.
        let mut pending = PendingTraffic::default();
        let mut expected_total = 0u64;
        for index in 0..(MAX_PENDING_BUCKETS + 4) {
            expected_total += 1;
            pending.merge(
                "2026-12-15",
                &format!("2026-12-15T{:02}:{:02}", index / 4, (index % 4) * 15),
                TrafficDelta {
                    upload: 1,
                    download: 1,
                    dimensions: Vec::new(),
                },
            );
        }
        let batch = pending.snapshot();
        assert_eq!(batch.len(), MAX_PENDING_BUCKETS);
        assert_eq!(
            batch.iter().map(|bucket| bucket.delta.upload).sum::<u64>(),
            expected_total
        );
    }

    #[test]
    fn rule_and_process_dimensions_persist_and_cap_cardinality_into_other() {
        let root = temp_root();
        let end = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        let mut collector = CollectorCore::default();
        let conns: Vec<RawConnection> = (0..(MAX_KEYS_PER_DAY_DIMENSION + 5))
            .map(|i| raw_connection(&format!("c{i}"), 0, 0, &format!("h{i}.example.com"), "Node"))
            .collect();
        // Baseline then a second sample so every active connection produces a delta.
        ingest(
            &mut collector,
            session(),
            snapshot(0, 0, conns.clone()),
            1_000,
        );
        let conns2: Vec<RawConnection> = conns
            .into_iter()
            .map(|mut c| {
                c.upload = 1;
                c.download = 2;
                c
            })
            .collect();
        let output = ingest(&mut collector, session(), snapshot(100, 200, conns2), 2_000);
        let mut dims = output.delta.dimensions;
        dims.push(DimensionDelta {
            dimension: "rule",
            key: rule_label("DOMAIN-SUFFIX", "openai.com"),
            upload: 10,
            download: 20,
        });
        dims.push(DimensionDelta {
            dimension: "process",
            key: process_label(&RawMetadata {
                process: "curl".to_string(),
                ..RawMetadata::default()
            }),
            upload: 4,
            download: 8,
        });
        record_delta(
            &root,
            "2026-12-15",
            "2026-12-15T10:00",
            &TrafficDelta {
                upload: 100,
                download: 200,
                dimensions: dims,
            },
        )
        .unwrap();

        let stats = load_traffic_stats_for_end(&root, end, 1).unwrap();
        assert_eq!(stats.host.len(), MAX_KEYS_PER_DAY_DIMENSION + 1);
        let other = stats
            .host
            .iter()
            .find(|row| row.key == t!("core.trafficStats.other"))
            .expect("overflow folded into localized other bucket");
        assert_eq!(other.upload, 5);
        assert_eq!(other.download, 10);
        assert!(stats
            .rule
            .iter()
            .any(|row| row.key == "DOMAIN-SUFFIX,openai.com"));
        assert!(stats.process.iter().any(|row| row.key == "curl"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_fields_do_not_reset_baseline_and_long_keys_are_truncated() {
        let mut collector = CollectorCore::default();
        let first = ingest(
            &mut collector,
            session(),
            snapshot(100, 200, vec![raw_connection("a", 10, 20, "a.com", "N")]),
            1_000,
        );
        assert_eq!(first.delta.upload, 0);

        // A malformed response without totals must not be accepted as a zero baseline.
        let malformed: RawSnapshot = serde_json::from_str("{}").unwrap();
        assert!(malformed.into_parts().is_none());

        let long_node = "x".repeat(MAX_DIMENSION_KEY_CHARS + 50);
        let second = ingest(
            &mut collector,
            session(),
            snapshot(
                150,
                260,
                vec![raw_connection("a", 30, 50, "a.com", &long_node)],
            ),
            2_000,
        );
        assert_eq!(second.delta.upload, 50);
        let truncated: String = long_node.chars().take(MAX_DIMENSION_KEY_CHARS).collect();
        let egress = dimension(&second.delta.dimensions, "egress", &truncated).unwrap();
        assert_eq!(egress.key.chars().count(), MAX_DIMENSION_KEY_CHARS);
    }

    #[test]
    fn extract_running_apps_deduplicates_sorts_and_filters_invalid_paths() {
        let root = temp_root();
        let real_bin = root.join("fake-app");
        fs::write(&real_bin, b"ok").unwrap();
        let dir_path = root.to_string_lossy().to_string();

        let mut c1 = raw_connection("1", 1, 1, "a.com", "Node");
        c1.metadata.process = "AppA".to_string();
        c1.metadata.process_path = real_bin.to_string_lossy().to_string();
        let mut c2 = raw_connection("2", 1, 1, "b.com", "Node");
        c2.metadata.process = "AppB".to_string();
        c2.metadata.process_path = dir_path;
        let mut c3 = raw_connection("3", 1, 1, "c.com", "Node");
        c3.metadata.process = "AppA".to_string();
        let c4 = raw_connection("4", 1, 1, "d.com", "Node");

        let apps = extract_running_apps(&[c1, c2, c3, c4]);
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].process_name, "AppA");
        assert_eq!(apps[0].connection_count, 2);
        assert_eq!(
            apps[0].process_path.as_deref(),
            Some(real_bin.to_string_lossy().as_ref())
        );
        assert_eq!(apps[1].process_name, "AppB");
        assert_eq!(apps[1].connection_count, 1);
        assert!(apps[1].process_path.is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn prune_traffic_history_deletes_only_rows_older_than_retention() {
        let root = temp_root();
        let today = Local::now().date_naive();
        let cutoff = today - ChronoDuration::days(TRAFFIC_RETENTION_DAYS);
        let expired = cutoff - ChronoDuration::days(1);
        let expired_day = expired.format("%Y-%m-%d").to_string();
        let cutoff_day = cutoff.format("%Y-%m-%d").to_string();
        let today_day = today.format("%Y-%m-%d").to_string();

        record_delta(
            &root,
            &expired_day,
            &format!("{expired_day}T23:45"),
            &TrafficDelta {
                upload: 1,
                download: 2,
                dimensions: vec![DimensionDelta {
                    dimension: "host",
                    key: "expired.example".to_string(),
                    upload: 1,
                    download: 2,
                }],
            },
        )
        .unwrap();
        record_delta(
            &root,
            &cutoff_day,
            &format!("{cutoff_day}T00:00"),
            &TrafficDelta {
                upload: 10,
                download: 20,
                dimensions: vec![DimensionDelta {
                    dimension: "host",
                    key: "cutoff.example".to_string(),
                    upload: 10,
                    download: 20,
                }],
            },
        )
        .unwrap();
        record_delta(
            &root,
            &today_day,
            &format!("{today_day}T12:00"),
            &TrafficDelta {
                upload: 100,
                download: 200,
                dimensions: vec![DimensionDelta {
                    dimension: "host",
                    key: "today.example".to_string(),
                    upload: 100,
                    download: 200,
                }],
            },
        )
        .unwrap();

        prune_traffic_history(&root, today).unwrap();

        let conn = open_db(&root).unwrap();
        let daily_days: Vec<String> = conn
            .prepare("SELECT day FROM traffic_daily_total ORDER BY day")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(daily_days, vec![cutoff_day.clone(), today_day.clone()]);
        let dimension_days: Vec<String> = conn
            .prepare("SELECT DISTINCT day FROM traffic_daily_dimension ORDER BY day")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(dimension_days, vec![cutoff_day.clone(), today_day.clone()]);
        let quarters: Vec<String> = conn
            .prepare("SELECT quarter FROM traffic_quarter_hour_total ORDER BY quarter")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(
            quarters,
            vec![format!("{cutoff_day}T00:00"), format!("{today_day}T12:00")]
        );
        let cutoff_stats = load_traffic_stats_for_end(&root, cutoff, 1).unwrap();
        assert_eq!(cutoff_stats.total_upload, 10);
        assert_eq!(cutoff_stats.total_download, 20);
        assert_eq!(cutoff_stats.host[0].upload, 10);
        assert_eq!(
            load_traffic_quarters(&root, Some(&cutoff_day))
                .unwrap()
                .total_upload,
            10
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn prune_traffic_history_keeps_recent_data_loadable() {
        let root = temp_root();
        let today = Local::now().date_naive();
        let cutoff = today - ChronoDuration::days(TRAFFIC_RETENTION_DAYS);
        let expired = cutoff - ChronoDuration::days(1);
        let expired_day = expired.format("%Y-%m-%d").to_string();
        let today_day = today.format("%Y-%m-%d").to_string();

        record_delta(
            &root,
            &expired_day,
            &format!("{expired_day}T10:00"),
            &TrafficDelta {
                upload: 9_999,
                download: 9_999,
                dimensions: vec![DimensionDelta {
                    dimension: "host",
                    key: "expired.example".to_string(),
                    upload: 9_999,
                    download: 9_999,
                }],
            },
        )
        .unwrap();
        record_delta(
            &root,
            &today_day,
            &format!("{today_day}T10:00"),
            &TrafficDelta {
                upload: 123,
                download: 456,
                dimensions: vec![DimensionDelta {
                    dimension: "egress",
                    key: "NodeA".to_string(),
                    upload: 123,
                    download: 456,
                }],
            },
        )
        .unwrap();

        prune_traffic_history(&root, today).unwrap();
        prune_traffic_history(&root, today).unwrap();

        let stats = load_traffic_stats(&root, 7).unwrap();
        assert_eq!(stats.total_upload, 123);
        assert_eq!(stats.total_download, 456);
        assert_eq!(
            stats
                .days
                .iter()
                .find(|day| day.day == today_day)
                .map(|day| (day.upload, day.download)),
            Some((123, 456))
        );
        assert_eq!(stats.egress.len(), 1);
        assert_eq!(stats.egress[0].key, "NodeA");
        assert!(stats.host.is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn daily_prune_state_attempts_until_success_and_dedups_errors() {
        let mut state = DailyPruneState::default();
        assert!(state.should_attempt("2026-12-15"));
        assert!(state.record_failure("locked"));
        assert!(!state.record_failure("locked"));
        assert!(state.should_attempt("2026-12-15"));
        assert!(state.record_failure("disk full"));
        assert!(!state.record_failure("disk full"));
        state.record_success("2026-12-15");
        assert!(!state.should_attempt("2026-12-15"));
        assert!(state.should_attempt("2026-12-16"));
    }

    #[test]
    fn open_db_retries_while_first_wal_initialization_is_locked() {
        let root = temp_root();
        let db_path = root.join(DB_FILE);
        let locker = Connection::open(&db_path).unwrap();
        locker
            .execute_batch("BEGIN IMMEDIATE; CREATE TABLE lock_holder (x INTEGER);")
            .unwrap();
        let (retry_tx, retry_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let opener_path = db_path.clone();
        let opener = std::thread::spawn(move || {
            open_db_with_wait(
                &opener_path,
                std::time::Instant::now() + Duration::from_secs(10),
                || {
                    retry_tx.send(()).unwrap();
                    release_rx.recv().unwrap();
                },
            )
        });
        retry_rx.recv().unwrap();
        locker.execute_batch("ROLLBACK;").unwrap();
        release_tx.send(()).unwrap();
        assert!(
            opener.join().unwrap().is_ok(),
            "open_db should retry past a transient writer lock"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn prune_traffic_history_fails_without_panicking_and_succeeds_after_repair() {
        let root = temp_root();
        let db_path = root.join(DB_FILE);
        fs::create_dir_all(&db_path).unwrap();
        let today = Local::now().date_naive();
        assert!(prune_traffic_history(&root, today).is_err());
        fs::remove_dir_all(&db_path).unwrap();
        let cutoff = today - ChronoDuration::days(TRAFFIC_RETENTION_DAYS);
        let expired = (cutoff - ChronoDuration::days(1))
            .format("%Y-%m-%d")
            .to_string();
        record_delta(
            &root,
            &expired,
            &format!("{expired}T10:00"),
            &TrafficDelta {
                upload: 5,
                download: 6,
                dimensions: Vec::new(),
            },
        )
        .unwrap();
        prune_traffic_history(&root, today).unwrap();
        let conn = open_db(&root).unwrap();
        let remaining: i64 = conn
            .query_row("SELECT COUNT(*) FROM traffic_daily_total", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(remaining, 0);
        let _ = fs::remove_dir_all(&root);
    }
}
