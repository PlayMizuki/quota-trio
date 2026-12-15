//! Parse only the usage subset of the local Antigravity protobuf metadata.
//! The decoder skips prompts, completions, tools and all unrecognized fields.
use crate::token_usage::{summarize, UsageRecord, UsageReport};
use prost::Message;
use rusqlite::{Connection, OpenFlags};
use std::{collections::HashMap, fs, path::Path, time::Duration};

#[derive(Clone, Message)]
struct Generation {
    #[prost(message, optional, tag = "1")]
    chat: Option<Chat>,
    #[prost(uint32, repeated, tag = "2")]
    steps: Vec<u32>,
}
#[derive(Clone, Message)]
struct Chat {
    #[prost(message, optional, tag = "4")]
    usage: Option<Counts>,
    #[prost(string, tag = "19")]
    response_model: String,
    #[prost(string, tag = "21")]
    display: String,
}
#[derive(Clone, Message)]
struct Counts {
    #[prost(uint64, tag = "2")]
    input: u64,
    #[prost(uint64, tag = "3")]
    output: u64,
    #[prost(uint64, tag = "4")]
    write: u64,
    #[prost(uint64, tag = "5")]
    read: u64,
    #[prost(string, tag = "7")]
    message_id: String,
    #[prost(uint64, tag = "9")]
    thinking: u64,
    #[prost(string, tag = "11")]
    response_id: String,
}
#[derive(Clone, Message)]
struct Step {
    #[prost(message, optional, tag = "1")]
    created: Option<Time>,
}
#[derive(Clone, Message)]
struct Time {
    #[prost(int64, tag = "1")]
    seconds: i64,
    #[prost(int32, tag = "2")]
    nanos: i32,
}
impl Time {
    fn ms(&self) -> Option<i64> {
        if self.seconds <= 0 || !(0..1_000_000_000).contains(&self.nanos) {
            return None;
        }
        self.seconds
            .checked_mul(1000)?
            .checked_add(i64::from(self.nanos / 1_000_000))
    }
}

fn model_name(chat: &Chat) -> Option<(String, String)> {
    let id = chat.response_model.trim();
    let name = chat.display.trim();
    let named = name.to_ascii_lowercase().starts_with("gemini ");
    if !(id.to_ascii_lowercase().starts_with("gemini-") || id.is_empty() && named) {
        return None;
    }
    let mut model = if named {
        name.to_owned()
    } else {
        id.replace('-', " ")
    };
    let mut effort = "default".to_owned();
    if let Some((base, level)) = model.strip_suffix(')').and_then(|s| s.rsplit_once(" (")) {
        if matches!(
            level.to_ascii_lowercase().as_str(),
            "low" | "medium" | "high" | "xhigh" | "minimal" | "max"
        ) {
            effort = level.to_ascii_lowercase();
            model = base.to_owned();
        }
    }
    if model.len() > 100 || model.chars().any(|c| c.is_control()) {
        return None;
    }
    Some((model, effort))
}

fn parse(g: Generation, times: &HashMap<u32, i64>, start: i64, end: i64) -> Option<UsageRecord> {
    let ts_ms = g.steps.iter().filter_map(|s| times.get(s)).min().copied()?;
    if !(start..=end).contains(&ts_ms) {
        return None;
    }
    let chat = g.chat?;
    let (model, effort) = model_name(&chat)?;
    let c = chat.usage?;
    let id = if c.response_id.is_empty() {
        c.message_id
    } else {
        c.response_id
    };
    if id.is_empty()
        || id.len() > 512
        || [c.input, c.read, c.write, c.output, c.thinking]
            .iter()
            .any(|&v| v > u32::MAX as u64)
    {
        return None;
    }
    // Antigravity separates cached input and includes thinking in output.
    let r = UsageRecord {
        ts_ms,
        id: Some(id),
        model,
        effort,
        input: c.input,
        cache_read: c.read,
        cache_write: c.write,
        output: c.output,
        reasoning: c.thinking,
        fallback: false,
    };
    (r.total() > 0).then_some(r)
}

