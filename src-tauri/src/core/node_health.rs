use crate::core::controller;
use crate::core::manager::CoreManager;
use crate::core::models::{
    NodeHealthGroupShare, NodeHealthNode, NodeHealthReport, NodeHealthSample, NodeHealthSeries,
    NodeHealthSource, NodeHealthSummary,
};
use crate::t;
use chrono::Utc;
use rusqlite::{params, Connection, Row, Transaction, TransactionBehavior};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;
use tauri::{AppHandle, Emitter};

const DB_FILE: &str = "health.db";
pub const RETENTION_MS: i64 = 7 * 24 * 60 * 60 * 1000;
pub const DEFAULT_WINDOW_HOURS: u32 = 24;
pub const FAILOVER_FAILURE_THRESHOLD: u32 = 2;
pub const FAILOVER_COOLDOWN_MS: i64 = 5 * 60 * 1000;
pub const FAILOVER_SAMPLE_INTERVAL_MIN: u32 = 5;
const MAX_SAMPLED_GROUPS: usize = 8;
const GROUP_SAMPLE_TIMEOUT: Duration = Duration::from_secs(12);
const DEFAULT_SERIES_LIMIT: u32 = 500;
const MIN_SERIES_LIMIT: u32 = 50;
const MAX_SERIES_LIMIT: u32 = 2000;
const MAX_SERIES_FAILURES: i64 = 20;

fn open_db(root: &Path) -> Result<Connection, String> {
    let conn = Connection::open(root.join(DB_FILE))
        .map_err(|e| t!("core.nodeHealth.openDbFailed", e = e))?;
    conn.busy_timeout(Duration::from_secs(5))
        .map_err(|e| t!("core.nodeHealth.openDbFailed", e = e))?;
    enable_wal_with_retry(&conn)?;
    conn.execute_batch(
        "PRAGMA synchronous = NORMAL;
         CREATE TABLE IF NOT EXISTS node_health_sample (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             ts INTEGER NOT NULL,
             group_name TEXT NOT NULL,
             node_name TEXT NOT NULL,
             delay_ms INTEGER,
             ok INTEGER NOT NULL,
             sample_url TEXT NOT NULL,
             source TEXT NOT NULL DEFAULT 'scheduled'
         );
         CREATE INDEX IF NOT EXISTS idx_health_node_ts
             ON node_health_sample(node_name, ts);
         CREATE INDEX IF NOT EXISTS idx_health_ts
             ON node_health_sample(ts);
         CREATE TABLE IF NOT EXISTS health_meta (
             key TEXT PRIMARY KEY NOT NULL,
             value TEXT NOT NULL
         );",
    )
    .map_err(|e| t!("core.nodeHealth.initDbFailed", e = e))?;
    migrate_source_column(&conn)?;
    Ok(conn)
}

fn enable_wal_with_retry(conn: &Connection) -> Result<(), String> {
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        match conn.query_row("PRAGMA journal_mode = WAL;", [], |row| {
            row.get::<_, String>(0)
        }) {
            Ok(_) => return Ok(()),
            Err(rusqlite::Error::SqliteFailure(code, _))
                if matches!(
                    code.code,
                    rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
                ) && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(err) => return Err(t!("core.nodeHealth.initDbFailed", e = err)),
        }
    }
}

fn table_has_column(conn: &Connection, table: &str, column: &str) -> Result<bool, String> {
    let mut stmt = conn
        .prepare(&format!("PRAGMA table_info({table})"))
        .map_err(|e| t!("core.nodeHealth.initDbFailed", e = e))?;
    let mut rows = stmt
        .query(params![])
        .map_err(|e| t!("core.nodeHealth.initDbFailed", e = e))?;
    while let Some(row) = rows
        .next()
        .map_err(|e| t!("core.nodeHealth.initDbFailed", e = e))?
    {
        let name: String = row
            .get(1)
            .map_err(|e| t!("core.nodeHealth.initDbFailed", e = e))?;
        if name == column {
            return Ok(true);
        }
    }
    Ok(false)
}

fn migrate_source_column(conn: &Connection) -> Result<(), String> {
    if table_has_column(conn, "node_health_sample", "source")? {
        return Ok(());
    }
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
        .map_err(|e| t!("core.nodeHealth.initDbFailed", e = e))?;
    if table_has_column(&tx, "node_health_sample", "source")? {
        return tx
            .commit()
            .map_err(|e| t!("core.nodeHealth.initDbFailed", e = e));
    }
    let migrated = tx.execute_batch(
        "ALTER TABLE node_health_sample
             ADD COLUMN source TEXT NOT NULL DEFAULT 'scheduled';
         UPDATE node_health_sample SET source = 'manual'
             WHERE group_name = 'manual' AND source = 'scheduled';",
    );
    if let Err(err) = migrated {
        let _ = tx.rollback();
        if table_has_column(conn, "node_health_sample", "source")? {
            return Ok(());
        }
        return Err(t!("core.nodeHealth.initDbFailed", e = err));
    }
    tx.commit()
        .map_err(|e| t!("core.nodeHealth.initDbFailed", e = e))
}

pub fn record_samples(
    root: &Path,
    group: &str,
    samples: &[(String, Option<u32>)],
    sample_url: &str,
    now: i64,
    source: NodeHealthSource,
) -> Result<(), String> {
    if samples.is_empty() {
        return Ok(());
    }
    let mut conn = open_db(root)?;
    let tx = conn
        .transaction()
        .map_err(|e| t!("core.nodeHealth.writeFailed", e = e))?;
    for (node, delay) in samples {
        let ok = delay.is_some_and(|value| value > 0);
        tx.execute(
            "INSERT INTO node_health_sample (ts, group_name, node_name, delay_ms, ok, sample_url, source)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                now,
                group,
                node,
                delay.map(|value| value as i64),
                if ok { 1 } else { 0 },
                sample_url,
                source.as_db_str()
            ],
        )
        .map_err(|e| t!("core.nodeHealth.writeFailed", e = e))?;
    }
    tx.execute(
        "DELETE FROM node_health_sample WHERE ts < ?1",
        params![now.saturating_sub(RETENTION_MS)],
    )
    .map_err(|e| t!("core.nodeHealth.writeFailed", e = e))?;
    tx.commit()
        .map_err(|e| t!("core.nodeHealth.writeFailed", e = e))?;
    Ok(())
}

fn percentile(sorted: &[u32], fraction: f64) -> Option<u32> {
    if sorted.is_empty() {
        return None;
    }
    let index = ((sorted.len() as f64 * fraction).ceil() as usize)
        .saturating_sub(1)
        .min(sorted.len() - 1);
    Some(sorted[index])
}

fn jitter(valid_delays: &[u32]) -> Option<u32> {
    if valid_delays.len() < 2 {
        return None;
    }
    let total: u64 = valid_delays
        .windows(2)
        .map(|pair| pair[0].abs_diff(pair[1]) as u64)
        .sum();
    Some((total / (valid_delays.len() as u64 - 1)) as u32)
}

