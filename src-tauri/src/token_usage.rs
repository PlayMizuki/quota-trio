//! Token totals per model / reasoning effort for the current quota window,
//! read from local CLI logs. Shared by Claude Quota and Codex Quota; each app
//! uses one of the two log formats below.
use chrono::DateTime;
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct UsageRecord {
    pub ts_ms: i64,
    pub id: Option<String>,
    pub model: String,
    pub effort: String,
    /// Input that was neither read from nor written to the prompt cache.
    pub input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    /// Includes reasoning/thinking tokens.
    pub output: u64,
    pub reasoning: u64,
    /// Derived from cumulative counters; used only when a log has no per-request records.
    pub fallback: bool,
}

impl UsageRecord {
    pub fn total(&self) -> u64 {
        self.input + self.cache_read + self.cache_write + self.output
    }
}

#[derive(Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq)]
pub struct UsageRow {
    pub model: String,
    pub effort: String,
    pub requests: u64,
    pub input: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub output: u64,
    pub reasoning: u64,
    pub total: u64,
}

impl UsageRow {
    fn add(&mut self, record: &UsageRecord) {
        self.requests += 1;
        self.input += record.input;
        self.cache_read += record.cache_read;
        self.cache_write += record.cache_write;
        self.output += record.output;
        self.reasoning += record.reasoning;
        self.total += record.total();
    }
}

#[derive(Serialize, serde::Deserialize, Clone, Debug, Default)]
pub struct UsageReport {
    pub kind: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub used_percent: Option<f64>,
    pub rows: Vec<UsageRow>,
    pub total: UsageRow,
    pub files_scanned: usize,
    pub partial: bool,
    pub rolling: bool,
}

pub trait LogFormat: Default + Send {
    fn is_log(file_name: &str) -> bool;
    fn parse_line(&mut self, line: &str, out: &mut Vec<UsageRecord>);
    /// True once the log has proven it carries exact per-request records.
    fn has_exact_records(&self) -> bool {
        true
    }
}

fn timestamp_ms(value: &Value) -> Option<i64> {
    value
        .get("timestamp")
        .and_then(Value::as_str)
        .and_then(|text| DateTime::parse_from_rfc3339(text).ok())
        .map(|value| value.timestamp_millis())
}

fn count(value: &Value, name: &str) -> u64 {
    value.get(name).and_then(Value::as_u64).unwrap_or(0)
}

/// Claude Code transcripts: `~/.claude/projects/**/*.jsonl`.
#[derive(Default)]
#[cfg_attr(not(test), allow(dead_code))]
pub struct ClaudeLog;

impl LogFormat for ClaudeLog {
    fn is_log(file_name: &str) -> bool {
        file_name.ends_with(".jsonl")
    }

    fn parse_line(&mut self, line: &str, out: &mut Vec<UsageRecord>) {
        if !line.contains("\"usage\"") || !line.contains("\"assistant\"") {
            return;
        }
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            return;
        };
        if value.get("type").and_then(Value::as_str) != Some("assistant") {
            return;
        }
        let Some(message) = value.get("message") else {
            return;
        };
        let model = message
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or_default();
        // Skip synthetic messages and sessions routed to other providers.
        if !model.starts_with("claude") {
            return;
        }
        let (Some(usage), Some(ts_ms)) = (message.get("usage"), timestamp_ms(&value)) else {
            return;
        };
        let id = message.get("id").and_then(Value::as_str).map(|id| {
            let request = value
                .get("requestId")
                .and_then(Value::as_str)
                .unwrap_or_default();
            format!("{id}:{request}")
        });
        out.push(UsageRecord {
            ts_ms,
            id,
            model: model.to_owned(),
            effort: value
                .get("effort")
                .and_then(Value::as_str)
                .unwrap_or("default")
                .to_owned(),
            input: count(usage, "input_tokens"),
            cache_read: count(usage, "cache_read_input_tokens"),
            cache_write: count(usage, "cache_creation_input_tokens"),
            output: count(usage, "output_tokens"),
            reasoning: usage
                .get("output_tokens_details")
                .map(|details| count(details, "thinking_tokens"))
                .unwrap_or(0),
            fallback: false,
        });
    }
}

