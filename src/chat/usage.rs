//! Only the selected local CLI supplies these measurements. Keep account data out of history.
use serde_json::Value;

#[derive(Debug)]
pub struct Window {
    pub name: String,
    pub used: f64,
    pub reset_at: Option<i64>,
    pub general: bool,
}

/// Only the numeric window and structured limit state cross the event channel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Signal {
    pub used: Option<f64>,
    pub warning: bool,
    pub exhausted: bool,
    pub reset_at: Option<i64>,
}

impl Signal {
    pub fn window(used: f64, reset_at: Option<i64>) -> Self {
        Self {
            used: Some(used.clamp(0., 100.)),
            warning: false,
            exhausted: used >= 100.,
            reset_at,
        }
    }
}

pub fn local_time(seconds: i64) -> Option<String> {
    let tm = super::local_time_parts(seconds)?;
    Some(format!(
        "{:02}/{:02} {:02}:{:02}",
        tm.tm_mday,
        tm.tm_mon + 1,
        tm.tm_hour,
        tm.tm_min
    ))
}

fn percent(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite() && *n >= 0.)
}
fn reset_from_timestamp(stamp: &str) -> Option<i64> {
    // The RFC 3339 parser also handles fractional seconds and numeric offsets.
    let parsed = stamp.parse::<toml_edit::Datetime>().ok()?;
    let date = parsed.date?;
    let time = parsed.time?;
    let offset = match parsed.offset? {
        toml_edit::Offset::Z => 0,
        toml_edit::Offset::Custom { minutes } => i64::from(minutes) * 60,
    };
    // timegm uses the civil time fields and ignores the process time zone.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    tm.tm_year = i32::from(date.year) - 1900;
    tm.tm_mon = i32::from(date.month) - 1;
    tm.tm_mday = date.day.into();
    tm.tm_hour = time.hour.into();
    tm.tm_min = time.minute.into();
    tm.tm_sec = time.second?.into();
    Some(unsafe { libc::timegm(&mut tm) } - offset)
}
fn duration(v: &Value, fallback: &str) -> String {
    match v.as_i64() {
        Some(n) if n > 0 && n % 1440 == 0 => format!("{} d", n / 1440),
        Some(n) if n > 0 && n % 60 == 0 => format!("{} h", n / 60),
        Some(n) if n > 0 => format!("{n} min"),
        _ => fallback.into(),
    }
}

pub fn codex(v: &Value) -> Vec<Window> {
    let mut rows = Vec::new();
    let mut add = |id: &str, bucket: &Value, general: bool| {
        let name = bucket["limitName"]
            .as_str()
            .filter(|v| !v.is_empty())
            .or(bucket["limitId"].as_str())
            .unwrap_or(id);
        for (key, fallback) in [("primary", "Principal"), ("secondary", "Secundária")] {
            let w = &bucket[key];
            if let Some(used) = percent(&w["usedPercent"]) {
                rows.push(Window {
                    name: format!(
                        "{} · {}",
                        super::activity::short(name),
                        duration(&w["windowDurationMins"], fallback)
                    ),
                    used,
                    reset_at: w["resetsAt"].as_i64(),
                    general,
                });
            }
        }
    };
    if let Some(buckets) = v["rateLimitsByLimitId"].as_object() {
        for (id, bucket) in buckets.iter().take(64) {
            add(id, bucket, id == "codex");
        }
    }
    let default = &v["rateLimits"];
    let default_id = default["limitId"].as_str().unwrap_or("codex");
    if v["rateLimitsByLimitId"].get(default_id).is_none() {
        add(default_id, default, default_id == "codex");
    }
    rows
}

pub fn claude(v: &Value) -> Vec<Window> {
    if v["rate_limits_available"] == false {
        return vec![];
    }
    let limits = &v["rate_limits"];
    let mut rows = Vec::new();
    let mut add = |name: &str, w: &Value, general: bool| {
        if let Some(used) = percent(&w["utilization"]) {
            rows.push(Window {
                name: super::activity::short(name),
                used,
                reset_at: w["resets_at"].as_str().and_then(reset_from_timestamp),
                general,
            });
        }
    };
    for (key, name) in [
        ("five_hour", "5 h"),
        ("seven_day", "7 d"),
        ("seven_day_opus", "Opus · 7 d"),
        ("seven_day_sonnet", "Sonnet · 7 d"),
        ("seven_day_oauth_apps", "Aplicativos OAuth · 7 d"),
    ] {
        add(name, &limits[key], matches!(key, "five_hour" | "seven_day"));
    }
    if let Some(models) = limits["model_scoped"].as_array() {
        for w in models.iter().take(64) {
            if let Some(name) = w["display_name"].as_str() {
                add(&format!("{name} · 7 d"), w, false);
            }
        }
    }
    rows
}