fn is_success(delay: Option<u32>, ok: bool) -> bool {
    ok && delay.is_some_and(|value| value > 0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct SampleMetrics {
    sample_count: u32,
    success_rate: f64,
    last_delay_ms: Option<u32>,
    p95_delay_ms: Option<u32>,
    jitter_ms: Option<u32>,
    consecutive_failures: u32,
}

#[derive(Default)]
struct SampleAccumulator {
    sample_count: u32,
    successes: u32,
    delays: Vec<u32>,
    last_delay_ms: Option<u32>,
    trailing_failures: u32,
    last_ok_at: Option<i64>,
}

impl SampleAccumulator {
    fn push(&mut self, delay: Option<u32>, ok: bool, ts: i64) {
        self.sample_count = self.sample_count.saturating_add(1);
        if ok {
            if let Some(value) = delay {
                self.last_delay_ms = (value > 0).then_some(value);
            }
        }
        match delay {
            Some(value) if ok && value > 0 => {
                self.successes = self.successes.saturating_add(1);
                self.delays.push(value);
                self.last_ok_at = Some(ts);
                self.trailing_failures = 0;
            }
            _ => {
                self.trailing_failures = self.trailing_failures.saturating_add(1);
            }
        }
    }

    fn finish(mut self) -> SampleMetrics {
        self.delays.sort_unstable();
        SampleMetrics {
            sample_count: self.sample_count,
            success_rate: success_rate(self.sample_count, self.successes),
            last_delay_ms: self.last_delay_ms,
            p95_delay_ms: percentile(&self.delays, 0.95),
            jitter_ms: jitter(&self.delays),
            consecutive_failures: self.trailing_failures,
        }
    }
}

fn success_rate(sample_count: u32, successes: u32) -> f64 {
    if sample_count == 0 {
        0.0
    } else {
        successes as f64 / sample_count as f64
    }
}

#[cfg(test)]
fn build_summary(
    group: String,
    node: String,
    samples: &[(Option<u32>, bool)],
    last_ok_at: Option<i64>,
) -> NodeHealthSummary {
    let mut accumulator = SampleAccumulator::default();
    for (delay, ok) in samples {
        accumulator.push(*delay, *ok, 0);
    }
    let metrics = accumulator.finish();
    NodeHealthSummary {
        node,
        group,
        sample_count: metrics.sample_count,
        success_rate: metrics.success_rate,
        last_delay_ms: metrics.last_delay_ms,
        p95_delay_ms: metrics.p95_delay_ms,
        jitter_ms: metrics.jitter_ms,
        last_ok_at,
        consecutive_failures: metrics.consecutive_failures,
    }
}

fn sort_summaries(summaries: &mut [NodeHealthSummary]) {
    summaries.sort_by(|a, b| {
        b.success_rate
            .partial_cmp(&a.success_rate)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.p95_delay_ms.cmp(&b.p95_delay_ms))
            .then_with(|| a.node.cmp(&b.node))
    });
}

#[cfg(test)]
pub fn summarize_from_rows(rows: &[(String, String, Option<u32>, bool)]) -> Vec<NodeHealthSummary> {
    type GroupedDelays = BTreeMap<(String, String), Vec<(Option<u32>, bool)>>;
    let mut grouped: GroupedDelays = BTreeMap::new();
    for (group, node, delay, ok) in rows {
        grouped
            .entry((group.clone(), node.clone()))
            .or_default()
            .push((*delay, *ok));
    }
    let mut summaries: Vec<NodeHealthSummary> = grouped
        .into_iter()
        .map(|((group, node), samples)| build_summary(group, node, &samples, None))
        .collect();
    sort_summaries(&mut summaries);
    summaries
}

fn window_start(now: i64, window_hours: u32) -> i64 {
    now.saturating_sub(i64::from(window_hours) * 60 * 60 * 1000)
}

const GROUPED_SAMPLES_SQL: &str =
    "SELECT group_name, node_name, delay_ms, ok, ts FROM node_health_sample
     WHERE ts >= ?1 ORDER BY ts ASC, id ASC";

type GroupedSampleRow = (String, String, Option<u32>, bool, i64);

fn read_grouped_sample_row(row: &Row<'_>) -> rusqlite::Result<GroupedSampleRow> {
    let delay: Option<i64> = row.get(2)?;
    Ok((
        row.get::<_, String>(0)?,
        row.get::<_, String>(1)?,
        delay.and_then(|value| u32::try_from(value).ok()),
        row.get::<_, i64>(3)? != 0,
        row.get::<_, i64>(4)?,
    ))
}

pub fn summarize(
    root: &Path,
    window_hours: u32,
    now: i64,
) -> Result<Vec<NodeHealthSummary>, String> {
    let conn = open_db(root)?;
    let since = window_start(now, window_hours.max(1));
    let mut stmt = conn
        .prepare(GROUPED_SAMPLES_SQL)
        .map_err(|e| t!("core.nodeHealth.queryFailed", e = e))?;
    let rows = stmt
        .query_map(params![since], read_grouped_sample_row)
        .map_err(|e| t!("core.nodeHealth.queryFailed", e = e))?;
    let mut grouped: BTreeMap<(String, String), SampleAccumulator> = BTreeMap::new();
    for row in rows {
        let (group, node, delay, ok, ts) =
            row.map_err(|e| t!("core.nodeHealth.queryFailed", e = e))?;
        grouped
            .entry((group, node))
            .or_default()
            .push(delay, ok, ts);
    }
    let mut summaries: Vec<NodeHealthSummary> = grouped
        .into_iter()
        .map(|((group, node), accumulator)| {
            let last_ok_at = accumulator.last_ok_at;
            let metrics = accumulator.finish();
            NodeHealthSummary {
                node,
                group,
                sample_count: metrics.sample_count,
                success_rate: metrics.success_rate,
                last_delay_ms: metrics.last_delay_ms,
                p95_delay_ms: metrics.p95_delay_ms,
                jitter_ms: metrics.jitter_ms,
                last_ok_at,
                consecutive_failures: metrics.consecutive_failures,
            }
        })
        .collect();
    sort_summaries(&mut summaries);
    Ok(summaries)
}

#[derive(Default)]
struct GroupTally {
    sample_count: u32,
    successes: u32,
}

#[derive(Default)]
struct NodeAggregate {
    accumulator: SampleAccumulator,
    groups: BTreeMap<String, GroupTally>,
}

fn sort_nodes(nodes: &mut [NodeHealthNode]) {
    nodes.sort_by(|a, b| {
        a.success_rate
            .partial_cmp(&b.success_rate)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| match (a.p95_delay_ms, b.p95_delay_ms) {
                (Some(left), Some(right)) => right.cmp(&left),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => std::cmp::Ordering::Equal,
            })
            .then_with(|| a.node.cmp(&b.node))
    });
}

