//! DeepSeek Harness queries its own account. Quota Trio has no credential parser.
//! The short-lived balance profile neither opens a listener nor starts an agent.
use crate::{now_ms, quota::QuotaSnapshot, token_usage::UsageReport};
use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Wallet {
    pub currency: String,
    pub paid: f64,
    pub granted: f64,
    pub total: f64,
}
#[derive(Deserialize)]
struct Amount {
    currency: String,
    balance: String,
}
#[derive(Deserialize)]
struct Reply {
    status: String,
    #[serde(default)]
    paid: Vec<Amount>,
    #[serde(default)]
    gifts: Vec<Amount>,
}
const ERROR: &str = "wallet-unavailable";
const PROFILE: &str = "quota-trio-1-3";
const LAUNCHER: &str = "DeepSeek Harness.exe";
const FILES: [(&str, &[u8]); 5] = [
    ("wallet.mjs", include_bytes!("../../harness/wallet.mjs")),
    ("usage.mjs", include_bytes!("../../harness/usage.mjs")),
    (
        "cordis.patch.yml",
        include_bytes!("../../harness/cordis.patch.yml"),
    ),
    ("package.json", include_bytes!("../../harness/package.json")),
    ("cordis.yml", include_bytes!("../../harness/cordis.yml")),
];

fn regular(path: &Path, directory: bool) -> bool {
    let Ok(meta) = path.symlink_metadata() else {
        return false;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        } // reparse point
    }
    if directory {
        meta.is_dir()
    } else {
        meta.is_file()
    }
}

fn valid_install(root: &Path) -> bool {
    root.is_absolute()
        && !root.to_string_lossy().starts_with(r"\\")
        && regular(root, true)
        && regular(&root.join(LAUNCHER), false)
        && regular(&root.join("resources"), true)
        && regular(&root.join("resources").join("app.asar"), false)
}

#[cfg(windows)]
fn registered_installs() -> Vec<PathBuf> {
    use winreg::{
        enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE},
        RegKey,
    };
    let mut paths = Vec::new();
    for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let parent = RegKey::predef(hive);
        let Ok(uninstall) =
            parent.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Uninstall")
        else {
            continue;
        };
        for id in uninstall.enum_keys().flatten() {
            let Ok(key) = uninstall.open_subkey(id) else {
                continue;
            };
            if key
                .get_value::<String, _>("DisplayName")
                .is_ok_and(|s| s == "DeepSeek Harness")
            {
                if let Ok(p) = key.get_value::<String, _>("InstallLocation") {
                    paths.push(PathBuf::from(p));
                }
            }
        }
    }
    paths
}