pub fn codex_signal(bucket: &Value) -> Option<Signal> {
    if !bucket.is_object() {
        return None;
    }
    if bucket["limitId"].as_str().is_some_and(|id| id != "codex") {
        // The worker may receive updates for a bucket unrelated to its model.
        return None;
    }
    let now = super::now_timestamp();
    let strongest = ["primary", "secondary"]
        .into_iter()
        .filter_map(|key| {
            let window = &bucket[key];
            let reset_at = window["resetsAt"].as_i64();
            let used = percent(&window["usedPercent"])?;
            reset_at
                .zip(now)
                .is_none_or(|(reset, now)| reset > now)
                .then_some((used, reset_at))
        })
        .max_by(|a, b| a.0.total_cmp(&b.0));
    let reached = matches!(
        bucket["rateLimitReachedType"].as_str(),
        Some(
            "rate_limit_reached"
                | "workspace_owner_credits_depleted"
                | "workspace_member_credits_depleted"
                | "workspace_owner_usage_limit_reached"
                | "workspace_member_usage_limit_reached"
        )
    ) || bucket["spendControlReached"] == true;
    if let Some((used, reset_at)) = strongest {
        let mut signal = Signal::window(used, reset_at);
        signal.exhausted |= reached;
        Some(signal)
    } else {
        reached.then_some(Signal {
            used: None,
            warning: false,
            exhausted: true,
            reset_at: None,
        })
    }
}

pub fn claude_signal(info: &Value) -> Option<Signal> {
    let status = info["status"].as_str()?;
    if !matches!(status, "allowed" | "allowed_warning" | "rejected") {
        return None;
    }
    Some(Signal {
        // The stream event reports a fraction. The voluntary read uses percent.
        used: percent(&info["utilization"])
            .filter(|n| *n <= 1.)
            .map(|n| n * 100.),
        warning: status == "allowed_warning",
        exhausted: status == "rejected",
        reset_at: info["resetsAt"]
            .as_i64()
            .or_else(|| info["resets_at"].as_i64()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn renewal_offsets_are_converted_to_the_same_local_time() {
        let epoch = Some(1);
        assert_eq!(reset_from_timestamp("1970-01-01T00:00:01.300Z"), epoch);
        assert_eq!(reset_from_timestamp("1969-12-31T21:00:01-03:00"), epoch);
        assert!(reset_from_timestamp("1970-01-01T00:00:01").is_none());
    }
    #[test]
    fn windows_belong_to_the_bucket_and_zero_is_a_valid_measurement() {
        let bucket = json!({"limitId":"codex","primary":{"usedPercent":0,"windowDurationMins":300},"secondary":{"usedPercent":72,"windowDurationMins":10080}});
        let data = json!({"rateLimits":bucket,"rateLimitsByLimitId":{"codex":bucket,"extra":{"primary":{"windowDurationMins":300}}}});
        let rows = codex(&data);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "codex · 5 h");
        assert_eq!(rows[0].used, 0.);
        assert_eq!(rows[1].name, "codex · 7 d");
        assert!(codex(&json!({})).is_empty());
    }
    #[test]
    fn claude_usage_is_a_percentage_and_unknown_is_not_zero() {
        let r = claude(
            &json!({"rate_limits_available":true,"rate_limits":{"five_hour":{"utilization":0.8},"seven_day":{"utilization":null},"model_scoped":[{"display_name":"Modelo","utilization":30}]}}),
        );
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].used, 0.8);
        assert!(r[0].general && !r[1].general);
        assert!(claude(&json!({"rate_limits_available":false})).is_empty());
    }

    #[test]
    fn codex_signals_exclude_other_buckets_and_account_details() {
        assert!(codex_signal(&json!({})).is_none());
        assert!(
            codex_signal(&json!({
                "limitId": "other_model", "primary": {"usedPercent": 100}
            }))
            .is_none()
        );
        let signal = codex_signal(&json!({
            "rateLimitReachedType":"rate_limit_reached",
            "credits": {"balance":"25"}, "planType":"business",
        }))
        .unwrap();
        assert!(signal.exhausted && !signal.warning && signal.used.is_none());
        let signal = codex_signal(&json!({
            "primary": {"usedPercent": 110, "resetsAt": 1},
            "secondary": {"usedPercent": 89}
        }))
        .unwrap();
        assert_eq!(signal, Signal::window(89., None));
    }

    #[test]
    fn claude_events_use_a_fraction_and_only_explicit_statuses() {
        let signal = claude_signal(&json!({
            "status":"allowed_warning", "utilization":0.93, "resetsAt":123
        }))
        .unwrap();
        assert_eq!(signal.used, Some(93.));
        assert!(signal.warning && !signal.exhausted);
        assert_eq!(signal.reset_at, Some(123));
        assert!(
            claude_signal(&json!({"status":"allowed", "utilization": 95}))
                .unwrap()
                .used
                .is_none()
        );
        assert!(claude_signal(&json!({"message":"Rate limit exceeded"})).is_none());
    }
}