fn scan(
    path: &Path,
    start: i64,
    end: i64,
    records: &mut HashMap<String, UsageRecord>,
) -> rusqlite::Result<bool> {
    let mut db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    db.busy_timeout(Duration::from_millis(100))?;
    db.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")?;
    let tx = db.transaction()?;
    let mut times = HashMap::new();
    let mut complete = true;
    {
        let mut stmt = tx.prepare("SELECT idx, metadata FROM steps WHERE metadata IS NOT NULL")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let data = row
                .get_ref(1)?
                .as_blob()
                .map_err(|_| rusqlite::Error::InvalidQuery)?;
            match Step::decode(data) {
                Ok(s) => {
                    if let Some(ts) = s.created.and_then(|t| t.ms()) {
                        times.insert(row.get::<_, u32>(0)?, ts);
                    }
                }
                Err(_) => complete = false,
            }
        }
    }
    if times.values().any(|t| (start..=end).contains(t)) {
        let mut stmt = tx.prepare("SELECT data FROM gen_metadata WHERE data IS NOT NULL")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let data = row
                .get_ref(0)?
                .as_blob()
                .map_err(|_| rusqlite::Error::InvalidQuery)?;
            let Ok(g) = Generation::decode(data) else {
                complete = false;
                continue;
            };
            if let Some(mut r) = parse(g, &times, start, end) {
                if let Some(id) = r.id.take() {
                    // A replayed/resumed conversation may contain a second
                    // copy of the same response, sometimes still streaming.
                    records
                        .entry(id)
                        .and_modify(|old| {
                            if old.total() < r.total() {
                                *old = r.clone();
                            }
                        })
                        .or_insert(r);
                }
            }
        }
    }
    Ok(complete)
}

pub fn report(
    dir: &Path,
    kind: &str,
    start: i64,
    end: i64,
    used: Option<f64>,
    rolling: bool,
) -> Result<UsageReport, String> {
    // agy (including Tongxi) stores Gemini metadata separately. Include it
    // only alongside the default desktop profile. A custom root stays isolated.
    let mut dirs = vec![dir.to_owned()];
    if dir == crate::antigravity_api::data_dir(None).join("conversations") {
        if let Some(home) = dirs::home_dir() {
            let cli = home.join(".gemini").join("antigravity-cli");
            let logs = cli.join("conversations");
            if cli.symlink_metadata().is_ok_and(|s| s.is_dir())
                && logs.symlink_metadata().is_ok_and(|s| s.is_dir())
            {
                dirs.push(logs);
            }
        }
    }
    report_dirs(&dirs, kind, start, end, used, rolling)
}