pub fn report(
    root: &Path,
    window_hours: Option<u32>,
    now: i64,
) -> Result<NodeHealthReport, String> {
    let window = window_hours.unwrap_or(DEFAULT_WINDOW_HOURS).clamp(1, 168);
    let conn = open_db(root)?;
    let since = window_start(now, window);
    let mut stmt = conn
        .prepare(GROUPED_SAMPLES_SQL)
        .map_err(|e| t!("core.nodeHealth.queryFailed", e = e))?;
    let rows = stmt
        .query_map(params![since], read_grouped_sample_row)
        .map_err(|e| t!("core.nodeHealth.queryFailed", e = e))?;
    let mut aggregates: BTreeMap<String, NodeAggregate> = BTreeMap::new();
    for row in rows {
        let (group, node, delay, ok, ts) =
            row.map_err(|e| t!("core.nodeHealth.queryFailed", e = e))?;
        let aggregate = aggregates.entry(node).or_default();
        aggregate.accumulator.push(delay, ok, ts);
        let tally = aggregate.groups.entry(group).or_default();
        tally.sample_count = tally.sample_count.saturating_add(1);
        if is_success(delay, ok) {
            tally.successes = tally.successes.saturating_add(1);
        }
    }
    let mut nodes: Vec<NodeHealthNode> = aggregates
        .into_iter()
        .map(|(node, aggregate)| {
            let NodeAggregate {
                accumulator,
                groups,
            } = aggregate;
            let last_ok_at = accumulator.last_ok_at;
            let metrics = accumulator.finish();
            NodeHealthNode {
                node,
                sample_count: metrics.sample_count,
                success_rate: metrics.success_rate,
                last_delay_ms: metrics.last_delay_ms,
                p95_delay_ms: metrics.p95_delay_ms,
                jitter_ms: metrics.jitter_ms,
                last_ok_at,
                consecutive_failures: metrics.consecutive_failures,
                groups: groups
                    .into_iter()
                    .map(|(group, tally)| NodeHealthGroupShare {
                        group,
                        sample_count: tally.sample_count,
                        success_rate: success_rate(tally.sample_count, tally.successes),
                    })
                    .collect(),
            }
        })
        .collect();
    sort_nodes(&mut nodes);
    Ok(NodeHealthReport {
        generated_at: now,
        window_hours: window,
        nodes,
    })
}

fn read_sample_row(row: &Row<'_>) -> rusqlite::Result<NodeHealthSample> {
    let delay: Option<i64> = row.get(1)?;
    let source: Option<String> = row.get(3)?;
    Ok(NodeHealthSample {
        ts: row.get(0)?,
        delay_ms: delay.and_then(|value| u32::try_from(value).ok()),
        ok: row.get::<_, i64>(2)? != 0,
        source: NodeHealthSource::from_db_str(source.as_deref().unwrap_or_default()),
        group: row.get(4)?,
    })
}

pub fn series(
    root: &Path,
    node: &str,
    window_hours: Option<u32>,
    limit: Option<u32>,
    now: i64,
) -> Result<NodeHealthSeries, String> {
    let window = window_hours.unwrap_or(DEFAULT_WINDOW_HOURS).clamp(1, 168);
    let limit = limit
        .unwrap_or(DEFAULT_SERIES_LIMIT)
        .clamp(MIN_SERIES_LIMIT, MAX_SERIES_LIMIT);
    if node.is_empty() {
        return Ok(NodeHealthSeries {
            node: node.to_string(),
            window_hours: window,
            total: 0,
            samples: Vec::new(),
            failures: Vec::new(),
        });
    }
    let conn = open_db(root)?;
    let since = window_start(now, window);
    let tx = conn
        .unchecked_transaction()
        .map_err(|e| t!("core.nodeHealth.queryFailed", e = e))?;
    let counted: i64 = tx
        .query_row(
            "SELECT COUNT(*) FROM node_health_sample WHERE node_name = ?1 AND ts >= ?2",
            params![node, since],
            |row| row.get(0),
        )
        .map_err(|e| t!("core.nodeHealth.queryFailed", e = e))?;
    let total = u32::try_from(counted).unwrap_or(u32::MAX);
    let step = if total > limit {
        u64::from(total).div_ceil(u64::from(limit))
    } else {
        1
    };
    let mut samples: Vec<NodeHealthSample> = Vec::new();
    {
        let mut stmt = tx
            .prepare(
                "SELECT ts, delay_ms, ok, source, group_name FROM node_health_sample
                 WHERE node_name = ?1 AND ts >= ?2 ORDER BY ts ASC, id ASC",
            )
            .map_err(|e| t!("core.nodeHealth.queryFailed", e = e))?;
        let rows = stmt
            .query_map(params![node, since], read_sample_row)
            .map_err(|e| t!("core.nodeHealth.queryFailed", e = e))?;
        let mut index = 0u64;
        for row in rows {
            let sample = row.map_err(|e| t!("core.nodeHealth.queryFailed", e = e))?;
            if index.is_multiple_of(step) {
                samples.push(sample);
            }
            index = index.saturating_add(1);
        }
    }
    let mut failures: Vec<NodeHealthSample> = Vec::new();
    {
        let mut stmt = tx
            .prepare(
                "SELECT ts, delay_ms, ok, source, group_name FROM node_health_sample
                 WHERE node_name = ?1 AND ts >= ?2 AND ok = 0
                 ORDER BY ts DESC, id DESC LIMIT ?3",
            )
            .map_err(|e| t!("core.nodeHealth.queryFailed", e = e))?;
        let rows = stmt
            .query_map(params![node, since, MAX_SERIES_FAILURES], read_sample_row)
            .map_err(|e| t!("core.nodeHealth.queryFailed", e = e))?;
        for row in rows {
            failures.push(row.map_err(|e| t!("core.nodeHealth.queryFailed", e = e))?);
        }
    }
    tx.commit()
        .map_err(|e| t!("core.nodeHealth.queryFailed", e = e))?;
    Ok(NodeHealthSeries {
        node: node.to_string(),
        window_hours: window,
        total,
        samples,
        failures,
    })
}

pub fn decide_failover(
    current: &str,
    members: &[String],
    summaries: &[NodeHealthSummary],
    last_switch_at: i64,
    now: i64,
) -> Option<String> {
    if last_switch_at > 0 && now.saturating_sub(last_switch_at) < FAILOVER_COOLDOWN_MS {
        return None;
    }
    let current_summary = summaries.iter().find(|item| item.node == current)?;
    if current_summary.consecutive_failures < FAILOVER_FAILURE_THRESHOLD {
        return None;
    }
    let current_p95 = current_summary.p95_delay_ms;
    let current_rate = current_summary.success_rate;
    let mut candidates: Vec<&NodeHealthSummary> = summaries
        .iter()
        .filter(|item| item.node != current)
        .filter(|item| members.iter().any(|member| member == &item.node))
        .filter(|item| item.sample_count > 0 && item.success_rate >= 0.5)
        .filter(|item| item.consecutive_failures < FAILOVER_FAILURE_THRESHOLD)
        .collect();
    candidates.sort_by(|a, b| {
        b.success_rate
            .partial_cmp(&a.success_rate)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.p95_delay_ms.cmp(&b.p95_delay_ms))
            .then_with(|| a.node.cmp(&b.node))
    });
    let best = candidates.into_iter().next()?;
    let better_rate = best.success_rate > current_rate;
    let better_p95 = match (best.p95_delay_ms, current_p95) {
        (Some(candidate), Some(current_delay)) => candidate < current_delay,
        (Some(_), None) => true,
        _ => false,
    };
    if !better_rate && !better_p95 {
        return None;
    }
    Some(best.node.clone())
}