/// Codex rollouts: `~/.codex/sessions/**/rollout-*.jsonl`.
#[cfg_attr(not(test), allow(dead_code))]
pub struct CodexLog {
    provider_ok: bool,
    turns: HashMap<String, (String, String)>,
    current: (String, String),
    exact: bool,
    last_total: u64,
}

impl Default for CodexLog {
    fn default() -> Self {
        Self {
            provider_ok: true,
            turns: HashMap::new(),
            current: ("unknown".into(), "default".into()),
            exact: false,
            last_total: 0,
        }
    }
}

#[cfg_attr(not(test), allow(dead_code))]
impl CodexLog {
    fn record(
        &self,
        usage: &Value,
        ts_ms: i64,
        id: Option<String>,
        context: (String, String),
        fallback: bool,
    ) -> UsageRecord {
        let input = count(usage, "input_tokens");
        let cached = count(usage, "cached_input_tokens");
        UsageRecord {
            ts_ms,
            id,
            model: context.0,
            effort: context.1,
            // OpenAI reports cached tokens as part of input_tokens.
            input: input.saturating_sub(cached),
            cache_read: cached,
            cache_write: count(usage, "cache_write_input_tokens"),
            output: count(usage, "output_tokens"),
            reasoning: count(usage, "reasoning_output_tokens"),
            fallback,
        }
    }
}

impl LogFormat for CodexLog {
    fn is_log(file_name: &str) -> bool {
        file_name.starts_with("rollout-") && file_name.ends_with(".jsonl")
    }

    fn has_exact_records(&self) -> bool {
        self.exact
    }

    fn parse_line(&mut self, line: &str, out: &mut Vec<UsageRecord>) {
        let kind = if line.contains("\"token_usage_record\"") {
            "record"
        } else if line.contains("\"turn_context\"") {
            "turn"
        } else if line.contains("\"token_count\"") {
            "count"
        } else if line.contains("\"session_meta\"") {
            "meta"
        } else {
            return;
        };
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            return;
        };
        let entry_type = value
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let Some(payload) = value.get("payload") else {
            return;
        };
        match (kind, entry_type) {
            ("meta", "session_meta") => {
                // Sessions routed to another provider do not use the Codex quota.
                self.provider_ok = payload
                    .get("model_provider")
                    .and_then(Value::as_str)
                    .is_none_or(|provider| provider == "openai");
            }
            ("turn", "turn_context") => {
                let model = payload
                    .get("model")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
                    .to_owned();
                let effort = payload
                    .get("effort")
                    .and_then(Value::as_str)
                    .or_else(|| {
                        payload
                            .pointer("/collaboration_mode/settings/reasoning_effort")
                            .and_then(Value::as_str)
                    })
                    .unwrap_or("default")
                    .to_owned();
                if let Some(turn) = payload.get("turn_id").and_then(Value::as_str) {
                    self.turns
                        .insert(turn.to_owned(), (model.clone(), effort.clone()));
                }
                self.current = (model, effort);
            }
            ("record", "token_usage_record") => {
                self.exact = true;
                let (Some(usage), Some(ts_ms)) = (payload.get("usage"), timestamp_ms(&value))
                else {
                    return;
                };
                if !self.provider_ok {
                    return;
                }
                let context = payload
                    .get("turn_id")
                    .and_then(Value::as_str)
                    .and_then(|turn| self.turns.get(turn).cloned())
                    .unwrap_or_else(|| self.current.clone());
                let id = payload
                    .get("response_id")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                out.push(self.record(usage, ts_ms, id, context, false));
            }
            ("count", "event_msg") => {
                if self.exact || !self.provider_ok {
                    return;
                }
                let Some(info) = payload.get("info").filter(|v| v.is_object()) else {
                    return;
                };
                let total = info
                    .pointer("/total_token_usage/total_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                // token_count repeats unchanged totals; only count real growth.
                if total <= self.last_total {
                    return;
                }
                self.last_total = total;
                let (Some(usage), Some(ts_ms)) =
                    (info.get("last_token_usage"), timestamp_ms(&value))
                else {
                    return;
                };
                out.push(self.record(usage, ts_ms, None, self.current.clone(), true));
            }
            _ => {}
        }
    }
}

