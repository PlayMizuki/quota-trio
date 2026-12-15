use crate::quota::{classify_windows, find_windows, QuotaSnapshot, QuotaWindow};
use chrono::DateTime;
use std::{
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

fn collect_rollouts(dir: &Path, output: &mut Vec<PathBuf>) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                collect_rollouts(&path, output);
            } else if entry.file_type().is_ok_and(|t| t.is_file())
                && path
                    .file_name()
                    .and_then(|v| v.to_str())
                    .is_some_and(|v| v.starts_with("rollout-") && v.ends_with(".jsonl"))
            {
                output.push(path);
            }
        }
    }
}

fn read_tail(path: &Path, max_bytes: u64) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let start = len.saturating_sub(max_bytes);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if start > 0 {
        text = text
            .split_once('\n')
            .map(|(_, rest)| rest.to_owned())
            .unwrap_or_default();
    }
    Some(text)
}

pub fn scan_sessions(dir: &Path, now_ms: i64) -> Option<QuotaSnapshot> {
    let mut files = Vec::new();
    collect_rollouts(dir, &mut files);
    files.sort_by_key(|path| fs::metadata(path).and_then(|m| m.modified()).ok());
    for path in files.iter().rev().take(20) {
        let Some(text) = read_tail(path, 2 * 1024 * 1024) else {
            continue;
        };
        let mut windows = Vec::new();
        let mut oldest_selected = now_ms;
        let mut has_five = false;
        let mut has_week = false;
        let mut generic_long: Option<(QuotaWindow, i64)> = None;
        for line in text.lines().rev() {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(line) {
                let Some(observed) = value
                    .get("timestamp")
                    .and_then(|value| value.as_str())
                    .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
                    .map(|value| value.timestamp_millis())
                else {
                    continue;
                };
                // A recently modified rollout can still contain hours-old quota events.
                // Never elevate such an event to a current reading.
                if !(0..=300_000).contains(&(now_ms - observed)) {
                    continue;
                }
                let mut line_windows = Vec::new();
                find_windows(&value, &mut line_windows);
                for window in line_windows {
                    match window.window_duration_mins {
                        Some(295..=305) if !has_five => {
                            has_five = true;
                            oldest_selected = oldest_selected.min(observed);
                            windows.push(window);
                        }
                        Some(10070..=10090) if !has_week => {
                            has_week = true;
                            oldest_selected = oldest_selected.min(observed);
                            windows.push(window);
                        }
                        Some(306..) if generic_long.is_none() => {
                            generic_long = Some((window, observed))
                        }
                        _ => {}
                    }
                }
                if has_five && has_week {
                    break;
                }
            }
        }
        if !has_week {
            if let Some((window, observed)) = generic_long {
                oldest_selected = oldest_selected.min(observed);
                windows.push(window);
            }
        }
        if let Some(mut snapshot) = classify_windows(windows, "session", now_ms) {
            snapshot.observed_at_ms = Some(oldest_selected);
            snapshot.source_file = Some(path.to_string_lossy().into_owned());
            return Some(snapshot);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn test_dir(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("codex-quota-{name}-{}-{nonce}", std::process::id()))
    }
    #[test]
    fn missing_directory_is_safe() {
        assert!(scan_sessions(&test_dir("missing"), 7).is_none());
    }
    #[test]
    fn valid_rollout_is_found_recursively() {
        let root = test_dir("valid");
        let nested = root.join("2026").join("09");
        fs::create_dir_all(&nested).unwrap();
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let timestamp = chrono::DateTime::from_timestamp_millis(now_ms)
            .unwrap()
            .to_rfc3339();
        fs::write(nested.join("rollout-test.jsonl"), format!("not-json\n{{\"timestamp\":\"{timestamp}\",\"rate_limits\":{{\"primary\":{{\"used_percent\":20,\"window_minutes\":300}}}}}}\n")).unwrap();
        let result = scan_sessions(&root, now_ms).unwrap();
        assert_eq!(result.source, "session");
        assert_eq!(result.five_hour.unwrap().remaining_percent, Some(80.0));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn newest_quota_event_wins_and_old_event_is_rejected() {
        let root = test_dir("newest");
        fs::create_dir_all(&root).unwrap();
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let old = chrono::DateTime::from_timestamp_millis(now_ms - 3_600_000)
            .unwrap()
            .to_rfc3339();
        let earlier = chrono::DateTime::from_timestamp_millis(now_ms - 20_000)
            .unwrap()
            .to_rfc3339();
        let latest = chrono::DateTime::from_timestamp_millis(now_ms - 1_000)
            .unwrap()
            .to_rfc3339();
        let lines = format!(
            "{{\"timestamp\":\"{old}\",\"rate_limits\":{{\"primary\":{{\"used_percent\":37,\"window_minutes\":300}}}}}}\n\
             {{\"timestamp\":\"{earlier}\",\"rate_limits\":{{\"primary\":{{\"used_percent\":35,\"window_minutes\":300}}}}}}\n\
             {{\"timestamp\":\"{latest}\",\"rate_limits\":{{\"primary\":{{\"used_percent\":65,\"window_minutes\":300}},\"secondary\":{{\"used_percent\":68,\"window_minutes\":10080}}}}}}\n"
        );
        fs::write(root.join("rollout-test.jsonl"), lines).unwrap();
        let result = scan_sessions(&root, now_ms).unwrap();
        assert_eq!(result.five_hour.unwrap().remaining_percent, Some(35.0));
        assert_eq!(result.long_window.unwrap().remaining_percent, Some(32.0));
        assert_eq!(result.observed_at_ms, Some(now_ms - 1_000));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn old_quota_event_in_recent_file_is_not_current() {
        let root = test_dir("stale");
        fs::create_dir_all(&root).unwrap();
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let old = chrono::DateTime::from_timestamp_millis(now_ms - 3_600_000)
            .unwrap()
            .to_rfc3339();
        fs::write(root.join("rollout-test.jsonl"), format!(
            "{{\"timestamp\":\"{old}\",\"rate_limits\":{{\"primary\":{{\"used_percent\":37,\"window_minutes\":300}}}}}}\n"
        )).unwrap();
        assert!(scan_sessions(&root, now_ms).is_none());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn timestamp_missing_cannot_be_promoted_by_recent_file_mtime() {
        let root = test_dir("undated");
        fs::create_dir_all(&root).unwrap();
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        fs::write(
            root.join("rollout-test.jsonl"),
            "{\"rate_limits\":{\"primary\":{\"used_percent\":37,\"window_minutes\":300}}}\n",
        )
        .unwrap();
        assert!(scan_sessions(&root, now_ms).is_none());
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn unrelated_files_are_ignored() {
        let root = test_dir("ignored");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            root.join("notes.jsonl"),
            "{\"used_percent\":20,\"window_minutes\":300}",
        )
        .unwrap();
        assert!(scan_sessions(&root, 7).is_none());
        fs::remove_dir_all(root).unwrap();
    }
}
