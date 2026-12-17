//! Persistent schedules and local calendar calculations.
use crate::{
    agents::{Agent, Catalog},
    chat::{Adapter, MAX_PROMPT_BYTES},
    team::{MAX_TEXT, Template},
};
use serde::{Deserialize, Serialize};
use std::{
    mem::MaybeUninit,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

pub const MAX_SCHEDULES: usize = 32;
pub const MAX_HISTORY: usize = 12;
pub const MAX_NAME: usize = 64;
pub const MAX_INTERVAL_MINUTES: u32 = 525_600;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    pub id: u64,
    pub name: String,
    pub target: Target,
    pub project: Option<PathBuf>,
    pub recurrence: Recurrence,
    #[serde(default)]
    pub permission: Permission,
    #[serde(default)]
    pub paused: bool,
    pub next_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<Run>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Task {
        agent: String,
        prompt: String,
    },
    Team {
        template: Box<Template>,
        goal: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Recurrence {
    Once {
        at: i64,
    },
    Interval {
        minutes: u32,
    },
    Daily {
        hour: u8,
        minute: u8,
    },
    /// The Linux calendar numbers Sundays as zero.
    Weekly {
        weekday: u8,
        hour: u8,
        minute: u8,
    },
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Permission {
    #[default]
    Confirm,
    Automatic,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub at: i64,
    pub status: String,
    pub task: Option<u64>,
}

pub fn supports_agent(agent: &Agent) -> bool {
    agent.family != "opencode" && Adapter::for_agent(agent).is_some()
}

impl Target {
    pub fn agents(&self) -> impl Iterator<Item = &str> {
        let (task, steps): (Option<&str>, &[_]) = match self {
            Self::Task { agent, .. } => (Some(agent), &[]),
            Self::Team { template, .. } => (None, &template.steps),
        };
        task.into_iter()
            .chain(steps.iter().map(|step| step.agent.as_str()))
    }
}

impl Schedule {
    pub fn validate(&self) -> Result<(), String> {
        if self.name.trim().is_empty() || self.name.chars().count() > MAX_NAME {
            return Err(format!(
                "Dê um nome ao agendamento com até {MAX_NAME} caracteres."
            ));
        }
        if self
            .project
            .as_ref()
            .is_some_and(|path| !path.is_absolute())
        {
            return Err("Escolha um projeto local.".into());
        }
        match &self.target {
            Target::Task { agent, prompt } => {
                if agent.trim().is_empty() {
                    return Err("Escolha um perfil de conversa local.".into());
                }
                if prompt.trim().is_empty() || prompt.len() > MAX_PROMPT_BYTES {
                    return Err(format!(
                        "Escreva uma mensagem de até {MAX_PROMPT_BYTES} bytes."
                    ));
                }
            }
            Target::Team { template, goal } => {
                template.validate()?;
                if goal.trim().is_empty() || goal.chars().count() > MAX_TEXT {
                    return Err(format!("Escreva um objetivo de até {MAX_TEXT} caracteres."));
                }
            }
        }
        if !self.recurrence.is_valid() {
            return Err("Revise a data, a hora ou a frequência do agendamento.".into());
        }
        Ok(())
    }

    pub fn validate_target(&self, catalog: &Catalog) -> Result<(), String> {
        for id in self.target.agents() {
            let Some(agent) = catalog
                .agents
                .iter()
                .find(|agent| agent.id == id && supports_agent(agent))
            else {
                return Err(format!(
                    "O perfil de conversa local «{id}» está indisponível."
                ));
            };
            if self.project.is_none() && agent.family == "claude" {
                return Err("Escolha um projeto local para usar o Claude Code.".into());
            }
        }
        Ok(())
    }

    pub fn record(&mut self, run: Run) {
        self.history.insert(0, run);
        self.history.truncate(MAX_HISTORY);
    }
}

impl Recurrence {
    fn is_valid(self) -> bool {
        match self {
            Self::Once { at } => {
                local_parts(at).is_some_and(|parts| (1970..=9999).contains(&parts.0))
            }
            Self::Interval { minutes } => (1..=MAX_INTERVAL_MINUTES).contains(&minutes),
            Self::Daily { hour, minute } => valid_time(hour, minute),
            Self::Weekly {
                weekday,
                hour,
                minute,
            } => weekday < 7 && valid_time(hour, minute),
        }
    }

    /// Find the first occurrence strictly after the supplied instant. A clock
    /// time skipped by a DST change is omitted; a repeated time occurs once.
    pub fn next_after(self, instant: i64) -> Option<i64> {
        if !self.is_valid() {
            return None;
        }
        match self {
            Self::Once { at } => (at > instant).then_some(at),
            Self::Interval { minutes } => instant.checked_add(i64::from(minutes) * 60),
            Self::Daily { hour, minute } => next_calendar(instant, None, hour, minute),
            Self::Weekly {
                weekday,
                hour,
                minute,
            } => next_calendar(instant, Some(weekday), hour, minute),
        }
    }
}

fn valid_time(hour: u8, minute: u8) -> bool {
    hour < 24 && minute < 60
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs() as i64)
}

fn local_time(at: i64) -> Option<libc::tm> {
    let mut result = MaybeUninit::<libc::tm>::uninit();
    // localtime_r writes a complete tm on success.
    unsafe {
        let result_ptr = libc::localtime_r(&at, result.as_mut_ptr());
        (!result_ptr.is_null()).then(|| result.assume_init())
    }
}

// (year, month, day, hour, minute)
pub fn local_parts(at: i64) -> Option<(i32, u8, u8, u8, u8)> {
    calendar_parts(&local_time(at)?)
}

fn calendar_parts(tm: &libc::tm) -> Option<(i32, u8, u8, u8, u8)> {
    Some((
        tm.tm_year.checked_add(1900)?,
        (tm.tm_mon + 1) as u8,
        tm.tm_mday as u8,
        tm.tm_hour as u8,
        tm.tm_min as u8,
    ))
}

pub fn format_local(at: i64) -> String {
    local_parts(at).map_or_else(
        || "Horário indisponível".into(),
        |(year, month, day, hour, minute)| {
            format!("{day:02}/{month:02}/{year:04} às {hour:02}:{minute:02}")
        },
    )
}

fn wall_time(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> libc::tm {
    libc::tm {
        tm_sec: 0,
        tm_min: i32::from(minute),
        tm_hour: i32::from(hour),
        tm_mday: i32::from(day),
        tm_mon: i32::from(month) - 1,
        tm_year: year - 1900,
        tm_wday: 0,
        tm_yday: 0,
        tm_isdst: -1,
        tm_gmtoff: 0,
        tm_zone: std::ptr::null(),
    }
}

/// Convert an exact local calendar minute. Choose the earlier instant if the
/// clock repeats this minute, and reject nonexistent dates or clock times.
pub fn local_timestamp(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> Option<i64> {
    if !(1970..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || !valid_time(hour, minute)
    {
        return None;
    }
    [-1, 0, 1]
        .into_iter()
        .filter_map(|is_dst| {
            let mut tm = wall_time(year, month, day, hour, minute);
            tm.tm_isdst = is_dst;
            // mktime normalizes invalid input, so require an exact round trip.
            let at = unsafe { libc::mktime(&mut tm) };
            local_time(at)
                .is_some_and(|tm| {
                    tm.tm_sec == 0 && calendar_parts(&tm) == Some((year, month, day, hour, minute))
                })
                .then_some(at)
        })
        .min()
}

fn next_calendar(instant: i64, weekday: Option<u8>, hour: u8, minute: u8) -> Option<i64> {
    let (year, month, day, _, _) = local_parts(instant)?;
    if !(1970..=9999).contains(&year) {
        return None;
    }
    // Use noon to advance calendar dates across DST, and look across two weeks
    // so a weekly occurrence skipped by the clock can reach the following week.
    (0..=14).find_map(|offset| {
        let mut date = wall_time(year, month, day + offset, 12, 0);
        let noon = unsafe { libc::mktime(&mut date) };
        let (year, month, day, _, _) = local_parts(noon)?;
        if weekday.is_some_and(|weekday| i32::from(weekday) != date.tm_wday) {
            return None;
        }
        local_timestamp(year, month, day, hour, minute).filter(|&at| at > instant)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_time_and_interval_only_return_future_instants() {
        let at = local_timestamp(2040, 1, 15, 9, 20).unwrap();
        let once = Recurrence::Once { at };
        assert_eq!(once.next_after(at - 1), Some(at));
        assert_eq!(once.next_after(at), None);
        assert_eq!(once.next_after(at + 60), None);
        assert_eq!(
            Recurrence::Interval { minutes: 15 }.next_after(at),
            Some(at + 900)
        );
        assert_eq!(Recurrence::Interval { minutes: 0 }.next_after(at), None);
        assert_eq!(
            Recurrence::Interval { minutes: 1 }.next_after(i64::MAX),
            None
        );
    }

    #[test]
    fn daily_and_weekly_rules_follow_the_local_calendar() {
        let at = local_timestamp(2040, 1, 31, 10, 30).unwrap();
        let daily = Recurrence::Daily {
            hour: 10,
            minute: 30,
        };
        assert_eq!(daily.next_after(at - 1), Some(at));
        assert_eq!(daily.next_after(at), local_timestamp(2040, 2, 1, 10, 30));
        let weekly = Recurrence::Weekly {
            weekday: local_time(at).unwrap().tm_wday as u8,
            hour: 10,
            minute: 30,
        };
        assert_eq!(weekly.next_after(at - 1), Some(at));
        assert_eq!(weekly.next_after(at), local_timestamp(2040, 2, 7, 10, 30));
    }

    #[test]
    fn local_timestamp_rejects_invalid_calendar_dates() {
        assert_eq!(local_timestamp(2041, 2, 29, 9, 0), None);
        assert_eq!(local_timestamp(2040, 1, 1, 24, 0), None);
        let leap_day = local_timestamp(2040, 2, 29, 9, 0).unwrap();
        assert_eq!(format_local(leap_day), "29/02/2040 às 09:00");
    }

    #[test]
    fn daylight_saving_omits_gaps_and_runs_a_fold_once() {
        const ZONE: &str = "EST5EDT,M3.2.0/2,M11.1.0/2";
        // A child has its own TZ. The other test threads keep the system zone.
        if std::env::var("TZ").as_deref() != Ok(ZONE) {
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "schedule::tests::daylight_saving_omits_gaps_and_runs_a_fold_once",
                ])
                .env("TZ", ZONE)
                .output()
                .unwrap();
            assert!(
                child.status.success(),
                "{}",
                String::from_utf8_lossy(&child.stdout)
            );
            return;
        }

        let saturday = local_timestamp(2024, 3, 9, 2, 30).unwrap();
        let monday = local_timestamp(2024, 3, 11, 2, 30);
        let daily = Recurrence::Daily {
            hour: 2,
            minute: 30,
        };
        assert_eq!(local_timestamp(2024, 3, 10, 2, 30), None);
        assert_eq!(daily.next_after(saturday), monday);
        let sunday = Recurrence::Weekly {
            weekday: 0,
            hour: 2,
            minute: 30,
        };
        assert_eq!(
            sunday.next_after(saturday),
            local_timestamp(2024, 3, 17, 2, 30)
        );

        let first = local_timestamp(2024, 11, 3, 1, 30).unwrap();
        assert_eq!(local_parts(first + 3600), Some((2024, 11, 3, 1, 30)));
        assert_eq!(
            Recurrence::Daily {
                hour: 1,
                minute: 30
            }
            .next_after(first),
            local_timestamp(2024, 11, 4, 1, 30)
        );
    }

    #[test]
    fn only_the_latest_runs_survive_and_round_trip() {
        let mut schedule = Schedule {
            id: 1,
            name: "Rotina".into(),
            target: Target::Task {
                agent: "codex".into(),
                prompt: "Revise os logs.".into(),
            },
            project: None,
            recurrence: Recurrence::Interval { minutes: 10 },
            permission: Permission::Confirm,
            paused: false,
            next_at: Some(600),
            history: Vec::new(),
        };
        assert!(schedule.validate().is_ok());
        for at in 0..20 {
            schedule.record(Run {
                at,
                status: "Iniciada".into(),
                task: Some(at as u64),
            });
        }
        assert_eq!(schedule.history.len(), MAX_HISTORY);
        assert_eq!(schedule.history[0].task, Some(19));
        let serialized = serde_json::to_string(&schedule).unwrap();
        assert!(serde_json::from_str::<Schedule>(&serialized).unwrap() == schedule);
    }
}