struct FileCache<F> {
    len: u64,
    offset: u64,
    partial: bool,
    state: F,
    records: Vec<UsageRecord>,
}

/// Parses each log once and then only the bytes appended since the last scan.
pub struct UsageScanner<F: LogFormat> {
    files: HashMap<PathBuf, FileCache<F>>,
}

impl<F: LogFormat> Default for UsageScanner<F> {
    fn default() -> Self {
        Self {
            files: HashMap::new(),
        }
    }
}

fn collect_logs<F: LogFormat>(dir: &Path, since: SystemTime, output: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            collect_logs::<F>(&path, since, output);
        } else if entry.file_type().is_ok_and(|t| t.is_file())
            && path
                .file_name()
                .and_then(|v| v.to_str())
                .is_some_and(F::is_log)
            && entry
                .metadata()
                .and_then(|m| m.modified())
                .is_ok_and(|modified| modified >= since)
        {
            output.push(path);
        }
    }
}

const MAX_LINE: u64 = 8 * 1024 * 1024;
fn update_file<F: LogFormat>(path: &Path, cache: &mut FileCache<F>) -> std::io::Result<()> {
    let len = fs::metadata(path)?.len();
    if len < cache.len {
        // Rewritten or truncated: start over.
        *cache = FileCache {
            len: 0,
            offset: 0,
            partial: false,
            state: F::default(),
            records: Vec::new(),
        };
    }
    if len == cache.offset {
        cache.len = len;
        return Ok(());
    }
    let mut file = fs::File::open(path)?;
    file.seek(SeekFrom::Start(cache.offset))?;
    let mut reader = BufReader::with_capacity(1 << 20, file);
    let mut line = Vec::new();
    loop {
        line.clear();
        let read = (&mut reader).take(MAX_LINE).read_until(b'\n', &mut line)?;
        if read as u64 == MAX_LINE && line.last() != Some(&b'\n') {
            // Huge attachments are not needed for a token count. Consume the
            // rest without allocating it, then resume on a record boundary.
            cache.partial = true;
            let skipped = reader.skip_until(b'\n')?;
            if skipped == 0 {
                break;
            }
            cache.offset += read as u64 + skipped as u64;
            continue;
        }
        // Stop at a partial last line; it is read again once complete.
        if read == 0 || line.last() != Some(&b'\n') {
            break;
        }
        cache.offset += read as u64;
        if let Ok(text) = std::str::from_utf8(&line) {
            cache.state.parse_line(text, &mut cache.records);
        } else {
            cache.partial = true;
        }
    }
    cache.len = len;
    Ok(())
}

