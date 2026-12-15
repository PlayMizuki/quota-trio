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

/// One quota bucket: `{"utilization": 0-100, "resets_at": "..."}`.
pub fn normalize_window(value: &Value, kind: &str, duration_mins: u64) -> Option<QuotaWindow> {
    let used = value
        .get("used_percentage")
        .or_else(|| value.get("utilization"))
        .or_else(|| value.get("used_percent"))
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())?;
    Some(QuotaWindow {
        kind: kind.into(),
        used_percent: Some(used),
        remaining_percent: Some((100.0 - used).clamp(0.0, 100.0)),
        resets_at_ms: reset_ms(value.get("resets_at").or_else(|| value.get("resetsAt"))),
        window_duration_mins: Some(duration_mins),
    })
}

pub fn parse_usage_response(response: &Value, now_ms: i64) -> Option<QuotaSnapshot> {
    let bucket = |name: &str, kind: &str, minutes: u64| {
        response
            .get(name)
            .filter(|v| v.is_object())
            .and_then(|v| normalize_window(v, kind, minutes))
    };
    let snapshot = QuotaSnapshot {
        five_hour: bucket("five_hour", "five-hour", 300),
        long_window: bucket("seven_day", "weekly", 10080),
        extra: [
            ("seven_day_opus", "weekly-opus"),
            ("seven_day_sonnet", "weekly-sonnet"),
        ]
        .into_iter()
        .filter_map(|(name, kind)| bucket(name, kind, 10080))
        .collect(),
        source: "api".into(),
        observed_at_ms: Some(now_ms),
        received_at_ms: Some(now_ms),
        source_file: None,
        wallets: Vec::new(),
    };
    (snapshot.five_hour.is_some() || snapshot.long_window.is_some()).then_some(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quota::should_replace;
    use serde_json::json;

    #[test]
    fn utilization_becomes_remaining() {
        let value = normalize_window(
            &json!({"utilization":32.0,"resets_at":null}),
            "five-hour",
            300,
        )
        .unwrap();
        assert_eq!(value.remaining_percent, Some(68.0));
        assert_eq!(value.resets_at_ms, None);
    }
    #[test]
    fn over_limit_is_clamped() {
        let value = normalize_window(&json!({"utilization":140}), "weekly", 10080).unwrap();
        assert_eq!(value.remaining_percent, Some(0.0));
    }
    #[test]
    fn missing_utilization_is_skipped() {
        assert!(normalize_window(&json!({"resets_at":null}), "weekly", 10080).is_none());
    }
    #[test]
    fn rfc3339_reset_parses() {
        let value = normalize_window(
            &json!({"utilization":1,"resets_at":"2026-10-25T12:00:00.123+00:00"}),
            "five-hour",
            300,
        )
        .unwrap();
        assert_eq!(
            value.resets_at_ms,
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
    fn full_response_parses() {
        let response = json!({
            "five_hour":{"utilization":25.0,"resets_at":"2026-10-25T12:00:00Z"},
            "seven_day":{"utilization":50.0,"resets_at":"2026-10-30T12:00:00Z"},
            "seven_day_opus":null,
            "seven_day_sonnet":{"utilization":10.0,"resets_at":"2026-10-30T12:00:00Z"},
            "extra_usage":{"is_enabled":false}
        });
        let result = parse_usage_response(&response, 99).unwrap();
        assert_eq!(result.source, "api");
        assert_eq!(result.five_hour.unwrap().remaining_percent, Some(75.0));
        let weekly = result.long_window.unwrap();
        assert_eq!(weekly.kind, "weekly");
        assert_eq!(weekly.remaining_percent, Some(50.0));
        assert_eq!(result.extra.len(), 1);
        assert_eq!(result.extra[0].kind, "weekly-sonnet");
    }
    #[test]
    fn empty_response_is_none() {
        assert!(parse_usage_response(&json!({"five_hour":null,"seven_day":null}), 1).is_none());
        assert!(parse_usage_response(&json!({}), 1).is_none());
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
