use crate::{antigravity_quota::parse_summary_response, quota::QuotaSnapshot};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

const SUMMARY_PATH: &str = "/exa.language_server_pb.LanguageServerService/RetrieveUserQuotaSummary";
const USER_AGENT: &str = concat!("antigravity-quota-desktop/", env!("CARGO_PKG_VERSION"));
/// Only try the newest few descriptors; the folder accumulates stale files.
const MAX_CANDIDATES: usize = 12;

#[derive(Debug, PartialEq)]
pub enum ApiError {
    /// No descriptor, or no descriptor answers: Antigravity is not running.
    NotRunning(String),
    /// 401/403 from the local language server.
    Unauthorized(String),
    Other(String),
}

impl ApiError {
    pub fn status(&self) -> &'static str {
        match self {
            Self::NotRunning(_) => "not-running",
            Self::Unauthorized(_) => "authentication-required",
            Self::Other(_) => "error",
        }
    }
}

/// `custom` (settings) -> `~/.gemini/antigravity`.
pub fn data_dir(custom: Option<&str>) -> PathBuf {
    custom.map(PathBuf::from).unwrap_or_else(|| {
        dirs::home_dir()
            .unwrap_or_default()
            .join(".gemini")
            .join("antigravity")
    })
}

pub fn daemon_dir(dir: &Path) -> PathBuf {
    dir.join("daemon")
}

#[derive(Clone, Debug, PartialEq)]
pub struct Descriptor {
    pub path: PathBuf,
    pub http_port: u16,
    pub csrf_token: String,
}

pub fn parse_descriptor(text: &str, path: &Path) -> Option<Descriptor> {
    let value: Value = serde_json::from_str(text).ok()?;
    let port = u16::try_from(value.get("httpPort")?.as_u64()?)
        .ok()
        .filter(|p| *p != 0)?;
    let token = value
        .get("csrfToken")?
        .as_str()
        .filter(|t| !t.is_empty())?
        .to_owned();
    Some(Descriptor {
        path: path.to_path_buf(),
        http_port: port,
        csrf_token: token,
    })
}

/// `hub_*.json` descriptors, newest-modified first.
pub fn list_descriptors(dir: &Path) -> Vec<Descriptor> {
    let Ok(entries) = fs::read_dir(daemon_dir(dir)) else {
        return Vec::new();
    };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.starts_with("hub_") && name.ends_with(".json")
        })
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .collect();
    files.sort_by_key(|a| std::cmp::Reverse(a.0));
    files
        .into_iter()
        .take(MAX_CANDIDATES)
        .filter_map(|(_, path)| parse_descriptor(&fs::read_to_string(&path).ok()?, &path))
        .collect()
}

pub struct Client {
    agent: ureq::Agent,
}

impl Client {
    /// Talks to 127.0.0.1 only, so no proxy is ever configured.
    pub fn new() -> Self {
        let agent = ureq::AgentBuilder::new()
            .try_proxy_from_env(false)
            .redirects(0)
            .timeout_connect(Duration::from_secs(3))
            .timeout(Duration::from_secs(3))
            .user_agent(USER_AGENT)
            .build();
        Self { agent }
    }

    fn query(&self, descriptor: &Descriptor) -> Result<Value, ApiError> {
        let url = format!("http://127.0.0.1:{}{SUMMARY_PATH}", descriptor.http_port);
        let body = json!({"metadata":{"ideName":"antigravity","extensionName":"antigravity","locale":"en"}});
        match self
            .agent
            .post(&url)
            .set("Content-Type", "application/json")
            .set("Connect-Protocol-Version", "1")
            .set("x-codeium-csrf-token", &descriptor.csrf_token)
            .send_json(body)
        {
            Ok(response) => response
                .into_json()
                .map_err(|e| ApiError::Other(format!("Invalid response: {e}"))),
            Err(ureq::Error::Status(code, _)) if code == 401 || code == 403 => Err(
                ApiError::Unauthorized(format!("Antigravity rejected the request (HTTP {code})")),
            ),
            Err(ureq::Error::Status(code, _)) => {
                Err(ApiError::Other(format!("Antigravity returned HTTP {code}")))
            }
            Err(error) => Err(ApiError::NotRunning(error.to_string())),
        }
    }

    /// Returns the snapshot and the descriptor path that answered.
    pub fn read_usage(
        &self,
        dir: &Path,
        now_ms: i64,
    ) -> Result<(QuotaSnapshot, PathBuf), ApiError> {
        let candidates = list_descriptors(dir);
        if candidates.is_empty() {
            return Err(not_running());
        }
        let mut last_other = None;
        for candidate in &candidates {
            match self.query(candidate) {
                Ok(value) => {
                    let mut snapshot = parse_summary_response(&value, now_ms).ok_or_else(|| {
                        ApiError::Other("Quota summary contained no 5-hour or weekly window".into())
                    })?;
                    snapshot.source_file = Some(candidate.path.to_string_lossy().into_owned());
                    return Ok((snapshot, candidate.path.clone()));
                }
                Err(ApiError::NotRunning(_)) => {}
                Err(error) => last_other = Some(error),
            }
        }
        Err(last_other.unwrap_or_else(not_running))
    }
}

fn not_running() -> ApiError {
    ApiError::NotRunning("Antigravity 未运行（打开 Antigravity 后自动连接）/ Antigravity is not running (connects automatically once opened)".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_parses() {
        let text = r#"{"pid":55012,"httpPort":59694,"httpsPort":59693,"lsVersion":"2.36.0","csrfToken":"abc"}"#;
        let d = parse_descriptor(text, Path::new("hub_1.json")).unwrap();
        assert_eq!(d.http_port, 59694);
        assert_eq!(d.csrf_token, "abc");
    }
    #[test]
    fn bad_descriptor_is_skipped() {
        assert!(parse_descriptor(r#"{"httpPort":0,"csrfToken":"x"}"#, Path::new("a")).is_none());
        assert!(parse_descriptor(r#"{"httpPort":1}"#, Path::new("a")).is_none());
        assert!(parse_descriptor("nope", Path::new("a")).is_none());
    }
    #[test]
    fn missing_dir_is_not_running() {
        let client = Client::new();
        let result = client.read_usage(Path::new("Z:/definitely/missing"), 0);
        assert_eq!(result.unwrap_err().status(), "not-running");
    }
}