fn report_dirs(
    dirs: &[std::path::PathBuf],
    kind: &str,
    start: i64,
    end: i64,
    used: Option<f64>,
    rolling: bool,
) -> Result<UsageReport, String> {
    let mut records = HashMap::new();
    let mut scanned = 0;
    let mut partial = false;
    let mut readable = false;
    for dir in dirs {
        let items = match fs::read_dir(dir) {
            Ok(items) => items,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => {
                partial = true;
                continue;
            }
        };
        readable = true;
        for item in items {
            let Ok(item) = item else {
                partial = true;
                continue;
            };
            let path = item.path();
            if path.extension().and_then(|s| s.to_str()) != Some("db")
                || !item.file_type().is_ok_and(|t| t.is_file())
            {
                continue;
            }
            match scan(&path, start, end, &mut records) {
                Ok(complete) => {
                    scanned += 1;
                    partial |= !complete;
                }
                Err(_) => partial = true,
            }
        }
    }
    if !readable {
        return Err("No local Antigravity database".into());
    }
    if partial && (scanned == 0 || records.is_empty()) {
        return Err("Local usage unavailable".into());
    }
    let mut result = summarize(kind, start, end, used, scanned, records.values());
    result.rolling = rolling;
    result.partial = partial;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(id: &str, model: &str, display: &str) -> Generation {
        Generation {
            steps: vec![8, 9],
            chat: Some(Chat {
                response_model: model.into(),
                display: display.into(),
                usage: Some(Counts {
                    input: 100,
                    read: 400,
                    write: 4,
                    output: 50,
                    thinking: 30,
                    response_id: id.into(),
                    ..Default::default()
                }),
            }),
        }
    }
    #[test]
    fn filters_by_model_and_time() {
        let t = HashMap::from([(8, 12000), (9, 13000)]);
        for m in ["claude", "gpt-5", "non-gemini", ""] {
            assert!(parse(sample("a", m, "Other"), &t, 0, 18000).is_none());
        }
        let g = sample("x", "gemini-neon", "Gemini Neon (XHigh)");
        assert!(parse(g.clone(), &t, 12500, 14000).is_none());
        let r = parse(g, &t, 11000, 13500).unwrap();
        assert_eq!((r.total(), r.reasoning), (554, 30));
        assert_eq!(
            (r.model.as_str(), r.effort.as_str()),
            ("Gemini Neon", "xhigh")
        );
    }
    #[test]
    fn fallback_is_labelled_and_no_percent_is_guessed() {
        let w = crate::quota::QuotaWindow {
            resets_at_ms: Some(11_000),
            used_percent: Some(30.),
            ..Default::default()
        };
        assert_eq!(
            crate::token_usage::bounds(Some(&w), "five-hour", 10_000, Some(9900), 30).unwrap(),
            (11_000 - 18_000_000, Some(30.), false)
        );
        assert_eq!(
            crate::token_usage::bounds(Some(&w), "weekly", 12_000, Some(9900), 30).unwrap(),
            (12_000 - 604_800_000, None, true)
        );
        assert!(crate::token_usage::bounds(None, "bad", 1, None, 30).is_err());
    }
    #[test]
    fn sqlite_filters_other_models_and_deduplicates() {
        let dir = std::env::temp_dir().join(format!(
            "trio-gemini-{}-{}",
            std::process::id(),
            crate::now_ms()
        ));
        fs::create_dir(&dir).unwrap();
        let db = Connection::open(dir.join("sample.db")).unwrap();
        db.execute_batch(
            "CREATE TABLE steps(idx INTEGER,metadata BLOB); CREATE TABLE gen_metadata(data BLOB);",
        )
        .unwrap();
        db.execute(
            "INSERT INTO steps VALUES(8,?)",
            [Step {
                created: Some(Time {
                    seconds: 12,
                    nanos: 500_000_000,
                }),
            }
            .encode_to_vec()],
        )
        .unwrap();
        for g in [
            sample("a", "gemini-4", "Gemini 4 (High)"),
            sample("a", "gemini-4", "Gemini 4 (High)"),
            sample("b", "claude", "Other"),
            sample("c", "gemini-flash", ""),
        ] {
            db.execute("INSERT INTO gen_metadata VALUES(?)", [g.encode_to_vec()])
                .unwrap();
        }
        drop(db);
        let r = report(&dir, "weekly", 12_500, 20_000, None, false).unwrap();
        assert_eq!(
            (r.total.requests, r.total.total, r.rows.len()),
            (2, 1108, 2)
        );
        assert!(!r.partial);
        assert!(report(&dir, "weekly", 12_501, 20_000, None, false)
            .unwrap()
            .rows
            .is_empty());
        let cli = dir.join("cli");
        fs::create_dir(&cli).unwrap();
        fs::copy(dir.join("sample.db"), cli.join("cli.db")).unwrap();
        let db = Connection::open(cli.join("cli.db")).unwrap();
        db.execute(
            "INSERT INTO gen_metadata VALUES(?)",
            [sample("cli-only", "gemini-4-neon", "Gemini 4 Neon (High)").encode_to_vec()],
        )
        .unwrap();
        drop(db);
        let both = report_dirs(
            &[dir.clone(), cli.clone()],
            "weekly",
            12_500,
            20_000,
            None,
            false,
        )
        .unwrap();
        assert_eq!(
            (both.total.requests, both.total.total, both.files_scanned),
            (3, 1662, 2)
        );
        assert!(both
            .rows
            .iter()
            .any(|r| r.model == "Gemini 4 Neon" && r.effort == "high"));
        assert!(both
            .rows
            .iter()
            .all(|r| r.model.to_lowercase().starts_with("gemini")));
        let cli_only = report_dirs(
            &[dir.join("absent"), cli],
            "weekly",
            12_500,
            20_000,
            None,
            true,
        )
        .unwrap();
        assert_eq!(cli_only.total.total, both.total.total);
        assert!(!cli_only.partial && cli_only.rolling);
        fs::remove_dir_all(dir).unwrap();
    }
}
