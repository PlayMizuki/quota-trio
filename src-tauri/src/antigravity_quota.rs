use crate::quota::{QuotaSnapshot, QuotaWindow};
use chrono::DateTime;
use serde_json::Value;
/// Seconds, milliseconds or an RFC 3339 string; null means "no active window".
fn reset_ms(value: Option<&Value>) -> Option<i64> {
    match value? {
        Value::String(text) => DateTime::parse_from_rfc3339(text)
            .ok()
            .map(|value| value.timestamp_millis()),
        Value::Number(number) => number
            .as_f64()
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|v| {
                if v < 1e12 {
                    (v * 1000.0) as i64
                } else {
                    v as i64
                }
            }),
        _ => None,
    }
}

fn bucket_window(bucket: &Value, kind: &str, duration_mins: u64) -> Option<QuotaWindow> {
    let fraction = bucket
        .get("remainingFraction")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())?;
    let remaining = (fraction * 100.0).clamp(0.0, 100.0);
    Some(QuotaWindow {
        kind: kind.into(),
        used_percent: Some(100.0 - remaining),
        remaining_percent: Some(remaining),
        resets_at_ms: reset_ms(bucket.get("resetTime")),
        window_duration_mins: Some(duration_mins),
    })
}

fn window_minutes(bucket: &Value) -> u64 {
    match bucket.get("window").and_then(Value::as_str) {
        Some("5h") => 300,
        Some("weekly") => 10080,
        _ => 0,
    }
}

/// `RetrieveUserQuotaSummary` response: `response.groups[].buckets[]`
/// (a bare `{"groups":[...]}` body is accepted too).
pub fn parse_summary_response(response: &Value, now_ms: i64) -> Option<QuotaSnapshot> {
    let root = response.get("response").unwrap_or(response);
    let groups = root.get("groups").and_then(Value::as_array)?;

    let mut snapshot = QuotaSnapshot {
        source: "api".into(),
        observed_at_ms: Some(now_ms),
        received_at_ms: Some(now_ms),
        ..Default::default()
    };
    for bucket in groups
        .iter()
        .filter_map(|g| g.get("buckets")?.as_array())
        .flatten()
    {
        let id = bucket
            .get("bucketId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if !id.starts_with("gemini-") {
            continue;
        }
        match window_minutes(bucket) {
            300 if snapshot.five_hour.is_none() => {
                snapshot.five_hour = bucket_window(bucket, "five-hour", 300)
            }
            10080 if snapshot.long_window.is_none() => {
                snapshot.long_window = bucket_window(bucket, "weekly", 10080)
            }
            _ => {}
        }
    }
    (snapshot.five_hour.is_some() || snapshot.long_window.is_some()).then_some(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quota::should_replace;
    use serde_json::json;

    const FIXTURE: &str = include_str!("fixtures/summary.json");
    #[test]
    fn fixture_parses() {
        let value: Value = serde_json::from_str(FIXTURE).unwrap();
        let result = parse_summary_response(&value, 99).unwrap();
        assert_eq!(result.source, "api");
        let five = result.five_hour.unwrap();
        assert_eq!(five.kind, "five-hour");
        assert!((five.remaining_percent.unwrap() - 25.0).abs() < 0.01);
        assert!(five.resets_at_ms.is_some());
        let weekly = result.long_window.unwrap();
        assert_eq!(weekly.kind, "weekly");
        assert!((weekly.remaining_percent.unwrap() - 65.0).abs() < 0.01);
        assert!(result.extra.is_empty());
    }
    #[test]
    fn unrelated_buckets_cannot_override_gemini() {
        let data = json!({"groups":[{"buckets":[
            {"bucketId":"gemini-5h","window":"5h","remainingFraction":0.55},
            {"bucketId":"3p-5h","window":"5h","remainingFraction":0.22},
            {"bucketId":"3p-weekly","window":"weekly","remainingFraction":0.9}
        ]}]});
        let s = parse_summary_response(&data, 1).unwrap();
        assert_eq!(s.five_hour.unwrap().remaining_percent.unwrap().round(), 55.);
        assert!(s.long_window.is_none() && s.extra.is_empty());
    }
    #[test]
    fn rfc3339_reset_parses() {
        assert_eq!(
            reset_ms(Some(&json!("2026-10-25T12:00:00.123+00:00"))),
            Some(
                DateTime::parse_from_rfc3339("2026-10-25T12:00:00Z")
                    .unwrap()
                    .timestamp_millis()
                    + 123
            )
        );
    }
    #[test]
    fn seconds_become_milliseconds() {
        assert_eq!(
            reset_ms(Some(&json!(1_788_000_000))),
            Some(1_788_000_000_000)
        );
        assert_eq!(
            reset_ms(Some(&json!(1_788_000_000_000_i64))),
            Some(1_788_000_000_000)
        );
    }
    #[test]
    fn empty_response_is_none() {
        assert!(parse_summary_response(&json!({"groups":[{"buckets":[{"window":"5h","remainingFraction":0.5,"bucketId":"3p-5h"}]}]}),1).is_none());
        assert!(parse_summary_response(&json!({"response":{"groups":[]}}), 1).is_none());
        assert!(parse_summary_response(&json!({}), 1).is_none());
    }
    #[test]
    fn live_beats_cache() {
        let live = QuotaSnapshot {
            source: "api".into(),
            ..Default::default()
        };
        let cache = QuotaSnapshot {
            source: "cache".into(),
            ..Default::default()
        };
        assert!(!should_replace(Some(&live), &cache));
        assert!(should_replace(Some(&cache), &live));
        assert!(should_replace(None, &cache));
    }
    #[test]
    fn old_cache_without_extra_deserializes() {
        let value: QuotaSnapshot = serde_json::from_str(r#"{"source":"cache"}"#).unwrap();
        assert!(value.extra.is_empty());
    }
}
