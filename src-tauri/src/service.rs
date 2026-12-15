//! One independently scheduled worker per source. Only display data crosses IPC.
use crate::{
    antigravity_api,
    app_server::AppServerClient,
    claude_status, now_ms,
    quota::QuotaSnapshot,
    session,
    storage::{self, Connection, Settings},
};
use notify::{RecursiveMode, Watcher};
use serde::Serialize;
use std::{
    path::PathBuf,
    sync::{
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter};

#[derive(Serialize, Clone)]
pub struct Reading {
    pub snapshot: QuotaSnapshot,
    pub status: &'static str,
    pub next_ms: i64,
    pub busy: bool,
    pub revision: u64,
}
impl Reading {
    fn new(index: usize) -> Self {
        Self {
            snapshot: storage::cached(index),
            status: "starting",
            next_ms: 0,
            busy: true,
            revision: 0,
        }
    }
}
#[derive(Clone, Copy)]
enum Request {
    Refresh,
    Changed,
    Stop,
    Interval,
}
pub struct Hub {
    pub prefs: Mutex<Settings>,
    pub values: Mutex<[Reading; 4]>,
    channels: Mutex<Vec<Sender<Request>>>,
    done: Mutex<Vec<Receiver<()>>>,
    pub roots: [PathBuf; 4],
}
impl Hub {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            prefs: Mutex::new(Settings::load()),
            values: Mutex::new(std::array::from_fn(Reading::new)),
            channels: Mutex::new(Vec::new()),
            done: Mutex::new(Vec::new()),
            roots: std::array::from_fn(|i| Connection::load(i).path(i)),
        })
    }
    pub fn settings(&self) -> Settings {
        self.prefs.lock().unwrap().clone()
    }
    pub fn readings(&self) -> [Reading; 4] {
        self.values.lock().unwrap().clone()
    }
    pub fn refresh(&self, index: Option<usize>) {
        for (i, s) in self.channels.lock().unwrap().iter().enumerate() {
            if index.is_none_or(|id| id == i) {
                let _ = s.send(Request::Refresh);
            }
        }
    }
    pub fn interval_changed(&self, i: usize) {
        if let Some(ch) = self.channels.lock().unwrap().get(i) {
            let _ = ch.send(Request::Interval);
        }
    }
    pub fn start(self: &Arc<Self>, app: &AppHandle) {
        let _ = std::fs::create_dir_all(storage::root());
        for i in 0..4 {
            let (tx, rx) = mpsc::channel();
            let (finish, done) = mpsc::channel();
            self.channels.lock().unwrap().push(tx.clone());
            self.done.lock().unwrap().push(done);
            let hub = self.clone();
            let app = app.clone();
            thread::spawn(move || {
                worker(&app, &hub, i, tx, rx);
                let _ = finish.send(());
            });
        }
    }
    pub fn stop(&self) {
        for sender in self.channels.lock().unwrap().drain(..) {
            let _ = sender.send(Request::Stop);
        }
        let end = Instant::now() + Duration::from_secs(2);
        for done in self.done.lock().unwrap().drain(..) {
            let _ = done.recv_timeout(end.saturating_duration_since(Instant::now()));
        }
    }
    fn update(&self, app: &AppHandle, i: usize, f: impl FnOnce(&mut Reading)) {
        let value = {
            let mut rows = self.values.lock().unwrap();
            let row = &mut rows[i];
            f(row);
            row.revision += 1;
            row.clone()
        };
        let _ = app.emit("reading", (i, value));
    }
}