fn read_meta_i64(conn: &Connection, key: &str) -> i64 {
    conn.query_row(
        "SELECT value FROM health_meta WHERE key = ?1",
        params![key],
        |row| row.get::<_, String>(0),
    )
    .ok()
    .and_then(|value| value.parse::<i64>().ok())
    .unwrap_or(0)
}

fn write_meta_i64(conn: &Connection, key: &str, value: i64) -> Result<(), String> {
    conn.execute(
        "INSERT INTO health_meta (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value.to_string()],
    )
    .map_err(|e| t!("core.nodeHealth.writeFailed", e = e))?;
    Ok(())
}

fn record_last_failover(root: &Path, now: i64) {
    if let Ok(conn) = open_db(root) {
        let _ = write_meta_i64(&conn, "last_failover_at", now);
    }
}

async fn attempt_failover(
    core: &CoreManager,
    app: Option<&AppHandle>,
    group_name: &str,
    current: &str,
    members: &[String],
    last_switch_at: i64,
    now: i64,
) -> Option<i64> {
    let summaries = match summarize(&core.paths.root, DEFAULT_WINDOW_HOURS, now) {
        Ok(summaries) => summaries,
        Err(err) => {
            eprintln!("[vanta] summarize node health failed: {err}");
            return None;
        }
    };
    let group_summaries: Vec<NodeHealthSummary> = summaries
        .into_iter()
        .filter(|item| {
            item.group == group_name && members.iter().any(|member| member == &item.node)
        })
        .collect();
    let next = decide_failover(current, members, &group_summaries, last_switch_at, now)?;
    record_last_failover(&core.paths.root, now);
    match controller::select_proxy(core, group_name, &next).await {
        Ok(()) => {
            core.logs.record(
                "info",
                "health",
                &format!("auto failover: group {group_name} switched from {current} to {next}"),
            );
            if let Some(app) = app {
                let _ = app.emit(
                    "health-failover",
                    serde_json::json!({
                        "group": group_name,
                        "from": current,
                        "to": next,
                    }),
                );
            }
        }
        Err(err) => {
            core.logs.record(
                "error",
                "health",
                &format!("auto failover failed: group {group_name} {current} -> {next}: {err}"),
            );
            if let Some(app) = app {
                let _ = app.emit(
                    "background-error",
                    serde_json::json!({ "source": "health", "message": err }),
                );
            }
        }
    }
    Some(now)
}

pub async fn maybe_failover_for_group(
    core: &CoreManager,
    group_name: &str,
    app: Option<&AppHandle>,
) -> Result<(), String> {
    if !core.settings.lock().await.auto_failover_enabled {
        return Ok(());
    }
    let view = controller::fetch_proxies(core).await?;
    let Some(group) = view.groups.iter().find(|group| {
        group.name == group_name && group.group_type == "Selector" && group.fixed.is_none()
    }) else {
        return Ok(());
    };
    let members: Vec<String> = group
        .all
        .iter()
        .filter(|name| view.nodes.contains_key(*name))
        .cloned()
        .collect();
    if members.is_empty() {
        return Ok(());
    }
    let now = Utc::now().timestamp_millis();
    let last_switch_at = {
        let conn = open_db(&core.paths.root)?;
        read_meta_i64(&conn, "last_failover_at")
    };
    attempt_failover(
        core,
        app,
        &group.name,
        &group.now,
        &members,
        last_switch_at,
        now,
    )
    .await;
    Ok(())
}

