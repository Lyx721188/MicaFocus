use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const DAY: u32 = 86_400;

/// Local civil time drives the weekly schedule. Elapsed time drives manual sessions.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    pub weekday: u8, // Monday = 0
    pub local_seconds: u32,
    pub uptime_ms: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    pub minutes: u16,
    pub schedule: Schedule,
    pub allowed: BTreeSet<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            minutes: 25,
            schedule: Schedule::default(),
            allowed: BTreeSet::new(),
        }
    }
}

impl Settings {
    pub fn normalize(&mut self) {
        self.minutes = self.minutes.clamp(1, 480);
        if self.schedule.validate().is_err() {
            self.schedule = Schedule::default();
        }
        self.allowed = self.allowed.iter().filter_map(|s| exe_name(s)).collect();
    }
}

pub fn exe_name(path: &str) -> Option<String> {
    let name = path.rsplit(['/', '\\']).next()?.trim().to_lowercase();
    (name.len() > 4 && name.ends_with(".exe") && !name.contains(['*', '?', ':', '"', '\0']))
        .then_some(name)
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Schedule {
    pub enabled: bool,
    /// Bit 0 is Monday. A night session belongs to its start day.
    pub days: u8,
    pub start: u16,
    pub end: u16,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            enabled: false,
            days: 0b001_1111,
            start: 9 * 60,
            end: 10 * 60,
        }
    }
}

