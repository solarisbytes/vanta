use crate::core::manager::CoreManager;
use crate::core::models::{
    MihomoConnectionItem, MihomoConnectionsSnapshot, TrafficDay, TrafficDimensionRow,
    TrafficQuarter, TrafficQuarters, TrafficStats,
};
use crate::core::window_state::refresh_main_window_activity;
use crate::t;
use chrono::{DateTime, Duration as ChronoDuration, Local, NaiveDate, Timelike};
use rusqlite::{params, Connection};
use serde::{Deserialize, Deserializer};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

const DB_FILE: &str = "traffic.db";
const COLLECT_INTERVAL: Duration = Duration::from_secs(1);
/// While the window is hidden/minimized, poll only every Nth 1 s tick (the
/// snapshot is still emitted at that cadence so the tray summary stays fresh).
/// Cumulative counters still aggregate for long-lived connections, while
/// short-lived connections may be missed in the per-domain breakdown.
const HIDDEN_COLLECT_EVERY: u32 = 5;
const SAMPLE_TIMEOUT: Duration = Duration::from_millis(900);
const QUARTER_MINUTES: u16 = 15;
const QUARTERS_PER_DAY: u16 = 96;

// ---------- Storage ----------

fn open_db(root: &Path) -> Result<Connection, String> {
    let conn = Connection::open(root.join(DB_FILE))
        .map_err(|e| t!("core.trafficStats.openTrafficDbFailed", e = e))?;
    conn.busy_timeout(Duration::from_secs(2))
        .map_err(|e| t!("core.trafficStats.setTrafficDbTimeoutFailed", e = e))?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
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
    )
    .map_err(|e| t!("core.trafficStats.initTrafficDbFailed", e = e))?;
    Ok(conn)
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

fn record_delta(root: &Path, day: &str, quarter: &str, delta: &TrafficDelta) -> Result<(), String> {
    let mut conn = open_db(root)?;
    let tx = conn
        .transaction()
        .map_err(|e| t!("core.trafficStats.beginTrafficWriteFailed", e = e))?;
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

fn load_dimension_rows(
    conn: &Connection,
    start: &str,
    end: &str,
) -> Result<(Vec<TrafficDimensionRow>, Vec<TrafficDimensionRow>), String> {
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
    for row in rows {
        let (dimension, key, upload, download) =
            row.map_err(|e| t!("core.trafficStats.readTrafficBreakdownFailed", e = e))?;
        let item = TrafficDimensionRow {
            key: localized_unknown(key),
            upload: upload.max(0) as u64,
            download: download.max(0) as u64,
        };
        match dimension.as_str() {
            "host" => host.push(item),
            "egress" => egress.push(item),
            _ => {}
        }
    }
    Ok((host, egress))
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

    let (host, egress) = load_dimension_rows(&conn, &start_text, &end_text)?;
    Ok(TrafficStats {
        days: daily,
        host,
        egress,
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

// ---------- Mihomo connection sampling ----------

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
    upload_total: u64,
    #[serde(default)]
    download_total: u64,
    #[serde(default)]
    connections: Option<Vec<RawConnection>>,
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

    fn ingest(&mut self, session: SessionKey, raw: RawSnapshot, now_ms: u64) -> CollectorOutput {
        let RawSnapshot {
            upload_total,
            download_total,
            connections: raw_connections,
        } = raw;
        let connections = raw_connections.unwrap_or_default();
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

        let mut dimensions: Vec<DimensionDelta> = dimensions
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

/// The single consumer of Mihomo's connection list. It fans the live snapshot
/// out to the UI while recording only deltas of cumulative counters locally.
pub fn spawn_collector(app: AppHandle, core: Arc<CoreManager>) {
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

            let now_ms = unix_ms();
            let output = collector.ingest(
                SessionKey {
                    started_at_ms,
                    controller_port,
                    controller_secret,
                },
                raw,
                now_ms,
            );
            // Emitted on every poll (including the 1/5 hidden cadence) so the
            // tray's current-exit summary keeps tracking background traffic.
            let _ = app.emit("connections-snapshot", &output.snapshot);

            if output.delta.upload > 0
                || output.delta.download > 0
                || !output.delta.dimensions.is_empty()
            {
                let now = Local::now();
                let day = now.format("%Y-%m-%d").to_string();
                let quarter = format!(
                    "{}:{:02}",
                    now.format("%Y-%m-%dT%H"),
                    (now.minute() / u32::from(QUARTER_MINUTES)) * u32::from(QUARTER_MINUTES)
                );
                let root = core.paths.root.clone();
                let delta = output.delta;
                match tokio::task::spawn_blocking(move || {
                    record_delta(&root, &day, &quarter, &delta)
                })
                .await
                {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => eprintln!("[vanta] 写入流量统计失败: {error}"),
                    Err(error) => eprintln!("[vanta] 流量统计写入任务异常: {error}"),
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
    ) -> RawSnapshot {
        RawSnapshot {
            upload_total,
            download_total,
            connections: Some(connections),
        }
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
        let first = collector.ingest(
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

        let second = collector.ingest(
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
        assert_eq!(second.delta.dimensions.len(), 2);
    }

    #[test]
    fn counter_reset_and_new_session_rebaseline_without_counting() {
        let mut collector = CollectorCore::default();
        collector.ingest(
            session(),
            snapshot(100, 200, vec![raw_connection("a", 10, 20, "a.com", "N")]),
            1_000,
        );
        let restarted = collector.ingest(
            session(),
            snapshot(40, 70, vec![raw_connection("b", 4, 7, "b.com", "N")]),
            2_000,
        );
        assert_eq!(restarted.delta.upload, 0);
        assert_eq!(restarted.delta.download, 0);
        assert!(restarted.delta.dimensions.is_empty());
        assert_eq!(restarted.snapshot.active[0].download_speed, 0);

        let after_restart = collector.ingest(
            session(),
            snapshot(50, 80, vec![raw_connection("b", 14, 17, "b.com", "N")]),
            3_000,
        );
        assert_eq!(after_restart.delta.upload, 10);
        assert_eq!(after_restart.delta.download, 10);

        let new_session = collector.ingest(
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
        assert_eq!(raw.upload_total, 12);
        assert_eq!(raw.download_total, 34);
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
        let _ = fs::remove_dir_all(&root);
    }
}