pub async fn sample_and_maybe_failover(
    core: &CoreManager,
    app: Option<&AppHandle>,
) -> Result<(), String> {
    if !core.status().await.core_running {
        return Ok(());
    }
    let view = controller::fetch_proxies(core).await?;
    let settings = core.settings.lock().await.clone();
    let probe_url = crate::core::models::effective_delay_test_url(&settings);
    let now = Utc::now().timestamp_millis();
    let leaf_names: std::collections::HashSet<String> = view.nodes.keys().cloned().collect();
    let mut last_switch_at = {
        let conn = open_db(&core.paths.root)?;
        read_meta_i64(&conn, "last_failover_at")
    };
    for group in view
        .groups
        .iter()
        .filter(|group| {
            group.group_type == "Selector"
                || group.group_type == "URLTest"
                || group.group_type == "Fallback"
        })
        .take(MAX_SAMPLED_GROUPS)
    {
        let members: Vec<String> = group
            .all
            .iter()
            .filter(|name| leaf_names.contains(*name))
            .cloned()
            .collect();
        if members.is_empty() {
            continue;
        }
        let delays = match tokio::time::timeout(
            GROUP_SAMPLE_TIMEOUT,
            controller::test_group_delay(core, &group.name),
        )
        .await
        {
            Ok(Ok(delays)) => delays,
            Ok(Err(err)) => {
                core.logs.record(
                    "warning",
                    "health",
                    &format!("health sample failed for {}: {err}", group.name),
                );
                continue;
            }
            Err(_) => {
                core.logs.record(
                    "warning",
                    "health",
                    &format!("health sample timed out for {}", group.name),
                );
                continue;
            }
        };
        let samples: Vec<(String, Option<u32>)> = members
            .iter()
            .map(|name| {
                let delay = delays.get(name).copied().unwrap_or(0);
                (
                    name.clone(),
                    (delay > 0).then_some(delay.min(u32::MAX as i64) as u32),
                )
            })
            .collect();
        if samples.is_empty() {
            continue;
        }
        if let Err(err) = record_samples(
            &core.paths.root,
            &group.name,
            &samples,
            probe_url,
            now,
            NodeHealthSource::Scheduled,
        ) {
            eprintln!("[vanta] record node health failed: {err}");
            continue;
        }
        if settings.auto_failover_enabled && group.group_type == "Selector" && group.fixed.is_none()
        {
            if let Some(updated) = attempt_failover(
                core,
                app,
                &group.name,
                &group.now,
                &members,
                last_switch_at,
                now,
            )
            .await
            {
                last_switch_at = updated;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    fn temp_root() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("vanta-health-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn reference_metrics(samples: &[(Option<u32>, bool)]) -> SampleMetrics {
        let sample_count = samples.len() as u32;
        let successes = samples
            .iter()
            .filter(|(delay, ok)| is_success(*delay, *ok))
            .count() as u32;
        let mut valid_delays: Vec<u32> = samples
            .iter()
            .filter_map(|(delay, ok)| (*ok).then_some(*delay).flatten())
            .filter(|delay| *delay > 0)
            .collect();
        let last_delay_ms = samples
            .iter()
            .rev()
            .find_map(|(delay, ok)| (*ok).then_some(*delay).flatten())
            .filter(|delay| *delay > 0);
        valid_delays.sort_unstable();
        let mut consecutive_failures = 0u32;
        for (delay, ok) in samples.iter().rev() {
            if is_success(*delay, *ok) {
                break;
            }
            consecutive_failures = consecutive_failures.saturating_add(1);
        }
        SampleMetrics {
            sample_count,
            success_rate: success_rate(sample_count, successes),
            last_delay_ms,
            p95_delay_ms: percentile(&valid_delays, 0.95),
            jitter_ms: jitter(&valid_delays),
            consecutive_failures,
        }
    }

    fn insert_raw_rows(root: &Path, rows: &[(Option<u32>, bool)], base: i64) {
        let mut conn = open_db(root).unwrap();
        let tx = conn.transaction().unwrap();
        {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO node_health_sample
                         (ts, group_name, node_name, delay_ms, ok, sample_url, source)
                     VALUES (?1, 'G', 'A', ?2, ?3, 'u', 'scheduled')",
                )
                .unwrap();
            for (index, (delay, ok)) in rows.iter().enumerate() {
                stmt.execute(params![
                    base + index as i64,
                    delay.map(i64::from),
                    if *ok { 1 } else { 0 }
                ])
                .unwrap();
            }
        }
        tx.commit().unwrap();
    }

    #[test]
    fn streaming_accumulator_matches_reference_metrics() {
        let root = temp_root();
        let base = 1_000_000_000_000i64;
        let rows: Vec<(Option<u32>, bool)> = vec![
            (Some(100), true),
            (Some(140), true),
            (None, true),
            (Some(0), true),
            (None, false),
            (Some(90), true),
            (None, false),
            (Some(0), false),
        ];
        insert_raw_rows(&root, &rows, base);
        let now = base + rows.len() as i64;

        let expected = reference_metrics(&rows);
        assert_eq!(expected.sample_count, 8);
        assert!((expected.success_rate - 0.375).abs() < 1e-9);
        assert_eq!(expected.last_delay_ms, Some(90));
        assert_eq!(expected.p95_delay_ms, Some(140));
        assert_eq!(expected.jitter_ms, Some(25));
        assert_eq!(expected.consecutive_failures, 2);

        let mut accumulator = SampleAccumulator::default();
        for (index, (delay, ok)) in rows.iter().enumerate() {
            accumulator.push(*delay, *ok, base + index as i64);
        }
        assert_eq!(accumulator.last_ok_at, Some(base + 5));
        assert_eq!(accumulator.finish(), expected);

        let summaries = summarize(&root, 24, now).unwrap();
        let summary = summaries.iter().find(|item| item.node == "A").unwrap();
        assert_eq!(summary.sample_count, expected.sample_count);
        assert_eq!(summary.success_rate, expected.success_rate);
        assert_eq!(summary.last_delay_ms, expected.last_delay_ms);
        assert_eq!(summary.p95_delay_ms, expected.p95_delay_ms);
        assert_eq!(summary.jitter_ms, expected.jitter_ms);
        assert_eq!(summary.consecutive_failures, expected.consecutive_failures);
        assert_eq!(summary.last_ok_at, Some(base + 5));

        let report = report(&root, Some(24), now).unwrap();
        let node = report.nodes.iter().find(|item| item.node == "A").unwrap();
        assert_eq!(node.sample_count, expected.sample_count);
        assert_eq!(node.success_rate, expected.success_rate);
        assert_eq!(node.last_delay_ms, expected.last_delay_ms);
        assert_eq!(node.p95_delay_ms, expected.p95_delay_ms);
        assert_eq!(node.jitter_ms, expected.jitter_ms);
        assert_eq!(node.consecutive_failures, expected.consecutive_failures);
        assert_eq!(node.last_ok_at, Some(base + 5));

        let from_rows = summarize_from_rows(
            &rows
                .iter()
                .map(|(delay, ok)| ("G".to_string(), "A".to_string(), *delay, *ok))
                .collect::<Vec<_>>(),
        );
        let from_rows = from_rows.iter().find(|item| item.node == "A").unwrap();
        assert_eq!(from_rows.sample_count, expected.sample_count);
        assert_eq!(from_rows.success_rate, expected.success_rate);
        assert_eq!(from_rows.last_delay_ms, expected.last_delay_ms);
        assert_eq!(from_rows.p95_delay_ms, expected.p95_delay_ms);
        assert_eq!(from_rows.jitter_ms, expected.jitter_ms);
        assert_eq!(
            from_rows.consecutive_failures,
            expected.consecutive_failures
        );
    }

    #[test]
    fn last_delay_tracks_most_recent_ok_row_with_a_delay() {
        let samples = vec![
            (Some(100), true),
            (Some(0), true),
            (Some(400), false),
            (None, false),
        ];
        let mut accumulator = SampleAccumulator::default();
        for (index, (delay, ok)) in samples.iter().enumerate() {
            accumulator.push(*delay, *ok, index as i64);
        }
        assert_eq!(accumulator.last_ok_at, Some(0));
        let metrics = accumulator.finish();
        assert_eq!(metrics.last_delay_ms, None);
        assert_eq!(metrics.p95_delay_ms, Some(100));
        assert_eq!(metrics.consecutive_failures, 3);
        assert_eq!(metrics, reference_metrics(&samples));
    }

    #[test]
    fn streaming_accumulator_matches_reference_for_generated_sequences() {
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..500 {
            let len = (next() % 40) as usize;
            let mut samples: Vec<(Option<u32>, bool)> = Vec::with_capacity(len);
            let mut accumulator = SampleAccumulator::default();
            let mut expected_last_ok_at: Option<i64> = None;
            for index in 0..len {
                let (delay, ok) = match next() % 6 {
                    0 => (None, false),
                    1 => (None, true),
                    2 => (Some(0), true),
                    3 => (Some(0), false),
                    4 => (Some(1 + (next() % 1000) as u32), false),
                    _ => (Some(1 + (next() % 1000) as u32), true),
                };
                samples.push((delay, ok));
                accumulator.push(delay, ok, index as i64);
                if is_success(delay, ok) {
                    expected_last_ok_at = Some(index as i64);
                }
            }
            assert_eq!(accumulator.last_ok_at, expected_last_ok_at);
            assert_eq!(accumulator.finish(), reference_metrics(&samples));
        }
    }

    #[test]
    fn legacy_migration_is_idempotent_across_independent_connections() {
        let root = temp_root();
        let now = 1_000_000_000_000i64;
        {
            let conn = Connection::open(root.join(DB_FILE)).unwrap();
            conn.execute_batch(
                "CREATE TABLE node_health_sample (
                     id INTEGER PRIMARY KEY AUTOINCREMENT,
                     ts INTEGER NOT NULL,
                     group_name TEXT NOT NULL,
                     node_name TEXT NOT NULL,
                     delay_ms INTEGER,
                     ok INTEGER NOT NULL,
                     sample_url TEXT NOT NULL
                 );
                 INSERT INTO node_health_sample
                     (ts, group_name, node_name, delay_ms, ok, sample_url)
                 VALUES
                     (1000000000000, 'manual', 'A', 120, 1, 'u'),
                     (1000000000001, 'Main', 'B', 90, 1, 'u');",
            )
            .unwrap();
        }

        let first = open_db(&root).unwrap();
        assert!(table_has_column(&first, "node_health_sample", "source").unwrap());
        let second = open_db(&root).unwrap();
        assert!(table_has_column(&second, "node_health_sample", "source").unwrap());

        migrate_source_column(&first).unwrap();
        migrate_source_column(&second).unwrap();

        for conn in [&first, &second] {
            let count: i64 = conn
                .query_row("SELECT COUNT(*) FROM node_health_sample", [], |row| {
                    row.get(0)
                })
                .unwrap();
            assert_eq!(count, 2);
            let manual: String = conn
                .query_row(
                    "SELECT source FROM node_health_sample WHERE group_name = 'manual'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(manual, NodeHealthSource::Manual.as_db_str());
            let scheduled: String = conn
                .query_row(
                    "SELECT source FROM node_health_sample WHERE group_name = 'Main'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(scheduled, NodeHealthSource::Scheduled.as_db_str());
        }
        drop(second);
        drop(first);

        let series = series(&root, "A", Some(24), None, now).unwrap();
        assert_eq!(series.total, 1);
        assert_eq!(series.samples[0].source, NodeHealthSource::Manual);
    }

    #[test]
    fn concurrent_legacy_migrations_all_succeed() {
        let root = temp_root();
        {
            let conn = Connection::open(root.join(DB_FILE)).unwrap();
            conn.execute_batch(
                "CREATE TABLE node_health_sample (
                     id INTEGER PRIMARY KEY AUTOINCREMENT,
                     ts INTEGER NOT NULL,
                     group_name TEXT NOT NULL,
                     node_name TEXT NOT NULL,
                     delay_ms INTEGER,
                     ok INTEGER NOT NULL,
                     sample_url TEXT NOT NULL
                 );
                 INSERT INTO node_health_sample
                     (ts, group_name, node_name, delay_ms, ok, sample_url)
                 VALUES (1000000000000, 'manual', 'A', 120, 1, 'u');",
            )
            .unwrap();
        }

        let handles: Vec<_> = (0..4)
            .map(|_| {
                let root = root.clone();
                std::thread::spawn(move || {
                    let conn = open_db(&root).unwrap();
                    assert!(table_has_column(&conn, "node_health_sample", "source").unwrap());
                    drop(conn);
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }

        let conn = open_db(&root).unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM node_health_sample", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 1);
        let source: String = conn
            .query_row(
                "SELECT source FROM node_health_sample WHERE group_name = 'manual'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(source, NodeHealthSource::Manual.as_db_str());
    }

    #[test]
    fn report_streams_large_window_without_retaining_samples() {
        let root = temp_root();
        let base = 1_000_000_000_000i64;
        let ticks = 500i64;
        let node_count = 50usize;
        let groups = ["Alpha", "Beta", "Gamma", "Delta"];
        {
            let mut conn = open_db(&root).unwrap();
            let tx = conn.transaction().unwrap();
            {
                let mut stmt = tx
                    .prepare(
                        "INSERT INTO node_health_sample
                             (ts, group_name, node_name, delay_ms, ok, sample_url, source)
                         VALUES (?1, ?2, ?3, ?4, ?5, 'u', 'scheduled')",
                    )
                    .unwrap();
                for tick in 0..ticks {
                    let group = groups[(tick % groups.len() as i64) as usize];
                    for index in 0..node_count {
                        let delay = if (tick + index as i64) % 4 == 0 {
                            None
                        } else {
                            Some(50 + ((tick + index as i64) % 100) as u32)
                        };
                        stmt.execute(params![
                            base + tick,
                            group,
                            format!("node-{index:02}"),
                            delay.map(i64::from),
                            if delay.is_some() { 1 } else { 0 }
                        ])
                        .unwrap();
                    }
                }
            }
            tx.commit().unwrap();
        }

        let report = report(&root, Some(168), base + ticks).unwrap();
        assert_eq!(report.nodes.len(), node_count);
        let total: u32 = report.nodes.iter().map(|node| node.sample_count).sum();
        assert_eq!(total, ticks as u32 * node_count as u32);
        for node in &report.nodes {
            assert_eq!(node.sample_count, ticks as u32);
            assert!((node.success_rate - 0.75).abs() < 1e-9);
            assert_eq!(node.groups.len(), groups.len());
            for share in &node.groups {
                assert_eq!(share.sample_count, (ticks as u32) / groups.len() as u32);
            }
        }
    }

    #[test]
    fn summary_computes_success_rate_p95_jitter_and_trailing_failures() {
        let rows = vec![
            ("G".to_string(), "A".to_string(), Some(100), true),
            ("G".to_string(), "A".to_string(), Some(140), true),
            ("G".to_string(), "A".to_string(), None, false),
            ("G".to_string(), "A".to_string(), None, false),
            ("G".to_string(), "B".to_string(), Some(300), true),
        ];
        let summaries = summarize_from_rows(&rows);
        let a = summaries.iter().find(|item| item.node == "A").unwrap();
        assert_eq!(a.sample_count, 4);
        assert!((a.success_rate - 0.5).abs() < 1e-9);
        assert_eq!(a.p95_delay_ms, Some(140));
        assert_eq!(a.jitter_ms, Some(40));
        assert_eq!(a.consecutive_failures, 2);
        assert_eq!(a.last_delay_ms, Some(140));
    }

    #[test]
    fn samples_round_trip_and_prune_old_rows() {
        let root = temp_root();
        let now = 1_000_000_000_000i64;
        record_samples(
            &root,
            "Main",
            &[("A".to_string(), Some(120)), ("B".to_string(), None)],
            "https://example.com",
            now,
            NodeHealthSource::Scheduled,
        )
        .unwrap();
        let first = report(&root, Some(24), now).unwrap();
        assert_eq!(first.nodes.len(), 2);
        let old = now - RETENTION_MS - 1;
        record_samples(
            &root,
            "Main",
            &[("A".to_string(), Some(90))],
            "u",
            old,
            NodeHealthSource::Scheduled,
        )
        .unwrap();
        let second = report(&root, Some(168), now).unwrap();
        let a = second.nodes.iter().find(|item| item.node == "A").unwrap();
        assert_eq!(a.sample_count, 1);
    }

    #[test]
    fn source_round_trips_through_series() {
        let root = temp_root();
        let now = 1_000_000_000_000i64;
        record_samples(
            &root,
            "Main",
            &[("A".to_string(), Some(120))],
            "u",
            now,
            NodeHealthSource::Scheduled,
        )
        .unwrap();
        record_samples(
            &root,
            "Main",
            &[("A".to_string(), Some(130))],
            "u",
            now + 1,
            NodeHealthSource::Group,
        )
        .unwrap();
        record_samples(
            &root,
            "manual",
            &[("A".to_string(), Some(140))],
            "u",
            now + 2,
            NodeHealthSource::Manual,
        )
        .unwrap();
        record_samples(&root, "Main", &[], "u", now + 3, NodeHealthSource::Group).unwrap();

        let series = series(&root, "A", Some(24), None, now + 3).unwrap();
        assert_eq!(series.total, 3);
        assert_eq!(series.samples.len(), 3);
        assert_eq!(
            series
                .samples
                .iter()
                .map(|sample| sample.source)
                .collect::<Vec<_>>(),
            vec![
                NodeHealthSource::Scheduled,
                NodeHealthSource::Group,
                NodeHealthSource::Manual
            ]
        );
        assert_eq!(series.samples[2].group, "manual");
        assert_eq!(series.samples[0].group, "Main");
    }

    #[test]
    fn legacy_db_without_source_column_migrates_manual_rows() {
        let root = temp_root();
        let now = 1_000_000_000_000i64;
        {
            let conn = Connection::open(root.join(DB_FILE)).unwrap();
            conn.execute_batch(
                "CREATE TABLE node_health_sample (
                     id INTEGER PRIMARY KEY AUTOINCREMENT,
                     ts INTEGER NOT NULL,
                     group_name TEXT NOT NULL,
                     node_name TEXT NOT NULL,
                     delay_ms INTEGER,
                     ok INTEGER NOT NULL,
                     sample_url TEXT NOT NULL
                 );
                 CREATE TABLE health_meta (
                     key TEXT PRIMARY KEY NOT NULL,
                     value TEXT NOT NULL
                 );
                 INSERT INTO node_health_sample
                     (ts, group_name, node_name, delay_ms, ok, sample_url)
                 VALUES
                     (1000000000000, 'manual', 'A', 120, 1, 'u'),
                     (1000000000001, 'Main', 'A', 90, 1, 'u');",
            )
            .unwrap();
        }

        let migrated = series(&root, "A", Some(24), None, now).unwrap();
        assert_eq!(migrated.total, 2);
        let manual = migrated
            .samples
            .iter()
            .find(|sample| sample.group == "manual")
            .unwrap();
        assert_eq!(manual.source, NodeHealthSource::Manual);
        let scheduled = migrated
            .samples
            .iter()
            .find(|sample| sample.group == "Main")
            .unwrap();
        assert_eq!(scheduled.source, NodeHealthSource::Scheduled);

        let reopened = open_db(&root).unwrap();
        assert!(table_has_column(&reopened, "node_health_sample", "source").unwrap());
        drop(reopened);

        let again = series(&root, "A", Some(24), None, now).unwrap();
        assert_eq!(again.total, 2);
        assert_eq!(
            again
                .samples
                .iter()
                .find(|sample| sample.group == "manual")
                .unwrap()
                .source,
            NodeHealthSource::Manual
        );
    }

    #[test]
    fn report_merges_node_samples_across_groups() {
        let root = temp_root();
        let now = 1_000_000_000_000i64;
        record_samples(
            &root,
            "Beta",
            &[("A".to_string(), Some(100))],
            "u",
            now,
            NodeHealthSource::Scheduled,
        )
        .unwrap();
        record_samples(
            &root,
            "Alpha",
            &[("A".to_string(), Some(200))],
            "u",
            now + 1,
            NodeHealthSource::Group,
        )
        .unwrap();
        record_samples(
            &root,
            "Alpha",
            &[("A".to_string(), None)],
            "u",
            now + 2,
            NodeHealthSource::Group,
        )
        .unwrap();
        record_samples(
            &root,
            "manual",
            &[("B".to_string(), Some(50))],
            "u",
            now + 3,
            NodeHealthSource::Manual,
        )
        .unwrap();

        let report = report(&root, Some(24), now + 3).unwrap();
        assert_eq!(report.window_hours, 24);
        assert_eq!(report.generated_at, now + 3);
        let a = report.nodes.iter().find(|item| item.node == "A").unwrap();
        assert_eq!(report.nodes.len(), 2);
        assert_eq!(a.sample_count, 3);
        assert!((a.success_rate - (2.0 / 3.0)).abs() < 1e-9);
        assert_eq!(a.last_delay_ms, Some(200));
        assert_eq!(a.p95_delay_ms, Some(200));
        assert_eq!(a.jitter_ms, Some(100));
        assert_eq!(a.last_ok_at, Some(now + 1));
        assert_eq!(a.consecutive_failures, 1);
        assert_eq!(
            a.groups
                .iter()
                .map(|share| share.group.as_str())
                .collect::<Vec<_>>(),
            vec!["Alpha", "Beta"]
        );
        assert_eq!(a.groups[0].sample_count, 2);
        assert!((a.groups[0].success_rate - 0.5).abs() < 1e-9);
        assert_eq!(a.groups[1].sample_count, 1);
        assert!((a.groups[1].success_rate - 1.0).abs() < 1e-9);

        let b = report.nodes.iter().find(|item| item.node == "B").unwrap();
        assert_eq!(b.groups.len(), 1);
        assert_eq!(b.groups[0].group, "manual");
    }

    #[test]
    fn report_orders_nodes_worst_first_and_deterministically() {
        let root = temp_root();
        let now = 1_000_000_000_000i64;
        record_samples(
            &root,
            "Main",
            &[
                ("good".to_string(), Some(80)),
                ("mid-fast".to_string(), Some(100)),
                ("mid-fast".to_string(), None),
                ("mid-slow".to_string(), Some(400)),
                ("mid-slow".to_string(), None),
                ("dead".to_string(), None),
                ("dead".to_string(), None),
            ],
            "u",
            now,
            NodeHealthSource::Scheduled,
        )
        .unwrap();

        let first_report = report(&root, Some(24), now).unwrap();
        let order: Vec<&str> = first_report
            .nodes
            .iter()
            .map(|item| item.node.as_str())
            .collect();
        assert_eq!(order, vec!["dead", "mid-slow", "mid-fast", "good"]);

        let repeated = report(&root, Some(24), now).unwrap();
        assert_eq!(repeated, first_report);
    }

    #[test]
    fn node_sort_places_missing_p95_last_within_equal_success_rate() {
        let node = |name: &str, success_rate: f64, p95_delay_ms: Option<u32>| NodeHealthNode {
            node: name.to_string(),
            sample_count: 2,
            success_rate,
            last_delay_ms: None,
            p95_delay_ms,
            jitter_ms: None,
            last_ok_at: None,
            consecutive_failures: 0,
            groups: Vec::new(),
        };
        let mut nodes = vec![
            node("b", 0.5, None),
            node("a", 0.5, Some(100)),
            node("c", 0.5, Some(300)),
            node("d", 0.5, None),
            node("e", 0.9, Some(10)),
            node("f", 0.1, Some(900)),
        ];
        sort_nodes(&mut nodes);
        let order: Vec<&str> = nodes.iter().map(|item| item.node.as_str()).collect();
        assert_eq!(order, vec!["f", "c", "a", "b", "d", "e"]);
    }

    #[test]
    fn series_filters_window_and_returns_ascending_samples() {
        let root = temp_root();
        let now = 1_000_000_000_000i64;
        let stale = now - 48 * 60 * 60 * 1000;
        record_samples(
            &root,
            "Main",
            &[("A".to_string(), Some(110))],
            "u",
            stale,
            NodeHealthSource::Scheduled,
        )
        .unwrap();
        record_samples(
            &root,
            "Main",
            &[("A".to_string(), Some(120)), ("B".to_string(), Some(10))],
            "u",
            now - 2,
            NodeHealthSource::Scheduled,
        )
        .unwrap();
        record_samples(
            &root,
            "Main",
            &[("A".to_string(), None)],
            "u",
            now,
            NodeHealthSource::Scheduled,
        )
        .unwrap();

        let narrow = series(&root, "A", Some(24), None, now).unwrap();
        assert_eq!(narrow.window_hours, 24);
        assert_eq!(narrow.total, 2);
        assert_eq!(
            narrow
                .samples
                .iter()
                .map(|sample| sample.ts)
                .collect::<Vec<_>>(),
            vec![now - 2, now]
        );
        assert!(narrow
            .samples
            .windows(2)
            .all(|pair| pair[0].ts <= pair[1].ts));
        assert_eq!(narrow.failures.len(), 1);
        assert_eq!(narrow.failures[0].ts, now);

        let wide = series(&root, "A", Some(168), None, now).unwrap();
        assert_eq!(wide.total, 3);
        assert_eq!(wide.samples[0].ts, stale);

        assert_eq!(series(&root, "a", Some(24), None, now).unwrap().total, 0);
        assert_eq!(series(&root, "B", Some(24), None, now).unwrap().total, 1);
    }

    #[test]
    fn series_downsamples_with_uniform_stride_and_keeps_total() {
        let root = temp_root();
        let now = 1_000_000_000_000i64;
        let samples: Vec<(String, Option<u32>)> = (0..300)
            .map(|index| ("A".to_string(), Some(100 + index as u32)))
            .collect();
        record_samples(
            &root,
            "Main",
            &samples,
            "u",
            now,
            NodeHealthSource::Scheduled,
        )
        .unwrap();

        let full = series(&root, "A", Some(24), Some(500), now).unwrap();
        assert_eq!(full.total, 300);
        assert_eq!(full.samples.len(), 300);

        let downsampled = series(&root, "A", Some(24), Some(100), now).unwrap();
        assert_eq!(downsampled.total, 300);
        assert_eq!(downsampled.samples.len(), 100);
        assert_eq!(downsampled.samples[0].delay_ms, Some(100));
        assert_eq!(downsampled.samples[1].delay_ms, Some(103));
        assert_eq!(downsampled.samples[99].delay_ms, Some(397));

        let clamped_low = series(&root, "A", Some(24), Some(0), now).unwrap();
        assert_eq!(clamped_low.total, 300);
        assert_eq!(clamped_low.samples.len(), 50);
        assert_eq!(clamped_low.samples[1].delay_ms, Some(106));
    }

    #[test]
    fn series_clamps_limit_and_window_bounds() {
        let root = temp_root();
        let now = 1_000_000_000_000i64;
        let samples: Vec<(String, Option<u32>)> = (0..2_500)
            .map(|index| ("A".to_string(), Some(100 + index as u32)))
            .collect();
        record_samples(
            &root,
            "Main",
            &samples,
            "u",
            now,
            NodeHealthSource::Scheduled,
        )
        .unwrap();

        let high = series(&root, "A", Some(24), Some(1_000_000), now).unwrap();
        assert_eq!(high.total, 2_500);
        assert_eq!(high.samples.len(), 1_250);

        let default = series(&root, "A", Some(24), None, now).unwrap();
        assert_eq!(default.samples.len(), 500);

        assert_eq!(
            series(&root, "A", Some(0), None, now).unwrap().window_hours,
            1
        );
        assert_eq!(
            series(&root, "A", Some(1_000), None, now)
                .unwrap()
                .window_hours,
            168
        );
    }

    #[test]
    fn series_caps_failures_at_twenty_most_recent_first() {
        let root = temp_root();
        let now = 1_000_000_000_000i64;
        for index in 0..45i64 {
            let delay = if index % 2 == 0 { None } else { Some(100) };
            record_samples(
                &root,
                "Main",
                &[("A".to_string(), delay)],
                "u",
                now - (44 - index) * 1_000,
                NodeHealthSource::Scheduled,
            )
            .unwrap();
        }

        let series = series(&root, "A", Some(24), None, now).unwrap();
        assert_eq!(series.total, 45);
        assert_eq!(series.samples.len(), 45);
        assert_eq!(series.failures.len(), 20);
        assert!(series.failures.iter().all(|sample| !sample.ok));
        assert!(series
            .failures
            .windows(2)
            .all(|pair| pair[0].ts >= pair[1].ts));
        assert_eq!(series.failures[0].ts, now);
        assert_eq!(series.failures[19].ts, now - 38_000);
    }

    #[test]
    fn series_returns_empty_result_for_blank_node() {
        let root = temp_root();
        let now = 1_000_000_000_000i64;
        record_samples(
            &root,
            "Main",
            &[("A".to_string(), Some(120))],
            "u",
            now,
            NodeHealthSource::Scheduled,
        )
        .unwrap();

        let blank = series(&root, "", Some(24), None, now).unwrap();
        assert_eq!(blank.node, "");
        assert_eq!(blank.window_hours, 24);
        assert_eq!(blank.total, 0);
        assert!(blank.samples.is_empty());
        assert!(blank.failures.is_empty());
    }

    #[test]
    fn failover_requires_failures_cooldown_and_healthy_candidate() {
        let summaries = vec![
            NodeHealthSummary {
                node: "A".to_string(),
                group: "G".to_string(),
                sample_count: 4,
                success_rate: 0.25,
                last_delay_ms: None,
                p95_delay_ms: None,
                jitter_ms: None,
                last_ok_at: None,
                consecutive_failures: 2,
            },
            NodeHealthSummary {
                node: "B".to_string(),
                group: "G".to_string(),
                sample_count: 4,
                success_rate: 1.0,
                last_delay_ms: Some(120),
                p95_delay_ms: Some(150),
                jitter_ms: Some(10),
                last_ok_at: None,
                consecutive_failures: 0,
            },
        ];
        let members = vec!["A".to_string(), "B".to_string()];
        assert_eq!(
            decide_failover("A", &members, &summaries, 0, 10_000_000),
            Some("B".to_string())
        );
        assert_eq!(
            decide_failover(
                "A",
                &members,
                &summaries,
                10_000_000,
                10_000_000 + FAILOVER_COOLDOWN_MS - 1
            ),
            None
        );
        assert_eq!(
            decide_failover("B", &members, &summaries, 0, 10_000_000),
            None
        );
    }

    #[test]
    fn failover_ignores_candidates_outside_group_and_missing_current() {
        let summaries = vec![
            NodeHealthSummary {
                node: "A".to_string(),
                group: "G".to_string(),
                sample_count: 4,
                success_rate: 0.25,
                last_delay_ms: None,
                p95_delay_ms: None,
                jitter_ms: None,
                last_ok_at: None,
                consecutive_failures: 2,
            },
            NodeHealthSummary {
                node: "B".to_string(),
                group: "G".to_string(),
                sample_count: 4,
                success_rate: 0.9,
                last_delay_ms: Some(200),
                p95_delay_ms: Some(220),
                jitter_ms: Some(10),
                last_ok_at: None,
                consecutive_failures: 0,
            },
            NodeHealthSummary {
                node: "C".to_string(),
                group: "G".to_string(),
                sample_count: 4,
                success_rate: 1.0,
                last_delay_ms: Some(50),
                p95_delay_ms: Some(60),
                jitter_ms: Some(5),
                last_ok_at: None,
                consecutive_failures: 0,
            },
        ];
        let members = vec!["A".to_string(), "B".to_string()];
        assert_eq!(
            decide_failover("A", &members, &summaries, 0, 10_000_000),
            Some("B".to_string())
        );
        assert_eq!(
            decide_failover("X", &members, &summaries, 0, 10_000_000),
            None
        );
    }
}