fn installation() -> Result<PathBuf, &'static str> {
    if let Some(p) = std::env::var_os("QUOTA_TRIO_HARNESS_DIR") {
        let dir = PathBuf::from(p);
        return valid_install(&dir).then_some(dir).ok_or("not-running");
    }
    let mut candidates = Vec::new();
    #[cfg(windows)]
    candidates.extend(registered_installs());
    if let Some(local) = dirs::data_local_dir() {
        candidates.push(local.join("Programs").join("DeepSeek Harness"));
    }
    if let Some(p) = std::env::var_os("ProgramFiles") {
        candidates.push(PathBuf::from(p).join("DeepSeek Harness"));
    }
    candidates
        .into_iter()
        .find(|p| valid_install(p))
        .ok_or("not-running")
}
pub fn profile_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_default()
        .join(".dsh")
        .join("profiles")
        .join(PROFILE)
}
// Observe writes, never contents. The same two directories are scanned on
// demand by usage.mjs. An additional session directory requires explicit opt-in.
pub fn session_dirs() -> Vec<PathBuf> {
    let mut result = Vec::new();
    let Some(home) = dirs::home_dir() else {
        return result;
    };
    let real_dir = |p: &Path| regular(p, true);
    let personal = home.join(".dsh");
    if real_dir(&personal) && real_dir(&personal.join("sessions")) {
        result.push(personal.join("sessions"));
    }
    if let Some(extra) = std::env::var_os("QUOTA_TRIO_DSH_SESSIONS").map(PathBuf::from) {
        if extra.is_absolute()
            && !extra.to_string_lossy().starts_with(r"\\")
            && real_dir(&extra)
            && !result.contains(&extra)
        {
            result.push(extra)
        }
    }
    result
}
fn verify(profile: &Path, file: &str, bytes: &[u8]) -> Result<(), &'static str> {
    let p = profile.join(file);
    let meta = p.symlink_metadata().map_err(|_| "missing-profile")?;
    if !regular(&p, false)
        || meta.len() != bytes.len() as u64
        || std::fs::read(p).map_err(|_| "missing-profile")? != bytes
    {
        return Err("missing-profile");
    }
    Ok(())
}
fn check_profile(profile: &Path) -> Result<(), &'static str> {
    for (name, data) in FILES {
        if name != "cordis.yml" {
            verify(profile, name, data)?;
        }
    }
    let yml = profile.join("cordis.yml");
    if !regular(&yml, false) || !yml.metadata().is_ok_and(|m| m.len() <= 4096) {
        return Err("missing-profile");
    }
    // The launcher adds its own header to the empty profile on first use.
    let content =
        std::fs::read_to_string(profile.join("cordis.yml")).map_err(|_| "missing-profile")?;
    if content
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
        .collect::<Vec<_>>()
        != ["[]"]
    {
        return Err("missing-profile");
    }
    Ok(())
}