impl<F: LogFormat> UsageScanner<F> {
    pub fn report(
        &mut self,
        root: &Path,
        kind: &str,
        start_ms: i64,
        end_ms: i64,
        used_percent: Option<f64>,
    ) -> UsageReport {
        let since = UNIX_EPOCH + std::time::Duration::from_millis(start_ms.max(0) as u64);
        let mut paths = Vec::new();
        collect_logs::<F>(root, since, &mut paths);
        let wanted: HashSet<&PathBuf> = paths.iter().collect();
        self.files.retain(|path, _| wanted.contains(path));
        // Streamed and resumed transcripts repeat a message; keep its largest copy.
        let mut by_id: HashMap<String, UsageRecord> = HashMap::new();
        let mut anonymous = Vec::new();
        let mut partial = false;
        for path in &paths {
            let cache = self.files.entry(path.clone()).or_insert_with(|| FileCache {
                len: 0,
                offset: 0,
                partial: false,
                state: F::default(),
                records: Vec::new(),
            });
            if update_file(path, cache).is_err() {
                partial = true;
                continue;
            }
            partial |= cache.partial;
            let exact = cache.state.has_exact_records();
            for record in cache
                .records
                .iter()
                .filter(|r| r.ts_ms >= start_ms && r.ts_ms <= end_ms)
            {
                if record.fallback && exact {
                    continue;
                }
                match &record.id {
                    Some(id) => {
                        let slot = by_id.entry(id.clone()).or_insert_with(|| record.clone());
                        if record.total() > slot.total() {
                            *slot = record.clone();
                        }
                    }
                    None => anonymous.push(record.clone()),
                }
            }
        }
        let mut report = summarize(
            kind,
            start_ms,
            end_ms,
            used_percent,
            paths.len(),
            by_id.values().chain(anonymous.iter()),
        );
        report.partial = partial;
        report
    }
}

pub(crate) fn summarize<'a>(
    kind: &str,
    start_ms: i64,
    end_ms: i64,
    used_percent: Option<f64>,
    files_scanned: usize,
    records: impl Iterator<Item = &'a UsageRecord>,
) -> UsageReport {
    let mut rows: HashMap<(String, String), UsageRow> = HashMap::new();
    let mut total = UsageRow {
        model: "total".into(),
        ..Default::default()
    };
    for record in records {
        rows.entry((record.model.clone(), record.effort.clone()))
            .or_insert_with(|| UsageRow {
                model: record.model.clone(),
                effort: record.effort.clone(),
                ..Default::default()
            })
            .add(record);
        total.add(record);
    }
    let mut rows: Vec<UsageRow> = rows.into_values().collect();
    rows.sort_by(|a, b| {
        b.total
            .cmp(&a.total)
            .then_with(|| a.model.cmp(&b.model))
            .then_with(|| a.effort.cmp(&b.effort))
    });
    UsageReport {
        kind: kind.into(),
        start_ms,
        end_ms,
        used_percent,
        rows,
        total,
        files_scanned,
        partial: false,
        rolling: false,
    }
}

