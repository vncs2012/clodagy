//! Host totals only, sampled by the HTTP thread when the dashboard is visible.
use serde_json::{Value, json};
use std::{
    fs,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Sampler {
    sample: Option<(Instant, Value)>,
    cpu: Option<(u64, u64)>,
}

impl Sampler {
    pub(super) fn read(&mut self) -> Value {
        if let Some((time, data)) = &self.sample
            && time.elapsed() < Duration::from_secs(2)
        {
            return data.clone();
        }
        let counters = fs::read_to_string("/proc/stat")
            .ok()
            .and_then(|s| cpu_ticks(&s));
        let usage = self
            .cpu
            .zip(counters)
            .and_then(|(old, new)| utilization(old, new));
        self.cpu = counters;
        let stats = fs::read_to_string("/proc/meminfo").unwrap_or_default();
        let data = json!({
            "cpu": usage,
            "memory": memory(&stats, "MemTotal:", "MemAvailable:"),
            "swap": memory(&stats, "SwapTotal:", "SwapFree:"),
        });
        self.sample = Some((Instant::now(), data.clone()));
        data
    }
}

fn cpu_ticks(stats: &str) -> Option<(u64, u64)> {
    let mut fields = stats.lines().next()?.split_whitespace();
    if fields.next()? != "cpu" {
        return None;
    }
    // Guest time is already included in user and nice.
    let mut ticks = [0u64; 8];
    for tick in &mut ticks {
        *tick = fields.next()?.parse().ok()?;
    }
    let idle = ticks[3].checked_add(ticks[4])?;
    Some((ticks.into_iter().try_fold(0u64, u64::checked_add)?, idle))
}

fn utilization((total, idle): (u64, u64), (next, rest): (u64, u64)) -> Option<u64> {
    let delta = next.checked_sub(total)?;
    let active = delta.checked_sub(rest.checked_sub(idle)?)?;
    active.checked_mul(100)?.checked_div(delta)
}

fn memory(text: &str, total: &str, available: &str) -> Option<Value> {
    let kib = |label: &str| {
        text.lines().find_map(|line| {
            let mut values = line.strip_prefix(label)?.split_whitespace();
            let amount = values.next()?.parse::<u64>().ok()?;
            (values.next() == Some("kB")).then_some(amount)
        })
    };
    let total = kib(total)?;
    let used = total.checked_sub(kib(available)?)?;
    Some(json!({"usedMiB":used / 1024,"totalMiB":total / 1024}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_is_a_delta_and_never_counts_guests_twice() {
        let line = "cpu  20 5 10 55 5 2 2 1 8 2\ncpu0 1 2";
        assert_eq!(cpu_ticks(line), Some((100, 60)));
        assert_eq!(utilization((100, 60), (200, 140)), Some(20));
        assert_eq!(utilization((100, 60), (100, 60)), None);
        assert_eq!(utilization((100, 60), (80, 40)), None);
        assert_eq!(cpu_ticks("cpu 0"), None);
    }

    #[test]
    fn ram_uses_available_memory_and_reports_missing_values() {
        let text = "MemTotal: 8192 kB\nMemFree: 10 kB\nMemAvailable: 3072 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB";
        assert_eq!(
            memory(text, "MemTotal:", "MemAvailable:"),
            Some(json!({"usedMiB":5,"totalMiB":8}))
        );
        assert_eq!(
            memory(text, "SwapTotal:", "SwapFree:"),
            Some(json!({"usedMiB":0,"totalMiB":0}))
        );
        assert_eq!(memory(text, "SwapFree:", "Missing:"), None);
    }
}