impl Schedule {
    pub fn validate(self) -> Result<(), &'static str> {
        if self.start >= 1440 || self.end >= 1440 || self.start == self.end {
            return Err("请设置不同的开始和结束时间");
        }
        if self.days & 0x7f == 0 || self.days > 0x7f {
            return Err("请至少选择一天");
        }
        Ok(())
    }

    fn active(self, now: Now) -> Option<Session> {
        if !self.enabled || self.validate().is_err() {
            return None;
        }
        let start = self.start as u32 * 60;
        let end = self.end as u32 * 60;
        let duration = (end + DAY - start) % DAY;
        let elapsed = (now.local_seconds + DAY - start) % DAY;
        let weekday = if now.local_seconds < start {
            (now.weekday + 6) % 7
        } else {
            now.weekday
        };
        if elapsed >= duration || self.days & (1 << weekday) == 0 {
            return None;
        }
        Some(Session {
            seconds: duration - elapsed,
            duration,
            scheduled: true,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Session {
    pub seconds: u32,
    pub duration: u32,
    pub scheduled: bool,
}

#[derive(Default)]
pub struct Timer {
    manual: Option<(u64, u32)>,
    skip_until_ms: Option<u64>,
}

impl Timer {
    pub fn start(&mut self, now: Now, minutes: u16) {
        let duration = minutes.clamp(1, 480) as u32 * 60;
        self.manual = Some((now.uptime_ms + duration as u64 * 1000, duration));
    }

    /// Ending an overlapping manual session also skips the current schedule occurrence.
    pub fn stop(&mut self, now: Now, schedule: Schedule) {
        self.manual = None;
        self.skip_until_ms = schedule
            .active(now)
            .map(|s| now.uptime_ms + s.seconds as u64 * 1000);
    }

    pub fn resume_schedule(&mut self) {
        self.skip_until_ms = None;
    }

    pub fn skipping(&self) -> bool {
        self.skip_until_ms.is_some()
    }

    pub fn current(&mut self, now: Now, schedule: Schedule) -> Option<Session> {
        let scheduled = schedule.active(now);
        if scheduled.is_none() || self.skip_until_ms.is_some_and(|t| t <= now.uptime_ms) {
            self.skip_until_ms = None;
        }
        let scheduled = scheduled.filter(|_| !self.skipping());
        if let Some((end, duration)) = self.manual {
            if end > now.uptime_ms {
                let seconds = (end - now.uptime_ms).div_ceil(1000) as u32;
                // Show the true end of the combined interval when the two overlap.
                return Some(
                    scheduled
                        .filter(|s| s.seconds > seconds)
                        .unwrap_or(Session {
                            seconds,
                            duration,
                            scheduled: false,
                        }),
                );
            }
            self.manual = None;
        }
        scheduled
    }
}

pub fn clock_text(total: u32) -> String {
    let mm = total / 60 % 60;
    let ss = total % 60;
    if total >= 3600 {
        format!("{}:{mm:02}:{ss:02}", total / 3600)
    } else {
        format!("{mm:02}:{ss:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WEEK: Schedule = Schedule {
        enabled: true,
        days: 31,
        start: 540,
        end: 600,
    };

    fn at(day: u8, h: u32, m: u32) -> Now {
        let local_seconds = h * 3600 + m * 60;
        Now {
            weekday: day,
            local_seconds,
            uptime_ms: (local_seconds + day as u32 * DAY) as u64 * 1000,
        }
    }

    #[test]
    fn includes_start_excludes_end_and_weekend() {
        assert!(WEEK.active(at(0, 8, 59)).is_none());
        assert_eq!(WEEK.active(at(0, 9, 0)).unwrap().seconds, 3600);
        assert!(WEEK.active(at(1, 10, 0)).is_none());
        assert!(WEEK.active(at(5, 9, 14)).is_none());
        assert!(Schedule::default().active(at(0, 9, 0)).is_none());
    }

    #[test]
    fn sunday_night_counts_monday_as_part_of_sunday() {
        let night = Schedule {
            days: 64,
            start: 1380,
            end: 90,
            ..WEEK
        };
        let s = night.active(at(0, 0, 30)).unwrap();
        assert_eq!((s.duration, s.seconds), (9000, 3600));
        assert!(night.active(at(0, 1, 30)).is_none());
        assert!(night.active(at(0, 23, 1)).is_none());
        assert!(night.active(at(6, 23, 1)).is_some());
    }

    #[test]
    fn manual_rounds_up_and_ignores_wall_clock_changes() {
        let mut t = Timer::default();
        let mut n = at(3, 15, 0);
        t.start(n, 1);
        n.local_seconds = 20 * 3600;
        n.uptime_ms += 59_999;
        assert_eq!(t.current(n, WEEK).unwrap().seconds, 1);
        n.uptime_ms += 1;
        assert!(t.current(n, WEEK).is_none());
    }

    #[test]
    fn stopping_skips_this_occurrence_even_with_overlap() {
        let mut t = Timer::default();
        t.start(at(0, 8, 55), 10);
        assert!(t.current(at(0, 9, 2), WEEK).unwrap().scheduled);
        t.stop(at(0, 9, 2), WEEK);
        assert!(t.current(at(0, 9, 3), WEEK).is_none());
        assert!(t.current(at(1, 9, 3), WEEK).is_some());
    }

    #[test]
    fn invalid_settings_do_not_create_a_whole_day_session() {
        for s in [
            Schedule { end: 540, ..WEEK },
            Schedule { days: 0, ..WEEK },
            Schedule {
                start: 1440,
                ..WEEK
            },
        ] {
            assert!(s.validate().is_err());
            assert!(s.active(at(1, 9, 0)).is_none());
        }
    }

    #[test]
    fn names_are_exact_case_insensitive_basenames() {
        assert_eq!(
            exe_name(r"C:\example\读书.EXE").as_deref(),
            Some("读书.exe")
        );
        assert_eq!(exe_name("Code.EXE"), exe_name("code.exe"));
        assert_ne!(exe_name("code.exe"), exe_name("vscode.exe"));
        assert_eq!(exe_name("*.exe"), None);
        assert_eq!(exe_name("edit.exe.lnk"), None);
    }

    #[test]
    fn old_material_preference_does_not_reset_other_settings() {
        let s: Settings = serde_json::from_str(r#"{"material":"Acrylic","minutes":45}"#).unwrap();
        assert_eq!(s.minutes, 45);
        assert!(serde_json::to_value(&s).unwrap().get("material").is_none());
    }

    #[test]
    fn config_roundtrip_and_timer_formatting() {
        let mut s = Settings::default();
        s.allowed.insert("code.exe".into());
        let data = serde_json::to_string(&s).unwrap();
        assert_eq!(s, serde_json::from_str(&data).unwrap());
        assert_eq!(clock_text(59), "00:59");
        assert_eq!(clock_text(3661), "1:01:01");
    }
}