enum Provider {
    Codex(Option<AppServerClient>),
    Claude,
    Gemini(antigravity_api::Client),
    DeepSeek,
}
struct Failure(&'static str, Option<u64>);
impl Provider {
    fn poll(&mut self, path: &std::path::Path) -> Result<QuotaSnapshot, Failure> {
        let now = now_ms();
        match self {
            Self::Codex(client) => {
                if client.is_none() {
                    *client = Some(
                        AppServerClient::connect(now).map_err(|_| Failure("disconnected", None))?,
                    );
                }
                let result = client.as_mut().unwrap().read_rate_limits(now);
                result.map_err(|e| {
                    *client = None;
                    let auth = e.to_ascii_lowercase().contains("authentication required");
                    Failure(
                        if auth {
                            "authentication-required"
                        } else {
                            "disconnected"
                        },
                        None,
                    )
                })
            }
            Self::Claude => {
                claude_status::read(&storage::root().join(claude_status::STATUS_FILE), now)
                    .ok_or(Failure("waiting-statusline", None))
            }
            Self::DeepSeek => {
                crate::deepseek::balance(path).map_err(|status| Failure(status, None))
            }
            Self::Gemini(c) => c
                .read_usage(path, now)
                .map(|(s, _)| s)
                .map_err(|e| Failure(e.status(), None)),
        }
    }
}

fn watch(
    i: usize,
    path: &std::path::Path,
    tx: Sender<Request>,
) -> Option<notify::RecommendedWatcher> {
    if i == 0 {
        return None;
    } // Codex pushes updates on its existing stdio channel.
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if let Ok(e) = event {
            if e.kind.is_access() {
                return;
            }
            if e.paths
                .iter()
                .filter_map(|p| p.file_name()?.to_str())
                .any(|s| {
                    if i == 1 {
                        s == claude_status::STATUS_FILE
                    } else if i == 3 {
                        s == "session.v4.jsonl.zstd"
                    } else {
                        s.starts_with("hub_") && s.ends_with(".json")
                    }
                })
            {
                let _ = tx.send(Request::Changed);
            }
        }
    })
    .ok()?;
    if i == 3 {
        let mut attached = false;
        for dir in crate::deepseek::session_dirs() {
            attached |= watcher.watch(&dir, RecursiveMode::Recursive).is_ok();
        }
        return attached.then_some(watcher);
    }
    let dir = if i == 1 {
        storage::root()
    } else if i == 2 {
        antigravity_api::daemon_dir(path)
    } else {
        path.to_owned()
    };
    watcher.watch(&dir, RecursiveMode::NonRecursive).ok()?;
    Some(watcher)
}
fn wallet_due(now: Instant, due: Instant, last: Instant, failures: usize) -> Instant {
    // Let Harness finish a stream. Coalesce successive writes without
    // postponing the regular poll or shortening outage backoff.
    if failures > 0 {
        return due;
    }
    due.min((now + Duration::from_secs(3)).max(last + Duration::from_secs(20)))
}
fn retry_seconds(i: usize, error: &Failure, failures: usize, interval: u64) -> u64 {
    match error {
        Failure("rate-limited", Some(s)) => (*s).max(interval),
        Failure("waiting-statusline", _) => interval,
        _ if i == 3 => [60, 120, 300, 600][failures.min(3)].max(interval),
        _ if i == 0 => [1, 3, 10, 30][failures.min(3)],
        _ => [10, 30, 60, 120][failures.min(3)].min(interval),
    }
}
fn worker(app: &AppHandle, hub: &Hub, i: usize, tx: Sender<Request>, rx: Receiver<Request>) {
    let path = &hub.roots[i];
    let mut provider = match i {
        0 => Provider::Codex(None),
        1 => Provider::Claude,
        2 => Provider::Gemini(antigravity_api::Client::new()),
        _ => Provider::DeepSeek,
    };
    let mut watcher = watch(i, path, tx.clone());
    let mut failures = 0usize;
    let mut due = Instant::now();
    let mut last = due - Duration::from_secs(3600);
    let mut limited_until = due;
    loop {
        let now = Instant::now();
        if let Provider::Codex(Some(c)) = &mut provider {
            if !c.is_running() {
                provider = Provider::Codex(None);
                due = now;
            } else if c.take_update_notification(now_ms()) {
                due = due.min(now + Duration::from_millis(350));
            }
        }
        let wait = due
            .saturating_duration_since(now)
            .min(Duration::from_millis(if i == 0 { 400 } else { 5000 }));
        match rx.recv_timeout(wait) {
            Ok(Request::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(Request::Changed) if i == 3 => {
                due = wallet_due(Instant::now(), due, last, failures);
            }
            Ok(Request::Changed) => {
                due = due
                    .min(Instant::now() + Duration::from_millis(1500))
                    .max(limited_until)
            }
            Ok(Request::Interval) => {
                due = (last + Duration::from_secs(hub.settings().intervals[i])).max(limited_until)
            }
            Ok(Request::Refresh) => {
                if Instant::now() < limited_until
                    || last.elapsed() < Duration::from_secs(if i == 0 { 1 } else { 5 })
                {
                    hub.update(app, i, |_| {});
                    continue;
                }
                due = Instant::now();
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        if Instant::now() < due {
            continue;
        }
        hub.update(app, i, |v| v.busy = true);
        if i != 0 && watcher.is_none() {
            watcher = watch(i, path, tx.clone());
        }
        let result = provider.poll(path);
        let interval = hub.settings().intervals[i];
        let (snapshot, status, wait) = match result {
            Ok(s) => {
                failures = 0;
                (Some(s), "connected", interval)
            }
            Err(e) => {
                let wait = retry_seconds(i, &e, failures, interval);
                failures = failures.saturating_add(1);
                let fallback = if i == 3 && matches!(e.0, "not-logged-in" | "missing-profile") {
                    Some(QuotaSnapshot {
                        source: if e.0 == "not-logged-in" {
                            "signed-out"
                        } else {
                            "missing-profile"
                        }
                        .into(),
                        received_at_ms: Some(now_ms()),
                        ..Default::default()
                    })
                } else if i == 0 {
                    session::scan_sessions(path, now_ms())
                } else {
                    None
                };
                (fallback, e.0, wait)
            }
        };
        last = Instant::now();
        due = last + Duration::from_secs(wait);
        if status == "rate-limited" {
            limited_until = due;
        }
        if let Some(s) = snapshot.as_ref() {
            let _ = storage::cache(i, s);
        }
        hub.update(app, i, |v| {
            if let Some(s) = snapshot {
                v.snapshot = s;
            } else if v.snapshot.source != "none" {
                v.snapshot.source = "cache".into();
            }
            v.status = status;
            v.busy = false;
            v.next_ms = now_ms() + wait as i64 * 1000;
        });
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wallet_refresh_is_coalesced_and_respects_backoff() {
        let last = Instant::now();
        let time = |s| last + Duration::from_secs(s);
        assert_eq!(wallet_due(time(1), time(120), last, 0), time(20));
        assert_eq!(wallet_due(time(40), time(120), last, 0), time(43));
        assert_eq!(wallet_due(time(41), time(43), last, 0), time(43));
        assert_eq!(wallet_due(time(41), time(120), last, 2), time(120));
    }
    #[test]
    fn honors_rate_limits_and_backoff() {
        assert_eq!(
            retry_seconds(1, &Failure("rate-limited", Some(500)), 0, 60),
            500
        );
        assert_eq!(
            retry_seconds(1, &Failure("waiting-statusline", None), 0, 30),
            30
        );
        assert_eq!(retry_seconds(0, &Failure("disconnected", None), 30, 30), 30);
    }
}