/// Use server reset boundaries only for active, recently observed windows.
pub fn bounds(
    window: Option<&crate::quota::QuotaWindow>,
    kind: &str,
    now: i64,
    observed: Option<i64>,
    interval: u64,
) -> Result<(i64, Option<f64>, bool), String> {
    let length = match kind {
        "five-hour" => 18_000_000,
        "weekly" => 604_800_000,
        _ => return Err("Invalid period".into()),
    };
    let fresh = observed.is_some_and(|t| {
        (-60_000..=900_000.max(interval as i64 * 1000 + 30_000)).contains(&now.saturating_sub(t))
    });
    if let Some(w) = window.filter(|_| fresh) {
        if let Some(reset) = w.resets_at_ms.filter(|t| *t > now && *t <= now + length) {
            return Ok((reset - length, w.used_percent, false));
        }
    }
    // When offline or before the first active quota window the rolling
    // total remains useful, but must never imply an official quota ratio.
    Ok((now - length, None, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("quota-usage-{name}-{}-{nonce}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    const CLAUDE_LINE: &str = r#"{"type":"assistant","timestamp":"2026-10-25T10:00:00Z","requestId":"req1","effort":"high","message":{"id":"msg1","model":"claude-opus-5-5","usage":{"input_tokens":10,"cache_creation_input_tokens":100,"cache_read_input_tokens":1000,"output_tokens":50,"output_tokens_details":{"thinking_tokens":20}}}}"#;

    #[test]
    fn huge_record_is_skipped_without_losing_the_next_message() {
        let dir = temp_dir("large");
        let file = dir.join("session.jsonl");
        let mut data = vec![b'x'; MAX_LINE as usize + 8];
        data.extend_from_slice(format!("\n{CLAUDE_LINE}\n").as_bytes());
        fs::write(&file, data).unwrap();
        let mut scanner = UsageScanner::<ClaudeLog>::default();
        for _ in 0..2 {
            let report = scanner.report(&dir, "weekly", 0, i64::MAX, None);
            assert!(report.partial);
            assert_eq!(report.total.requests, 1);
        }
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn claude_duplicates_are_counted_once_and_other_models_skipped() {
        let dir = temp_dir("claude");
        let other = CLAUDE_LINE
            .replace("claude-opus-5-5", "deepseek-v4")
            .replace("msg1", "msg2");
        let synthetic = CLAUDE_LINE
            .replace("claude-opus-5-5", "<synthetic>")
            .replace("msg1", "msg3");
        fs::write(
            dir.join("a.jsonl"),
            format!("{CLAUDE_LINE}\n{CLAUDE_LINE}\n{other}\n{synthetic}\nnot json\n"),
        )
        .unwrap();
        fs::create_dir_all(dir.join("sub")).unwrap();
        fs::write(dir.join("sub").join("b.jsonl"), format!("{CLAUDE_LINE}\n")).unwrap();
        let ts = DateTime::parse_from_rfc3339("2026-10-25T10:00:00Z")
            .unwrap()
            .timestamp_millis();
        let report = UsageScanner::<ClaudeLog>::default().report(
            &dir,
            "five-hour",
            ts - 1,
            ts + 1,
            Some(10.0),
        );
        assert_eq!(report.rows.len(), 1);
        let row = &report.rows[0];
        assert_eq!(
            (row.model.as_str(), row.effort.as_str()),
            ("claude-opus-5-5", "high")
        );
        assert_eq!(row.requests, 1);
        assert_eq!(row.total, 1160);
        assert_eq!(row.reasoning, 20);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn records_outside_window_are_ignored() {
        let dir = temp_dir("window");
        fs::write(dir.join("a.jsonl"), format!("{CLAUDE_LINE}\n")).unwrap();
        let ts = DateTime::parse_from_rfc3339("2026-10-25T10:00:00Z")
            .unwrap()
            .timestamp_millis();
        let report =
            UsageScanner::<ClaudeLog>::default().report(&dir, "weekly", ts + 1, ts + 10, None);
        assert_eq!(report.total.total, 0);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn appended_lines_are_parsed_incrementally() {
        let dir = temp_dir("append");
        let path = dir.join("a.jsonl");
        // A partial trailing line must wait until it is complete.
        let partial = &CLAUDE_LINE[..40];
        fs::write(&path, format!("{CLAUDE_LINE}\n{partial}")).unwrap();
        let ts = DateTime::parse_from_rfc3339("2026-10-25T10:00:00Z")
            .unwrap()
            .timestamp_millis();
        let mut scanner = UsageScanner::<ClaudeLog>::default();
        assert_eq!(
            scanner
                .report(&dir, "weekly", ts - 1, ts + 1, None)
                .total
                .requests,
            1
        );
        let second = CLAUDE_LINE.replace("msg1", "msg9");
        fs::write(&path, format!("{CLAUDE_LINE}\n{second}\n")).unwrap();
        assert_eq!(
            scanner
                .report(&dir, "weekly", ts - 1, ts + 1, None)
                .total
                .requests,
            2
        );
        fs::remove_dir_all(dir).unwrap();
    }

    fn codex_lines() -> String {
        [
            r#"{"timestamp":"2026-10-25T10:00:00Z","type":"session_meta","payload":{"model_provider":"openai"}}"#,
            r#"{"timestamp":"2026-10-25T10:00:00Z","type":"turn_context","payload":{"turn_id":"t1","model":"gpt-6-astra","effort":"xhigh"}}"#,
            r#"{"timestamp":"2026-10-25T10:00:01Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":999},"last_token_usage":{"input_tokens":5,"output_tokens":5}}}}"#,
            r#"{"timestamp":"2026-10-25T10:00:02Z","type":"token_usage_record","payload":{"turn_id":"t1","response_id":"r1","usage":{"input_tokens":1000,"cached_input_tokens":800,"cache_write_input_tokens":0,"output_tokens":30,"reasoning_output_tokens":10,"total_tokens":1030}}}"#,
            r#"{"timestamp":"2026-10-25T10:00:03Z","type":"turn_context","payload":{"turn_id":"t2","model":"gpt-6.1-sol","collaboration_mode":{"settings":{"reasoning_effort":"low"}}}}"#,
            r#"{"timestamp":"2026-10-25T10:00:04Z","type":"token_usage_record","payload":{"turn_id":"t2","response_id":"r2","usage":{"input_tokens":100,"cached_input_tokens":0,"output_tokens":10,"reasoning_output_tokens":0,"total_tokens":110}}}"#,
        ]
        .join("\n")
            + "\n"
    }

    #[test]
    fn codex_records_use_turn_model_and_effort() {
        let dir = temp_dir("codex");
        fs::write(dir.join("rollout-a.jsonl"), codex_lines()).unwrap();
        fs::write(dir.join("notes.jsonl"), codex_lines()).unwrap();
        let ts = DateTime::parse_from_rfc3339("2026-10-25T10:00:00Z")
            .unwrap()
            .timestamp_millis();
        let report = UsageScanner::<CodexLog>::default().report(
            &dir,
            "weekly",
            ts - 1,
            ts + 10_000,
            Some(4.0),
        );
        assert_eq!(report.files_scanned, 1);
        assert_eq!(report.rows.len(), 2);
        let top = &report.rows[0];
        assert_eq!(
            (top.model.as_str(), top.effort.as_str()),
            ("gpt-6-astra", "xhigh")
        );
        assert_eq!(
            (top.input, top.cache_read, top.output, top.total),
            (200, 800, 30, 1030)
        );
        assert_eq!(report.rows[1].effort, "low");
        // The token_count fallback is dropped because exact records exist.
        assert_eq!(report.total.total, 1140);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn codex_fallback_counts_growth_only_and_skips_other_providers() {
        let dir = temp_dir("codex-fallback");
        let lines = [
            r#"{"timestamp":"2026-10-25T10:00:00Z","type":"turn_context","payload":{"turn_id":"t1","model":"gpt-6","effort":"medium"}}"#,
            r#"{"timestamp":"2026-10-25T10:00:01Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":100},"last_token_usage":{"input_tokens":90,"output_tokens":10}}}}"#,
            r#"{"timestamp":"2026-10-25T10:00:02Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":100},"last_token_usage":{"input_tokens":90,"output_tokens":10}}}}"#,
        ]
        .join("\n") + "\n";
        fs::write(dir.join("rollout-a.jsonl"), &lines).unwrap();
        let other = format!(
            "{}\n{lines}",
            r#"{"timestamp":"2026-10-25T10:00:00Z","type":"session_meta","payload":{"model_provider":"deepseek"}}"#
        );
        fs::write(dir.join("rollout-b.jsonl"), other).unwrap();
        let ts = DateTime::parse_from_rfc3339("2026-10-25T10:00:00Z")
            .unwrap()
            .timestamp_millis();
        let report =
            UsageScanner::<CodexLog>::default().report(&dir, "weekly", ts - 1, ts + 10_000, None);
        assert_eq!(report.total.requests, 1);
        assert_eq!(report.total.total, 100);
        fs::remove_dir_all(dir).unwrap();
    }
}
