use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

/// Same-directory commit. Do not overwrite pre-existing backups or temp files.
pub(crate) fn atomic_write(path: &Path, data: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or("Missing directory")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let file_name = path.file_name().ok_or("Missing name")?.to_string_lossy();
    let temp = parent.join(format!(
        ".{file_name}.trio-{}-{}.tmp",
        std::process::id(),
        crate::now_ms()
    ));
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)
        .map_err(|e| e.to_string())?;
    let saved = file.write_all(data).and_then(|_| file.sync_all());
    drop(file);
    let result = saved.and_then(|_| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(|e| e.to_string())
}
use crate::quota::QuotaSnapshot;
use serde::{Deserialize, Serialize};

pub const NAMES: [&str; 4] = ["Codex", "Claude", "Antigravity", "DeepSeek"];
pub fn root() -> PathBuf {
    if let Some(dir) = std::env::var_os("QUOTA_TRIO_DATA_DIR").map(PathBuf::from) {
        if dir.is_absolute() && !dir.to_string_lossy().starts_with(r"\\") {
            return dir;
        }
    }
    dirs::data_dir().unwrap_or_default().join("Quota Trio")
}
fn legacy(i: usize) -> PathBuf {
    dirs::data_dir()
        .unwrap_or_default()
        .join(format!("{} Quota", NAMES[i]))
}
fn read<T: serde::de::DeserializeOwned>(path: PathBuf) -> Option<T> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct Connection {
    pub custom_session_path: Option<String>,
    refresh_interval_seconds: Option<u64>,
}
impl Connection {
    pub fn load(i: usize) -> Self {
        if i == 3 {
            return Self::default();
        }
        read(legacy(i).join("settings.json")).unwrap_or_default()
    }
    pub fn path(&self, i: usize) -> PathBuf {
        let custom = self
            .custom_session_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        match i {
            0 => custom.map(PathBuf::from).unwrap_or_else(|| {
                dirs::home_dir()
                    .unwrap_or_default()
                    .join(".codex")
                    .join("sessions")
            }),
            1 => custom
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from))
                .unwrap_or_else(|| dirs::home_dir().unwrap_or_default().join(".claude")),
            2 => crate::antigravity_api::data_dir(custom),
            _ => crate::deepseek::profile_dir(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub mode: String,
    pub theme: String,
    pub language: String,
    pub pin: bool,
    pub mini: bool,
    pub dock: bool,
    pub opacity: u8,
    pub motion: bool,
    pub hide_balance: bool,
    pub codex_five_hour: String,
    #[serde(deserialize_with = "read_intervals")]
    pub intervals: [u64; 4],
}
// Keep the exact existing schedule and all other preferences when upgrading.
fn read_intervals<'de, D: serde::Deserializer<'de>>(d: D) -> Result<[u64; 4], D::Error> {
    let list = Vec::<u64>::deserialize(d)?;
    match list.as_slice() {
        [a, b, c] => Ok([*a, *b, *c, 120]),
        [a, b, c, e] => Ok([*a, *b, *c, *e]),
        _ => Err(serde::de::Error::custom(
            "Expected three or four refresh intervals",
        )),
    }
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: "five-hour".into(),
            theme: "system".into(),
            language: "zh-CN".into(),
            pin: false,
            mini: true,
            dock: true,
            opacity: 100,
            motion: true,
            hide_balance: false,
            codex_five_hour: "auto".into(),
            intervals: [30, 60, 30, 120],
        }
    }
}
impl Settings {
    pub fn sanitize(mut self) -> Self {
        if !matches!(self.mode.as_str(), "weekly" | "five-hour") {
            self.mode = "five-hour".into()
        }
        if !matches!(self.theme.as_str(), "system" | "light" | "dark") {
            self.theme = "system".into()
        }
        if self.language != "en" {
            self.language = "zh-CN".into()
        }
        if !matches!(self.codex_five_hour.as_str(), "auto" | "show" | "hide") {
            self.codex_five_hour = "auto".into()
        }
        self.opacity = self.opacity.clamp(60, 100);
        for (i, s) in self.intervals.iter_mut().enumerate() {
            *s = (*s).clamp(
                if i == 0 { 15 } else { 30 },
                if i == 0 { 600 } else { 1800 },
            )
        }
        self
    }
    pub fn load() -> Self {
        if let Some(s) = read::<Self>(root().join("settings.json")) {
            return s.sanitize();
        }
        let mut s = Self::default();
        for i in 0..3 {
            if let Some(seconds) = Connection::load(i).refresh_interval_seconds {
                s.intervals[i] = seconds
            }
        }
        s.sanitize()
    }
    pub fn save(&self) -> Result<(), String> {
        atomic_write(
            &root().join("settings.json"),
            &serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?,
        )
    }
}

#[derive(Deserialize)]
struct LegacyCache {
    snapshot: QuotaSnapshot,
}
fn cache_path(i: usize) -> PathBuf {
    root().join(format!("{}.json", NAMES[i]))
}
pub fn cached(i: usize) -> QuotaSnapshot {
    let mut snap: QuotaSnapshot = read(cache_path(i))
        .or_else(|| {
            if i == 3 {
                None
            } else {
                read::<LegacyCache>(legacy(i).join("quota-cache.json")).map(|c| c.snapshot)
            }
        })
        .unwrap_or_default();
    // Older versions also kept unrelated Antigravity groups.
    if i == 3 && (snap.source != "harness" || snap.wallets.is_empty()) {
        snap = QuotaSnapshot::default()
    }
    if i == 2 && !snap.extra.is_empty() {
        snap.extra.clear();
        let _ = cache(i, &snap);
    }
    snap.source = if snap.observed_at_ms.is_some() {
        "cache"
    } else {
        "none"
    }
    .into();
    snap
}
pub fn cache(i: usize, snap: &QuotaSnapshot) -> Result<(), String> {
    atomic_write(
        &cache_path(i),
        &serde_json::to_vec(snap).map_err(|e| e.to_string())?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_are_bounded() {
        let s = Settings {
            mode: "unknown".into(),
            intervals: [1, 9, 9999, 2],
            opacity: 1,
            ..Default::default()
        }
        .sanitize();
        assert_eq!(s.mode, "five-hour");
        assert_eq!(s.intervals, [15, 30, 1800, 30]);
        assert_eq!(s.opacity, 60);
    }
    #[test]
    fn migrates_old_schedule_and_preserves_flags() {
        let old =
            r#"{"theme":"dark","mode":"weekly","pin":true,"opacity":85,"intervals":[30,120,30]}"#;
        let s = serde_json::from_str::<Settings>(old).unwrap().sanitize();
        assert_eq!(s.intervals, [30, 120, 30, 120]);
        assert!(s.pin);
        assert!(!s.hide_balance);
        assert_eq!(s.codex_five_hour, "auto");
        assert_eq!(s.theme, "dark");
        assert_eq!(s.opacity, 85);
        for k in ["auto", "show", "hide", "bad"] {
            let copy = Settings {
                codex_five_hour: k.to_string(),
                ..s.clone()
            }
            .sanitize();
            assert_eq!(copy.codex_five_hour, if k == "bad" { "auto" } else { k });
            assert_eq!(
                serde_json::from_str::<Settings>(&serde_json::to_string(&copy).unwrap()).unwrap(),
                copy
            );
        }
    }
    #[test]
    fn private_source_path_not_serialized() {
        let s = QuotaSnapshot {
            source_file: Some("private".into()),
            ..Default::default()
        };
        assert!(!serde_json::to_string(&s).unwrap().contains("private"));
    }
}
