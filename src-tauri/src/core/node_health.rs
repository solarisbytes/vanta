use crate::core::controller;
use crate::core::manager::CoreManager;
use crate::core::models::{NodeHealthReport, NodeHealthSummary};
use crate::t;
use chrono::Utc;
use rusqlite::{params, Connection};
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

fn open_db(root: &Path) -> Result<Connection, String> {
    let conn = Connection::open(root.join(DB_FILE))
        .map_err(|e| t!("core.nodeHealth.openDbFailed", e = e))?;
    conn.busy_timeout(Duration::from_secs(2))
        .map_err(|e| t!("core.nodeHealth.openDbFailed", e = e))?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         CREATE TABLE IF NOT EXISTS node_health_sample (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             ts INTEGER NOT NULL,
             group_name TEXT NOT NULL,
             node_name TEXT NOT NULL,
             delay_ms INTEGER,
             ok INTEGER NOT NULL,
             sample_url TEXT NOT NULL
         );
         CREATE INDEX IF NOT EXISTS idx_health_node_ts
             ON node_health_sample(node_name, ts);
         CREATE TABLE IF NOT EXISTS health_meta (
             key TEXT PRIMARY KEY NOT NULL,
             value TEXT NOT NULL
         );",
    )
    .map_err(|e| t!("core.nodeHealth.initDbFailed", e = e))?;
    Ok(conn)
}

pub fn record_samples(
    root: &Path,
    group: &str,
    samples: &[(String, Option<u32>)],
    sample_url: &str,
    now: i64,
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
            "INSERT INTO node_health_sample (ts, group_name, node_name, delay_ms, ok, sample_url)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                now,
                group,
                node,
                delay.map(|value| value as i64),
                if ok { 1 } else { 0 },
                sample_url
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

fn build_summary(
    group: String,
    node: String,
    samples: &[(Option<u32>, bool)],
    last_ok_at: Option<i64>,
) -> NodeHealthSummary {
    let sample_count = samples.len() as u32;
    let successes = samples
        .iter()
        .filter(|(delay, ok)| *ok && delay.is_some_and(|value| value > 0))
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
    let p95_delay_ms = percentile(&valid_delays, 0.95);
    let jitter_ms = jitter(&valid_delays);
    let mut consecutive_failures = 0u32;
    for (delay, ok) in samples.iter().rev() {
        if *ok && delay.is_some_and(|value| value > 0) {
            break;
        }
        consecutive_failures = consecutive_failures.saturating_add(1);
    }
    NodeHealthSummary {
        node,
        group,
        sample_count,
        success_rate: if sample_count == 0 {
            0.0
        } else {
            successes as f64 / sample_count as f64
        },
        last_delay_ms,
        p95_delay_ms,
        jitter_ms,
        last_ok_at,
        consecutive_failures,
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
    let mut grouped: BTreeMap<(String, String), Vec<(Option<u32>, bool)>> = BTreeMap::new();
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

pub fn summarize(
    root: &Path,
    window_hours: u32,
    now: i64,
) -> Result<Vec<NodeHealthSummary>, String> {
    let conn = open_db(root)?;
    let since = now.saturating_sub(i64::from(window_hours.max(1)) * 60 * 60 * 1000);
    let mut stmt = conn
        .prepare(
            "SELECT group_name, node_name, delay_ms, ok, ts FROM node_health_sample
             WHERE ts >= ?1 ORDER BY ts ASC, id ASC",
        )
        .map_err(|e| t!("core.nodeHealth.queryFailed", e = e))?;
    let rows: Vec<(String, String, Option<u32>, bool, i64)> = stmt
        .query_map(params![since], |row| {
            let delay: Option<i64> = row.get(2)?;
            Ok((
                row.get(0)?,
                row.get(1)?,
                delay.and_then(|value| u32::try_from(value).ok()),
                row.get::<_, i64>(3)? != 0,
                row.get(4)?,
            ))
        })
        .map_err(|e| t!("core.nodeHealth.queryFailed", e = e))?
        .filter_map(Result::ok)
        .collect();
    let mut grouped: BTreeMap<(String, String), Vec<(Option<u32>, bool)>> = BTreeMap::new();
    let mut last_ok: BTreeMap<(String, String), i64> = BTreeMap::new();
    for (group, node, delay, ok, ts) in &rows {
        let key = (group.clone(), node.clone());
        grouped.entry(key.clone()).or_default().push((*delay, *ok));
        if *ok && delay.is_some_and(|value| value > 0) {
            last_ok.insert(key, *ts);
        }
    }
    let mut summaries: Vec<NodeHealthSummary> = grouped
        .into_iter()
        .map(|((group, node), samples)| {
            let key = (group.clone(), node.clone());
            build_summary(group, node, &samples, last_ok.get(&key).copied())
        })
        .collect();
    sort_summaries(&mut summaries);
    Ok(summaries)
}

pub fn report(
    root: &Path,
    window_hours: Option<u32>,
    now: i64,
) -> Result<NodeHealthReport, String> {
    let window = window_hours.unwrap_or(DEFAULT_WINDOW_HOURS).clamp(1, 168);
    let nodes = summarize(root, window, now)?;
    Ok(NodeHealthReport {
        generated_at: now,
        window_hours: window,
        nodes,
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
        if let Err(err) = record_samples(&core.paths.root, &group.name, &samples, &probe_url, now) {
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
        )
        .unwrap();
        let first = report(&root, Some(24), now).unwrap();
        assert_eq!(first.nodes.len(), 2);
        let old = now - RETENTION_MS - 1;
        record_samples(&root, "Main", &[("A".to_string(), Some(90))], "u", old).unwrap();
        let second = report(&root, Some(168), now).unwrap();
        let a = second.nodes.iter().find(|item| item.node == "A").unwrap();
        assert_eq!(a.sample_count, 1);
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
