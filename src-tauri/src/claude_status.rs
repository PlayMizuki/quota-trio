//! Claude Code owns sign-in. Its optional status line sends quota windows
//! on stdin. The adapter only persists the numeric projection below.
use crate::{claude_quota, now_ms, quota::QuotaSnapshot, storage};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::Path;

pub const STATUS_FILE: &str = "claude-status.json";

#[derive(Deserialize)]
struct Input {
    rate_limits: Option<Limits>,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct Limit {
    used_percentage: f64,
    resets_at: i64,
}

#[derive(Serialize, Deserialize, Debug, PartialEq)]
struct Limits {
    five_hour: Option<Limit>,
    seven_day: Option<Limit>,
}

#[derive(Serialize, Deserialize)]
struct Record {
    observed_at_ms: i64,
    limits: Limits,
}

fn valid(window: &Option<Limit>, now: i64, hours: i64) -> bool {
    window.as_ref().is_some_and(|w| {
        let until = w.resets_at.saturating_mul(1000).saturating_sub(now);
        (0.0..=100.0).contains(&w.used_percentage)
            && (1..=hours * 3_600_000 + 60_000).contains(&until)
    })
}

impl Limits {
    fn active(mut self, now: i64) -> Option<Limits> {
        if !valid(&self.five_hour, now, 5) {
            self.five_hour = None;
        }
        if !valid(&self.seven_day, now, 168) {
            self.seven_day = None;
        }
        (self.five_hour.is_some() || self.seven_day.is_some()).then_some(self)
    }
    fn label(&self) -> String {
        let mut items = vec!["Claude".to_owned()];
        for (label, b) in [("5h", &self.five_hour), ("7d", &self.seven_day)] {
            if let Some(window) = b {
                items.push(format!(
                    "{} {:.0}% left",
                    label,
                    100.0 - window.used_percentage
                ));
            }
        }
        items.join("  ")
    }
}

fn read_record(file: &Path) -> Option<Record> {
    let m = file.symlink_metadata().ok()?;
    if !m.is_file() || m.len() > 4096 {
        return None;
    }
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

fn ingest(input: impl Read, file: &Path, now: i64) -> Option<String> {
    let input: Input = serde_json::from_reader(input.take(512 * 1024)).ok()?;
    let limits = input.rate_limits?.active(now)?;
    let label = limits.label();
    if let Some(prev) = read_record(file) {
        if prev.limits == limits && (0..60_000).contains(&now.saturating_sub(prev.observed_at_ms)) {
            return Some(label);
        }
    }
    let bytes = serde_json::to_vec(&Record {
        observed_at_ms: now,
        limits,
    })
    .ok()?;
    storage::atomic_write(file, &bytes).ok()?;
    Some(label)
}

pub fn statusline() {
    // A session without a reply yet has no rate limits. Keep the last reading's
    // real timestamp instead of treating that as a new, empty quota.
    let path = storage::root().join(STATUS_FILE);
    let line = ingest(std::io::stdin().lock(), &path, now_ms()).unwrap_or_else(|| "Claude".into());
    let _ = writeln!(std::io::stdout().lock(), "{line}");
}

pub fn read(file: &Path, now: i64) -> Option<QuotaSnapshot> {
    let record = read_record(file)?;
    if !(-60_000..=604_800_000).contains(&now.saturating_sub(record.observed_at_ms)) {
        return None;
    }
    let active = record.limits.active(now)?;
    let mut snap = claude_quota::parse_usage_response(
        &serde_json::to_value(active).ok()?,
        record.observed_at_ms,
    )?;
    snap.source = "statusline".into();
    Some(snap)
}

#[tauri::command]
pub fn claude_settings_example() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let path = exe.to_str()?.replace('\\', "/");
    if path
        .chars()
        .any(|c| c.is_control() || matches!(c, '$' | '"' | '`' | '%' | '!' | '&'))
    {
        return None;
    }
    let command = format!(r#""{path}" --claude-statusline"#);
    serde_json::to_string_pretty(
        &serde_json::json!({"statusLine":{"type":"command","command":command}}),
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn target(test: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "trio-status-{}-{}-{}.json",
            test,
            std::process::id(),
            now_ms()
        ))
    }
    #[test]
    fn only_numeric_windows_reach_disk() {
        let path = target("filter");
        let raw = r#"{"session_id":"private","cwd":"sensitive","rate_limits":{"five_hour":{"used_percentage":35.5,"resets_at":3200,"other":"not-allowed"},"seven_day":{"used_percentage":12,"resets_at":600000},"spend_limit":{"used_usd":45}}}"#;
        let label = ingest(raw.as_bytes(), &path, 1_000_000).unwrap();
        assert!(label.contains("7d 88% left"));
        let saved = std::fs::read_to_string(&path).unwrap();
        for word in [
            "private",
            "cwd",
            "other",
            "spend_limit",
            "not-allowed",
            "sensitive",
            "session",
        ] {
            assert!(!saved.contains(word));
        }
        let s = read(&path, 1_001_000).unwrap();
        assert_eq!(s.source, "statusline");
        assert_eq!(s.observed_at_ms, Some(1_000_000));
        assert_eq!(s.five_hour.unwrap().remaining_percent, Some(64.5));
        assert_eq!(s.long_window.unwrap().remaining_percent, Some(88.0));
        assert!(ingest("{}".as_bytes(), &path, 1_002_000).is_none());
        assert!(ingest(raw.as_bytes(), &path, 1_003_000).is_some());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), saved);
        assert!(read(&path, 3_201_000).unwrap().five_hour.is_none());
        assert!(read(&path, 600_001_000).is_none());
        std::fs::remove_file(path).unwrap()
    }
    #[test]
    fn rejects_impossible_or_missing_windows() {
        let path = target("invalid");
        for raw in [
            r#"{}"#,
            r#"{"rate_limits":{}}"#,
            r#"{"rate_limits":{"five_hour":{"used_percentage":-5,"resets_at":4000}}}"#,
            r#"{"rate_limits":{"five_hour":{"used_percentage":12,"resets_at":90000000}}}"#,
            "not json",
        ] {
            assert!(ingest(raw.as_bytes(), &path, 1_000_000).is_none());
        }
        assert!(!path.exists());
    }
}
