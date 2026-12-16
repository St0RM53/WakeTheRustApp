//! Data model and all scheduling arithmetic.
//! Alarms carry only time/date/repeat + group + label + a profile reference.
//! Everything else (sound, volume, snooze, wake-pc, ...) lives in the Profile.

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use uuid::Uuid;

pub type Id = String;
pub fn new_id() -> Id {
    Uuid::new_v4().to_string()
}

// Weekday mask bits, Monday first.
pub const MON: u8 = 1 << 0;
pub const TUE: u8 = 1 << 1;
pub const WED: u8 = 1 << 2;
pub const THU: u8 = 1 << 3;
pub const FRI: u8 = 1 << 4;
pub const SAT: u8 = 1 << 5;
pub const SUN: u8 = 1 << 6;
pub const WEEKDAYS: [(&str, u8); 7] = [
    ("Mon", MON),
    ("Tue", TUE),
    ("Wed", WED),
    ("Thu", THU),
    ("Fri", FRI),
    ("Sat", SAT),
    ("Sun", SUN),
];

pub fn weekday_bit(d: NaiveDate) -> u8 {
    // chrono: Monday = 0 .. Sunday = 6
    1u8 << (d.weekday().num_days_from_monday() as u8)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeFormat {
    #[serde(rename = "h24")]
    H24,
    #[serde(rename = "h12")]
    H12,
    #[serde(rename = "system")]
    System,
}
impl Default for TimeFormat {
    fn default() -> Self {
        TimeFormat::H24
    }
}
impl TimeFormat {
    pub fn uses_24h(self, system_uses_24h: bool) -> bool {
        match self {
            TimeFormat::H24 => true,
            TimeFormat::H12 => false,
            TimeFormat::System => system_uses_24h,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DateFormat {
    #[serde(rename = "dmy")]
    Dmy,
    #[serde(rename = "iso")]
    Iso,
    #[serde(rename = "mdy")]
    Mdy,
}
impl Default for DateFormat {
    fn default() -> Self {
        DateFormat::Dmy
    }
}
impl DateFormat {
    pub fn pattern(&self) -> &'static str {
        match self {
            DateFormat::Dmy => "%d/%m/%Y",
            DateFormat::Iso => "%Y/%m/%d",
            DateFormat::Mdy => "%m/%d/%Y",
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            DateFormat::Dmy => "dd/mm/yyyy",
            DateFormat::Iso => "yyyy/mm/dd",
            DateFormat::Mdy => "mm/dd/yyyy",
        }
    }
    pub fn format_date(&self, d: NaiveDate) -> String {
        d.format(self.pattern()).to_string()
    }
    /// Parse user-entered date text: selected format first, ISO as fallback.
    pub fn parse(&self, s: &str) -> Result<Option<NaiveDate>, String> {
        let t = s.trim();
        if t.is_empty() {
            return Ok(None);
        }
        NaiveDate::parse_from_str(t, self.pattern())
            .or_else(|_| NaiveDate::parse_from_str(t, "%Y-%m-%d"))
            .map(Some)
            .map_err(|_| format!("Invalid date '{s}' — use {}", self.label()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortMode {
    #[serde(rename = "time")]
    Time,
    #[serde(rename = "label")]
    Label,
    #[serde(rename = "next")]
    Next,
}
impl Default for SortMode {
    fn default() -> Self {
        SortMode::Time
    }
}

fn default_dark_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub time_format: TimeFormat,
    #[serde(default)]
    pub date_format: DateFormat,
    /// Sidebar light/dark switch (applies to Sidebar/Minimal palettes;
    /// the light Top Bar design always stays light).
    #[serde(default = "default_dark_true")]
    pub dark_mode: bool,
    #[serde(default)]
    pub sidebar_collapsed: bool,
    pub sort_mode: SortMode,
    pub single_line: bool,
    pub always_on_top: bool,
    pub run_at_startup: bool,
    pub last_profile_id: Option<Id>,
    pub last_group_id: Option<Id>,
    /// [outer_x, outer_y, inner_width, inner_height] of the main window.
    #[serde(default)]
    pub window_rect: Option<[f32; 4]>,
    #[serde(default)]
    pub window_maximized: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            time_format: TimeFormat::System,
            date_format: DateFormat::Dmy,
            dark_mode: true,
            sidebar_collapsed: false,
            sort_mode: SortMode::Time,
            single_line: true,
            always_on_top: false,
            run_at_startup: false,
            last_profile_id: None,
            last_group_id: None,
            window_rect: Some([695.0, 429.0, 891.0, 700.0]),
            window_maximized: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Group {
    pub id: Id,
    pub name: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SoundSource {
    #[serde(rename = "beep")]
    SynthesizedBeep,
    #[serde(rename = "silent")]
    Silent,
    #[serde(rename = "file")]
    File(PathBuf),
    #[serde(rename = "folder")]
    FolderRandom(PathBuf),
    #[serde(rename = "playlist")]
    PlaylistFile(PathBuf),
    #[serde(rename = "program")]
    Program { path: String, args: String },
    #[serde(rename = "url")]
    Url { url: String },
}
impl Default for SoundSource {
    fn default() -> Self {
        SoundSource::SynthesizedBeep
    }
}
impl SoundSource {
    /// Path that must exist for this source to work (for the missing-file badge).
    pub fn referenced_path(&self) -> Option<&PathBuf> {
        match self {
            SoundSource::File(p) | SoundSource::FolderRandom(p) | SoundSource::PlaylistFile(p) => Some(p),
            _ => None,
        }
    }
    pub fn is_missing(&self) -> bool {
        match self.referenced_path() {
            Some(p) => !p.exists(),
            None => false,
        }
    }
    pub fn kind_index(&self) -> usize {
        match self {
            SoundSource::SynthesizedBeep => 0,
            SoundSource::Silent => 1,
            SoundSource::File(_) => 2,
            SoundSource::FolderRandom(_) => 3,
            SoundSource::PlaylistFile(_) => 4,
            SoundSource::Program { .. } => 5,
            SoundSource::Url { .. } => 6,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Profile {
    pub id: Id,
    pub name: String,
    pub sound: SoundSource,
    pub volume: u8, // 0..=100, app playback volume
    pub force_system_volume: bool,
    pub force_volume_percent: u8, // 0..=100 applied to Windows master volume
    pub loop_sound: bool,
    pub max_play_minutes: u32, // 0 = until dismissed
    pub snooze_minutes: u32,
    pub show_message: bool,
    /// Also bring the main UI window up when the alarm popup shows.
    /// Default off: only the alarm popup window opens.
    #[serde(default)]
    pub open_main_ui: bool,
    pub wake_computer: bool,
    pub turn_monitor: bool,
    pub duck_others: bool,
    /// Duck level for other apps' audio (percent of their current
    /// volume) when `duck_others` is on.
    #[serde(default = "default_duck_percent")]
    pub duck_percent: u8,
}
fn default_duck_percent() -> u8 {
    25
}
impl Profile {
    pub fn new(name: &str) -> Self {
        Self {
            id: new_id(),
            name: name.to_string(),
            sound: SoundSource::SynthesizedBeep,
            volume: 100,
            force_system_volume: true,
            force_volume_percent: 100,
            loop_sound: true,
            max_play_minutes: 0,
            snooze_minutes: 5,
            show_message: true,
            open_main_ui: false,
            wake_computer: false,
            turn_monitor: true,
            duck_others: false,
            duck_percent: 25,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Schedule {
    #[serde(rename = "once")]
    Once {
        // None = smart: today if still ahead, otherwise tomorrow (original app's behaviour).
        date: Option<NaiveDate>,
    },
    #[serde(rename = "daily")]
    Daily,
    #[serde(rename = "weekly")]
    Weekly { days_mask: u8 },
    #[serde(rename = "monthly")]
    Monthly { day: u8 },
    #[serde(rename = "yearly")]
    Yearly { month: u8, day: u8 },
    #[serde(rename = "every_minutes")]
    EveryMinutes { interval_minutes: u32, anchor: NaiveDateTime },
    #[serde(rename = "every_hours")]
    EveryHours { interval_hours: u32, anchor: NaiveDateTime },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Alarm {
    pub id: Id,
    pub label: String,
    pub hour: u8,
    pub minute: u8,
    pub schedule: Schedule,
    pub group_id: Id,
    pub profile_id: Id,
    pub enabled: bool,
    pub skip_next: bool,
    pub seq: u64,
    pub last_fired_key: Option<String>,
}

impl Alarm {
    pub fn new(label: String, hour: u8, minute: u8, schedule: Schedule, group_id: Id, profile_id: Id, seq: u64) -> Self {
        Self {
            id: new_id(),
            label,
            hour,
            minute,
            schedule,
            group_id,
            profile_id,
            enabled: true,
            skip_next: false,
            seq,
            last_fired_key: None,
        }
    }
    pub fn time_naive(&self) -> NaiveTime {
        NaiveTime::from_hms_opt(self.hour as u32, self.minute as u32, 0).unwrap_or_else(|| NaiveTime::from_hms_opt(7, 0, 0).unwrap())
    }
    pub fn occurrence_key(&self, when: NaiveDateTime) -> String {
        format!("{}@{}", self.id, when.format("%Y-%m-%dT%H:%M:%S"))
    }

    /// First occurrence strictly after `after`.
    pub fn next_after(&self, after: NaiveDateTime) -> Option<NaiveDateTime> {
        let t = self.time_naive();
        match &self.schedule {
            Schedule::Once { date } => {
                let d = (*date).unwrap_or_else(|| {
                    if after.date().and_time(t) > after {
                        after.date()
                    } else {
                        after.date() + Duration::days(1)
                    }
                });
                let cand = d.and_time(t);
                if cand > after {
                    Some(cand)
                } else if date.is_none() {
                    Some((d + Duration::days(1)).and_time(t))
                } else {
                    None
                }
            }
            Schedule::Daily => {
                let today = after.date().and_time(t);
                if today > after {
                    Some(today)
                } else {
                    Some((after.date() + Duration::days(1)).and_time(t))
                }
            }
            Schedule::Weekly { days_mask } => {
                for offset in 0..8 {
                    let d = after.date() + Duration::days(offset);
                    if days_mask & weekday_bit(d) != 0 {
                        let cand = d.and_time(t);
                        if cand > after {
                            return Some(cand);
                        }
                    }
                }
                None
            }
            Schedule::Monthly { day } => {
                let (mut y, mut m) = (after.year(), after.month());
                for _ in 0..3 {
                    let d = clamp_date(y, m, *day);
                    let cand = d.and_time(t);
                    if cand > after {
                        return Some(cand);
                    }
                    let nxt = add_months(y, m, 1);
                    y = nxt.0;
                    m = nxt.1;
                }
                None
            }
            Schedule::Yearly { month, day } => {
                for y in after.year()..=after.year() + 2 {
                    let d = clamp_date(y, *month as u32, *day);
                    let cand = d.and_time(t);
                    if cand > after {
                        return Some(cand);
                    }
                }
                None
            }
            Schedule::EveryMinutes { interval_minutes, anchor } => {
                let step = Duration::minutes((*interval_minutes).max(1) as i64);
                if after < *anchor {
                    return Some(*anchor);
                }
                let elapsed = after - *anchor;
                let k = elapsed.num_minutes() / step.num_minutes();
                let mut cand = *anchor + step * (k as i32);
                while cand <= after {
                    cand += step;
                }
                Some(cand)
            }
            Schedule::EveryHours { interval_hours, anchor } => {
                let step = Duration::hours((*interval_hours).max(1) as i64);
                if after < *anchor {
                    return Some(*anchor);
                }
                let elapsed = after - *anchor;
                let k = elapsed.num_hours() / step.num_hours();
                let mut cand = *anchor + step * (k as i32);
                while cand <= after {
                    cand += step;
                }
                Some(cand)
            }
        }
    }

    /// Latest occurrence at or before `t` (used for due/missed detection).
    pub fn latest_at_or_before(&self, t: NaiveDateTime) -> Option<NaiveDateTime> {
        let ttime = self.time_naive();
        match &self.schedule {
            Schedule::Once { date } => {
                let d = (*date).unwrap_or_else(|| {
                    if t.date().and_time(ttime) <= t {
                        t.date()
                    } else {
                        t.date() - Duration::days(1)
                    }
                });
                let cand = d.and_time(ttime);
                if cand <= t {
                    Some(cand)
                } else if date.is_none() {
                    Some((d - Duration::days(1)).and_time(ttime))
                } else {
                    None
                }
            }
            Schedule::Daily => {
                let today = t.date().and_time(ttime);
                if today <= t {
                    Some(today)
                } else {
                    Some((t.date() - Duration::days(1)).and_time(ttime))
                }
            }
            Schedule::Weekly { days_mask } => {
                for offset in 0..8 {
                    let d = t.date() - Duration::days(offset);
                    if days_mask & weekday_bit(d) != 0 {
                        let cand = d.and_time(ttime);
                        if cand <= t {
                            return Some(cand);
                        }
                    }
                }
                None
            }
            Schedule::Monthly { day } => {
                let (mut y, mut m) = (t.year(), t.month());
                for _ in 0..3 {
                    let d = clamp_date(y, m, *day);
                    let cand = d.and_time(ttime);
                    if cand <= t {
                        return Some(cand);
                    }
                    let prv = add_months(y, m, -1);
                    y = prv.0;
                    m = prv.1;
                }
                None
            }
            Schedule::Yearly { month, day } => {
                for y in (t.year() - 2)..=t.year() {
                    let d = clamp_date(y, *month as u32, *day);
                    let cand = d.and_time(t.date().and_time(ttime).time());
                    if cand <= t {
                        // keep scanning upward; later year may also be <= t only if same year handled
                        if y == t.year() {
                            return Some(cand);
                        }
                    }
                }
                // fallback: most recent within last 3 years
                let mut best: Option<NaiveDateTime> = None;
                for y in (t.year() - 2)..=t.year() {
                    let cand = clamp_date(y, *month as u32, *day).and_time(ttime);
                    if cand <= t {
                        best = Some(cand);
                    }
                }
                best
            }
            Schedule::EveryMinutes { interval_minutes, anchor } => {
                if t < *anchor {
                    return None;
                }
                let step = Duration::minutes((*interval_minutes).max(1) as i64);
                let elapsed = t - *anchor;
                let k = elapsed.num_minutes() / step.num_minutes();
                Some(*anchor + step * (k as i32))
            }
            Schedule::EveryHours { interval_hours, anchor } => {
                if t < *anchor {
                    return None;
                }
                let step = Duration::hours((*interval_hours).max(1) as i64);
                let elapsed = t - *anchor;
                let k = elapsed.num_hours() / step.num_hours();
                Some(*anchor + step * (k as i32))
            }
        }
    }

    pub fn schedule_text(&self, use24: bool, date_format: DateFormat) -> String {
        let time = format_time_of_day(self.hour, self.minute, use24);
        match &self.schedule {
            Schedule::Once { date } => match date {
                Some(d) => format!("{} on {}", time, date_format.format_date(*d)),
                None => format!("{} (one time)", time),
            },
            Schedule::Daily => format!("{} · every day", time),
            Schedule::Weekly { days_mask } => {
                let days: Vec<&str> = WEEKDAYS.iter().filter(|(_, b)| days_mask & b != 0).map(|(n, _)| *n).collect();
                format!("{} · {}", time, days.join(" "))
            }
            Schedule::Monthly { day } => format!("{} · monthly on day {}", time, day),
            Schedule::Yearly { month, day } => format!("{} · yearly {}-{:02}", time, month, day),
            Schedule::EveryMinutes { interval_minutes, .. } => format!("{} · every {} min", time, interval_minutes),
            Schedule::EveryHours { interval_hours, .. } => format!("{} · every {} h", time, interval_hours),
        }
    }
}

pub fn clamp_date(year: i32, month: u32, day: u8) -> NaiveDate {
    let first_next = if month >= 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1).unwrap()
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1).unwrap()
    };
    let last_day = (first_next - Duration::days(1)).day();
    NaiveDate::from_ymd_opt(year, month, (day as u32).min(last_day).max(1)).unwrap()
}

pub fn add_months(year: i32, month: u32, delta: i32) -> (i32, u32) {
    let total = (year * 12 + (month as i32 - 1)) + delta;
    let y = total.div_euclid(12);
    let m = (total.rem_euclid(12) + 1) as u32;
    (y, m)
}

/// Times for a "series": from start to end (inclusive) every `step_minutes`, same day.
/// Returns empty when invalid (end <= start, step == 0, or more than 200 alarms).
pub fn series_times(start_min: u16, end_min: u16, step_minutes: u16) -> Vec<(u8, u8)> {
    if step_minutes == 0 || end_min <= start_min {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut cur = start_min as u32;
    while cur <= end_min as u32 {
        out.push(((cur / 60) as u8, (cur % 60) as u8));
        cur += step_minutes as u32;
        if out.len() > 200 {
            return Vec::new();
        }
    }
    out
}

/// Countdown mode as persisted (the runtime `CountdownMode` lives in main.rs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CdMode {
    #[serde(rename = "duration")]
    Duration,
    #[serde(rename = "target")]
    Target,
}
impl Default for CdMode {
    fn default() -> Self {
        CdMode::Duration
    }
}

/// Persisted countdown configuration (run state stays in-memory).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CountdownSettings {
    #[serde(default)]
    pub profile_id: Option<Id>,
    #[serde(default)]
    pub mode: CdMode,
    #[serde(default)]
    pub h: i64,
    #[serde(default = "default_cd_min")]
    pub m: i64,
    #[serde(default)]
    pub sec: i64,
    #[serde(default)]
    pub target_date: String,
    #[serde(default)]
    pub target_time: String,
    #[serde(default)]
    pub metronome: bool,
}
fn default_cd_min() -> i64 {
    1
}
impl Default for CountdownSettings {
    fn default() -> Self {
        Self {
            profile_id: None,
            mode: CdMode::Duration,
            h: 0,
            m: 1,
            sec: 0,
            target_date: String::new(),
            target_time: "06:10".to_string(),
            metronome: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Data {
    pub version: u32,
    pub groups: Vec<Group>,
    pub profiles: Vec<Profile>,
    pub alarms: Vec<Alarm>,
    pub settings: Settings,
    #[serde(default)]
    pub countdown: CountdownSettings,
    /// ISO timestamp of the previous clean run, for missed-alarm detection.
    pub last_seen_at: Option<String>,
    pub next_seq: u64,
}
impl Default for Data {
    fn default() -> Self {
        let default_profile = Profile::new("Default");
        let quiet = Profile {
            id: new_id(),
            name: "Quiet (popup only)".into(),
            sound: SoundSource::Silent,
            volume: 0,
            force_system_volume: false,
            snooze_minutes: 10,
            ..Profile::new("tmp")
        };
        let settings = Settings {
            last_profile_id: Some(default_profile.id.clone()),
            last_group_id: None,
            ..Settings::default()
        };
        Self {
            version: 1,
            groups: Vec::new(),
            profiles: vec![default_profile, quiet],
            alarms: Vec::new(),
            settings,
            countdown: CountdownSettings::default(),
            last_seen_at: None,
            next_seq: 1,
        }
    }
}
impl Data {
    pub fn group_by_id(&self, id: &str) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }
    pub fn profile_by_id(&self, id: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.id == id)
    }
    pub fn default_profile(&self) -> &Profile {
        self.profiles.first().expect("at least one profile always exists")
    }
    pub fn profile_for(&self, alarm: &Alarm) -> &Profile {
        self.profile_by_id(&alarm.profile_id).unwrap_or_else(|| self.default_profile())
    }
    /// An alarm effectively rings only if it is enabled and its group is enabled.
    pub fn effectively_enabled(&self, alarm: &Alarm) -> bool {
        if !alarm.enabled {
            return false;
        }
        match self.group_by_id(&alarm.group_id) {
            Some(g) => g.enabled,
            None => true,
        }
    }
    pub fn next_occurrence(&self, alarm: &Alarm, after: NaiveDateTime) -> Option<NaiveDateTime> {
        if self.effectively_enabled(alarm) {
            alarm.next_after(after)
        } else {
            None
        }
    }
    pub fn soonest_next(&self, after: NaiveDateTime) -> Option<(NaiveDateTime, Id)> {
        let mut best: Option<(NaiveDateTime, Id)> = None;
        for a in &self.alarms {
            if let Some(n) = self.next_occurrence(a, after) {
                if best.as_ref().map(|(t, _)| n < *t).unwrap_or(true) {
                    best = Some((n, a.id.clone()));
                }
            }
        }
        best
    }
}

// ---------- formatting / parsing ----------

pub fn format_time_of_day(hour: u8, minute: u8, use24: bool) -> String {
    if use24 {
        format!("{:02}:{:02}", hour, minute)
    } else {
        let (h12, suffix) = match hour {
            0 => (12, "AM"),
            1..=11 => (hour, "AM"),
            12 => (12, "PM"),
            _ => (hour - 12, "PM"),
        };
        format!("{}:{:02} {}", h12, minute, suffix)
    }
}

pub fn format_datetime(dt: NaiveDateTime, use24: bool, date_format: DateFormat) -> String {
    format!("{} {}", date_format.format_date(dt.date()), format_time_of_day(dt.hour() as u8, dt.minute() as u8, use24))
}

/// Human "in 6 h 12 min" / "2 d 3 h" relative text for a future moment.
pub fn format_until(from: NaiveDateTime, to: NaiveDateTime) -> String {
    let secs = (to - from).num_seconds();
    if secs <= 0 {
        return "now".to_string();
    }
    let mins = secs / 60;
    if mins < 1 {
        return format!("in {} s", secs);
    }
    if mins < 60 {
        return format!("in {} min", mins);
    }
    let hours = mins / 60;
    if hours < 24 {
        return format!("in {} h {} min", hours, mins % 60);
    }
    format!("in {} d {} h", hours / 24, hours % 24)
}

/// Parse free-form time input: "7", "700", "07:00", "7:30pm", "19:30".
pub fn parse_time_input(s: &str) -> Option<(u8, u8)> {
    let t = s.trim().to_lowercase().replace(' ', "");
    if t.is_empty() {
        return None;
    }
    let (core, suffix) = if let Some(c) = t.strip_suffix("am") {
        (c.to_string(), Some(false))
    } else if let Some(c) = t.strip_suffix("pm") {
        (c.to_string(), Some(true))
    } else if let Some(c) = t.strip_suffix("a.m.") {
        (c.to_string(), Some(false))
    } else if let Some(c) = t.strip_suffix("p.m.") {
        (c.to_string(), Some(true))
    } else {
        (t.clone(), None)
    };
    let (mut hour, minute): (i32, i32) = if let Some((h, m)) = core.split_once(':') {
        (h.parse().ok()?, m.parse().ok()?)
    } else if core.chars().all(|c| c.is_ascii_digit()) && core.len() <= 2 {
        (core.parse().ok()?, 0)
    } else if core.chars().all(|c| c.is_ascii_digit()) && (3..=4).contains(&core.len()) {
        let v: i32 = core.parse().ok()?;
        (v / 100, v % 100)
    } else {
        return None;
    };
    if minute > 59 || hour > 23 {
        return None;
    }
    if let Some(is_pm) = suffix {
        if hour > 12 {
            return None;
        }
        if is_pm {
            if hour != 12 {
                hour += 12;
            }
        } else if hour == 12 {
            hour = 0;
        }
    }
    Some((hour as u8, minute as u8))
}

pub fn shutter(ts: &NaiveDateTime) -> String {
    ts.format("%Y-%m-%dT%H:%M:%S").to_string()
}
pub fn parse_shutter(s: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S").ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dt(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").unwrap()
    }
    fn alarm(schedule: Schedule, hour: u8, minute: u8) -> Alarm {
        Alarm::new("t".into(), hour, minute, schedule, "g".into(), "p".into(), 1)
    }

    #[test]
    fn daily_next() {
        let a = alarm(Schedule::Daily, 7, 0);
        assert_eq!(a.next_after(dt("2026-01-01 06:00:00")), Some(dt("2026-01-01 07:00:00")));
        assert_eq!(a.next_after(dt("2026-01-01 07:00:00")), Some(dt("2026-01-02 07:00:00")));
    }

    #[test]
    fn weekly_next_skips_weekend() {
        // 2026-01-01 is a Thursday. Mon-Fri alarm after Friday 08:00 -> Monday.
        let a = alarm(Schedule::Weekly { days_mask: MON | TUE | WED | THU | FRI }, 7, 0);
        assert_eq!(a.next_after(dt("2026-01-02 08:00:00")), Some(dt("2026-01-05 07:00:00")));
    }

    #[test]
    fn monthly_clamps_jan31() {
        let a = alarm(Schedule::Monthly { day: 31 }, 9, 0);
        assert_eq!(a.next_after(dt("2026-01-31 10:00:00")), Some(dt("2026-02-28 09:00:00")));
    }

    #[test]
    fn yearly_leap_clamps() {
        let a = alarm(Schedule::Yearly { month: 2, day: 29 }, 8, 0);
        assert_eq!(a.next_after(dt("2025-01-01 00:00:00")), Some(dt("2025-02-28 08:00:00")));
        assert_eq!(a.next_after(dt("2027-03-01 00:00:00")), Some(dt("2028-02-29 08:00:00")));
    }

    #[test]
    fn once_smart_rolls_to_tomorrow() {
        let a = alarm(Schedule::Once { date: None }, 7, 0);
        assert_eq!(a.next_after(dt("2026-01-01 08:00:00")), Some(dt("2026-01-02 07:00:00")));
        let b = alarm(Schedule::Once { date: Some(NaiveDate::from_ymd_opt(2026, 5, 4).unwrap()) }, 7, 0);
        assert_eq!(b.next_after(dt("2026-01-01 08:00:00")), Some(dt("2026-05-04 07:00:00")));
        assert_eq!(b.next_after(dt("2026-05-04 08:00:00")), None);
    }

    #[test]
    fn every_minutes() {
        let a = alarm(Schedule::EveryMinutes { interval_minutes: 15, anchor: dt("2026-01-01 06:00:00") }, 6, 0);
        assert_eq!(a.next_after(dt("2026-01-01 06:07:00")), Some(dt("2026-01-01 06:15:00")));
        assert_eq!(a.latest_at_or_before(dt("2026-01-01 06:16:00")), Some(dt("2026-01-01 06:15:00")));
    }

    #[test]
    fn latest_daily() {
        let a = alarm(Schedule::Daily, 7, 0);
        assert_eq!(a.latest_at_or_before(dt("2026-01-03 06:00:00")), Some(dt("2026-01-02 07:00:00")));
    }

    #[test]
    fn parse_inputs() {
        assert_eq!(parse_time_input("7"), Some((7, 0)));
        assert_eq!(parse_time_input("700"), Some((7, 0)));
        assert_eq!(parse_time_input("19:30"), Some((19, 30)));
        assert_eq!(parse_time_input("7:30pm"), Some((19, 30)));
        assert_eq!(parse_time_input("12:00am"), Some((0, 0)));
        assert_eq!(parse_time_input("12:00 PM"), Some((12, 0)));
        assert_eq!(parse_time_input("25:00"), None);
        assert_eq!(parse_time_input("7:99"), None);
    }

    #[test]
    fn series_generation() {
        let v = series_times(6 * 60 + 30, 7 * 60 + 30, 10);
        assert_eq!(v.len(), 7);
        assert_eq!(v.first(), Some(&(6, 30)));
        assert_eq!(v.last(), Some(&(7, 30)));
        assert!(series_times(7 * 60, 6 * 60, 10).is_empty());
    }

    #[test]
    fn format_12h() {
        assert_eq!(format_time_of_day(0, 0, false), "12:00 AM");
        assert_eq!(format_time_of_day(19, 5, false), "7:05 PM");
        assert_eq!(format_time_of_day(7, 5, true), "07:05");
    }
}