// Use a dedicated versioned directory. Recover from partial first installs,
// never replace a file or load a profile that contains unrelated extensions.
fn ensure_profile(profile: &Path) -> Result<(), &'static str> {
    use std::{
        fs,
        io::{ErrorKind, Write},
        sync::Mutex,
    };
    static INSTALL: Mutex<()> = Mutex::new(());
    let _guard = INSTALL.lock().map_err(|_| "missing-profile")?;
    let profiles = profile.parent().ok_or("missing-profile")?;
    let root = profiles.parent().ok_or("missing-profile")?;
    if !profile.is_absolute()
        || profile.file_name().and_then(|n| n.to_str()) != Some(PROFILE)
        || !regular(root, true)
    {
        return Err("missing-profile");
    }
    for dir in [profiles, profile] {
        if !regular(dir, true) {
            fs::create_dir(dir).map_err(|_| "missing-profile")?;
        }
        if !regular(dir, true) {
            return Err("missing-profile");
        }
    }
    for entry in fs::read_dir(profile).map_err(|_| "missing-profile")? {
        let p = entry.map_err(|_| "missing-profile")?.path();
        if !regular(&p, false)
            || !FILES
                .iter()
                .any(|(n, _)| Some(*n) == p.file_name().and_then(|n| n.to_str()))
        {
            return Err("missing-profile");
        }
    }
    for (name, bytes) in FILES {
        match fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(profile.join(name))
        {
            Ok(mut f) => f
                .write_all(bytes)
                .and_then(|_| f.sync_all())
                .map_err(|_| "missing-profile")?,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => (),
            Err(_) => return Err("missing-profile"),
        }
    }
    check_profile(profile)
}
fn read_result(mut command: Command, dir: &Path, prefix: &str) -> Result<String, &'static str> {
    for (name, _) in std::env::vars_os() {
        let key = name.to_string_lossy().to_ascii_uppercase();
        if [
            "DEEPSEEK_",
            "DSH_",
            "CLAUDE",
            "CODEX_",
            "ANTHROPIC_",
            "GEMINI_",
            "OPENAI_",
            "ELECTRON_",
            "NODE_OPTIONS",
            "NODE_PATH",
        ]
        .iter()
        .any(|k| key.starts_with(k))
        {
            command.env_remove(name);
        }
    }
    command.env("ELECTRON_RUN_AS_NODE", "1");
    command
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command.spawn().map_err(|_| "not-running")?;
    let out = child.stdout.take().ok_or(ERROR)?;
    let (tx, rx) = std::sync::mpsc::channel();
    thread::spawn(move || {
        let mut buf = Vec::new();
        if out.take(131073).read_to_end(&mut buf).is_ok() && buf.len() <= 131072 {
            let _ = tx.send(buf);
        }
    });
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(s)) if s.success() => break,
            Ok(Some(_)) => return Err(ERROR),
            Ok(None) if started.elapsed() < Duration::from_secs(22) => {
                thread::sleep(Duration::from_millis(55))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("network-error");
            }
        }
    }
    let buf = rx.recv_timeout(Duration::from_secs(1)).map_err(|_| ERROR)?;
    let s = std::str::from_utf8(&buf).map_err(|_| ERROR)?;
    let mut responses = s.lines().filter_map(|line| line.strip_prefix(prefix));
    let only = responses.next().ok_or(ERROR)?;
    if responses.next().is_some() {
        return Err(ERROR);
    }
    Ok(only.to_owned())
}
fn snapshot(line: &str, stamp: i64) -> Result<QuotaSnapshot, &'static str> {
    let r: Reply = serde_json::from_str(line).map_err(|_| ERROR)?;
    match r.status.as_str() {
        "not-logged-in" => return Err("not-logged-in"),
        "network-error" => return Err("network-error"),
        "ok" => {}
        _ => return Err(ERROR),
    }
    if r.paid.len() + r.gifts.len() > 20 {
        return Err(ERROR);
    }
    let mut w = Vec::<Wallet>::new();
    for (gifts, amounts) in [(false, r.paid), (true, r.gifts)] {
        for x in amounts {
            let amount = x.balance.parse::<f64>().map_err(|_| ERROR)?;
            if !matches!(x.currency.as_str(), "CNY" | "USD")
                || !amount.is_finite()
                || amount.abs() > 1e12
            {
                return Err(ERROR);
            }
            let idx = w
                .iter()
                .position(|v| v.currency == x.currency)
                .unwrap_or_else(|| {
                    w.push(Wallet {
                        currency: x.currency,
                        paid: 0.,
                        granted: 0.,
                        total: 0.,
                    });
                    w.len() - 1
                });
            if gifts {
                w[idx].granted += amount;
            } else {
                w[idx].paid += amount;
            }
            w[idx].total = w[idx].paid + w[idx].granted;
        }
    }
    if w.is_empty() {
        return Err(ERROR);
    }
    // Prefer a usable wallet over a zero one, without converting currencies.
    w.sort_by_key(|v| (v.total <= 0., v.currency != "CNY"));
    Ok(QuotaSnapshot {
        wallets: w,
        source: "harness".into(),
        observed_at_ms: Some(stamp),
        received_at_ms: Some(stamp),
        ..Default::default()
    })
}
pub fn balance(profile: &Path) -> Result<QuotaSnapshot, &'static str> {
    let home = installation()?;
    ensure_profile(profile)?;
    let mut cmd = Command::new(home.join(LAUNCHER));
    cmd.arg("--expose-internals")
        .arg(
            home.join(
                r"resources\app.asar\dsh\node_modules\@deepseek-ai\dsh-desktop-host\lib\cli.js",
            ),
        )
        .args(["--profile", PROFILE]);
    let line = read_result(cmd, profile, "TRIO_WALLET_V1 ")?;
    snapshot(&line, now_ms())
}
pub fn usage(kind: &str) -> Result<UsageReport, String> {
    if !matches!(kind, "five-hour" | "weekly") {
        return Err("Invalid usage range".into());
    }
    let path = profile_dir();
    let home = installation()?;
    ensure_profile(&path)?;
    let mut cmd = Command::new(home.join(LAUNCHER));
    cmd.arg(path.join("usage.mjs")).arg(kind);
    let raw = read_result(cmd, &path, "TRIO_USAGE_V1 ")?;
    let r: UsageReport = serde_json::from_str(&raw).map_err(|_| "Usage unavailable")?;
    if r.kind != kind || !r.rolling || r.used_percent.is_some() || r.rows.len() > 128 {
        return Err("Invalid range".into());
    }
    Ok(r)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn setup_is_repeatable_and_never_replaces_changes() {
        use std::fs;
        let base =
            std::env::temp_dir().join(format!("trio-profile-{}-{}", std::process::id(), now_ms()));
        fs::create_dir(&base).unwrap();
        let p = base.join("profiles").join(PROFILE);
        assert!(ensure_profile(Path::new("relative/path")).is_err());
        ensure_profile(&p).unwrap();
        let yml = p.join("cordis.yml");
        fs::write(&yml, "# Generated by Harness\n[]\n").unwrap();
        ensure_profile(&p).unwrap();
        let outside = p.join("other.yml");
        fs::write(&outside, "custom").unwrap();
        assert!(ensure_profile(&p).is_err());
        fs::remove_file(outside).unwrap();
        fs::write(&yml, "- extra").unwrap();
        assert!(ensure_profile(&p).is_err());
        assert_eq!(fs::read_to_string(yml).unwrap(), "- extra");
        fs::remove_dir_all(&base).unwrap();
    }
    #[test]
    fn discovery_requires_an_absolute_complete_bundle() {
        use std::fs;
        assert!(!valid_install(Path::new(".")));
        let dir =
            std::env::temp_dir().join(format!("trio-install-{}-{}", std::process::id(), now_ms()));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join(LAUNCHER), b"").unwrap();
        assert!(!valid_install(&dir));
        fs::create_dir(dir.join("resources")).unwrap();
        fs::write(dir.join("resources").join("app.asar"), b"").unwrap();
        assert!(valid_install(&dir));
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn adds_only_like_currencies_and_never_models_a_percentage() {
        let s=snapshot(r#"{"status":"ok","paid":[{"currency":"CNY","balance":"12.345"},{"currency":"USD","balance":"3e-4"}],"gifts":[{"currency":"CNY","balance":".25"}]}"#,45).unwrap();
        assert_eq!(s.wallets.len(), 2);
        assert!((s.wallets[0].total - 12.595).abs() < 0.0000001);
        assert_eq!(s.wallets[1].total, 0.0003);
        assert!(s.five_hour.is_none() && s.long_window.is_none());
        assert_eq!(s.received_at_ms, Some(45));
    }
    #[test]
    fn signed_out_and_unknown_never_look_like_empty_wallets() {
        assert_eq!(
            snapshot(r#"{"status":"not-logged-in"}"#, 1),
            Err("not-logged-in")
        );
        assert!(snapshot(r#"{"status":"ok","paid":[]}"#, 1).is_err());
        assert!(snapshot(
            r#"{"status":"ok","paid":[{"currency":"CNY","balance":"NaN"}]}"#,
            1
        )
        .is_err());
        assert!(snapshot(
            r#"{"status":"ok","paid":[{"currency":"JPY","balance":"9"}]}"#,
            1
        )
        .is_err());
        let w = snapshot(
            r#"{"status":"ok","paid":[{"currency":"CNY","balance":"0E-16"}]}"#,
            1,
        )
        .unwrap();
        assert_eq!(w.wallets[0].total, 0.);
    }
    #[test]
    #[ignore = "Uses the signed-in Harness account, only when requested"]
    fn installed_profile() {
        let s = balance(&profile_dir()).unwrap();
        assert_eq!(s.source, "harness");
        assert!(!s.wallets.is_empty());
        let r = usage("weekly").unwrap();
        assert_eq!(
            r.total.requests,
            r.rows.iter().map(|x| x.requests).sum::<u64>()
        );
    }
}
