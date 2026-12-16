#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod model;
mod platform;
mod strings;
use strings as s;
mod ui;

use chrono::{Duration, Local, NaiveDateTime};
use eframe::egui;
use model::{format_datetime, parse_shutter, shutter, Data, Id, Profile};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Alarms,
    Profiles,
    Countdown,
    Stopwatch,
    Settings,
    About,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollKind {
    Alarms,
    Profiles,
    Countdown,
    Stopwatch,
    Settings,
    About,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RingItem {
    pub alarm_id: Id,
    pub label: String,
    pub occurrence: NaiveDateTime,
    pub profile: Profile,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Ringing {
    pub items: Vec<RingItem>,
    pub started_at: NaiveDateTime,
}

#[derive(Debug, Clone)]
pub struct SnoozeEntry {
    pub until: NaiveDateTime,
    pub items: Vec<RingItem>,
}

/// Popup subprocess decision, delivered over its stdout pipe as a
/// single line ("snooze <minutes>" / "dismiss") and collected by a
/// reader thread into `SharedState.popup_result`. No disk IPC:
/// ringing state travels in over the child's stdin pipe at spawn.
#[derive(Debug, Clone)]
pub struct PopupAction {
    pub action: String,
    pub snooze_minutes: u32,
}

/// Stop and reap the popup subprocess (if any).
fn kill_popup_child(child: &mut Option<std::process::Child>) {
    if let Some(mut c) = child.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
}

#[derive(Debug, Clone)]
pub struct MissedItem {
    pub alarm_id: Id,
    pub label: String,
    pub when: NaiveDateTime,
    pub profile_id: Id,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CountdownMode {
    Duration,
    Target,
}

#[derive(Debug, Clone)]
pub struct CountdownState {
    pub profile_id: Option<Id>,
    pub mode: CountdownMode,
    pub h: i64,
    pub m: i64,
    pub sec: i64,
    pub target_date: String,
    pub target_time: String,
    pub ends_at: Option<NaiveDateTime>,
    pub remaining_secs: f64,
    pub running: bool,
    pub metronome: bool,
    pub last_tick_second: i64,
}
impl Default for CountdownState {
    fn default() -> Self {
        let now = Local::now().naive_local();
        Self {
            profile_id: None,
            mode: CountdownMode::Duration,
            h: 0,
            m: 1,
            sec: 0,
            target_date: now.date().to_string(),
            target_time: "06:10".to_string(),
            ends_at: None,
            remaining_secs: 1200.0,
            running: false,
            metronome: false,
            last_tick_second: -1,
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct StopwatchState {
    pub accumulated_secs: f64,
    pub started_at: Option<Instant>,
    pub laps: Vec<String>,
}
impl StopwatchState {
    pub fn elapsed(&self) -> f64 {
        match self.started_at {
            Some(t) => self.accumulated_secs + t.elapsed().as_secs_f64(),
            None => self.accumulated_secs,
        }
    }
    pub fn running(&self) -> bool {
        self.started_at.is_some()
    }
}

/// Actions queued by the tray-thread handlers for the App loop to consume
/// (status text etc.). Window-toggling/quit/audio-stop happen immediately
/// in the handlers via SharedState — see below.
#[derive(Debug, Clone)]
pub enum TrayAction {
    MenuStop,
    Status(String),
}

/// State shared between the App (egui thread) and the tray callback thread.
///
/// Critical: eframe *suspends* the update loop while the root window is
/// hidden (closed-to-tray) or occluded, so anything that must happen while
/// hidden — toggling the window back, quitting, stopping sound — cannot
/// wait for `App::update`. The tray/menu event handlers therefore act
/// directly through this shared state and egui::Context commands, which
/// are thread-safe, and wake the loop with request_repaint().
/// `TrayIcon` wraps an `Rc<RefCell<..>>` (not Send/Sync), but all its
/// operations are delivered to its window thread via PostMessage, so
/// sharing it between the egui thread and the scheduler thread behind
/// this wrapper is safe in practice.
pub struct SharedTray(pub Arc<Mutex<TrayIcon>>);

impl Clone for SharedTray {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

// SAFETY: every TrayIcon call is serialized through the inner Mutex (one
// caller at a time, so the RefCell inside TrayIcon is never borrowed
// concurrently — concurrent calls panicked with "RefCell already
// borrowed"), and TrayIcon operations themselves are PostMessage-based
// to its own window thread.
unsafe impl Send for SharedTray {}
unsafe impl Sync for SharedTray {}

impl SharedTray {
    pub fn set_icon(&self, icon: Option<Icon>) -> Result<(), tray_icon::Error> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).set_icon(icon)
    }
    pub fn set_tooltip<S: AsRef<str>>(&self, tooltip: Option<S>) -> Result<(), tray_icon::Error> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).set_tooltip(tooltip)
    }
    pub fn set_visible(&self, visible: bool) -> Result<(), tray_icon::Error> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).set_visible(visible)
    }
}

pub struct SharedState {
    pub queue: Mutex<VecDeque<TrayAction>>,
    pub window_visible: AtomicBool,
    pub quit_requested: AtomicBool,
    pub new_alarm_request: AtomicBool,
    pub audio: Mutex<audio::AudioEngine>,
    pub volume_restore: Mutex<platform::VolumeRestore>,
    /// After a DoubleClick event, the trailing Click-Up (Windows sends
    /// Down/Up/DblClk/Up) is suppressed so a double-click means "open".
    pub suppress_click_until: Mutex<Option<Instant>>,
    /// Ringing state owned by the background scheduler thread (the UI
    /// mirrors it each frame for display). Lets alarms fire while the
    /// egui loop is suspended with the window hidden in the tray.
    pub ringing: Mutex<Option<Ringing>>,
    pub pending: Mutex<Vec<RingItem>>,
    pub snoozes: Mutex<Vec<SnoozeEntry>>,
    pub countdown: Mutex<CountdownState>,
    /// Snooze/Dismiss decision from the popup subprocess, delivered
    /// over its stdout pipe by a reader thread.
    pub popup_result: Mutex<Option<PopupAction>>,
    /// Audio sessions ducked for the current alarm (profile ducking).
    pub duck_restore: Mutex<platform::DuckRestore>,
    /// True while a popup subprocess owns the current alarm popup
    /// (suppresses the in-app child-viewport popup).
    pub popup_subprocess_active: AtomicBool,
    pub tray: Mutex<Option<SharedTray>>,
}

impl SharedState {
    pub fn new() -> Self {
        Self {
            queue: Mutex::new(VecDeque::new()),
            window_visible: AtomicBool::new(true),
            quit_requested: AtomicBool::new(false),
            new_alarm_request: AtomicBool::new(false),
            audio: Mutex::new(audio::AudioEngine::default()),
            volume_restore: Mutex::new(platform::VolumeRestore::default()),
            suppress_click_until: Mutex::new(None),
            ringing: Mutex::new(None),
            pending: Mutex::new(Vec::new()),
            snoozes: Mutex::new(Vec::new()),
            countdown: Mutex::new(CountdownState::default()),
            popup_result: Mutex::new(None),
            duck_restore: Mutex::new(platform::DuckRestore::default()),
            popup_subprocess_active: AtomicBool::new(false),
            tray: Mutex::new(None),
        }
    }

    pub fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        m.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn push_action(&self, ctx: &egui::Context, action: TrayAction) {
        Self::lock(&self.queue).push_back(action);
        ctx.request_repaint();
    }

    pub fn toggle_window(&self, ctx: &egui::Context) {
        let v = !self.window_visible.load(Ordering::SeqCst);
        self.window_visible.store(v, Ordering::SeqCst);
        debug_log_line(&format!("shared toggle_window -> visible={v}"));
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(v));
        platform::win32_show_main_window(v);
        if !v {
            platform::trim_working_set();
        }
        ctx.request_repaint();
    }

    pub fn show_window(&self, ctx: &egui::Context) {
        if !self.window_visible.swap(true, Ordering::SeqCst) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            platform::win32_show_main_window(true);
        }
        ctx.request_repaint();
    }

    pub fn stop_audio(&self) {
        Self::lock(&self.audio).stop();
    }

    pub fn restore_volume(&self) {
        let mut vr = Self::lock(&self.volume_restore);
        platform::restore_system_volume(&mut vr);
        drop(vr);
        platform::restore_ducked_sessions(&mut Self::lock(&self.duck_restore));
    }
}

pub fn crash_log_path() -> PathBuf {
    let p = data_path();
    match p.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.join("crash.log"),
        _ => PathBuf::from("crash.log"),
    }
}

/// Global panic hook: appends every panic to `crash.log` next to the data
/// file (always on — a GUI-subsystem app has no stderr, so without this
/// crashes are completely silent). Main-thread panics additionally show a
/// dialog; panics on the scheduler/tray threads are logged only, because
/// those are caught and recovered from (scheduler restart).
fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "<unknown location>".to_string());
        let payload = if let Some(s) = info.payload().downcast_ref::<&str>() {
            s.to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "<unknown panic payload>".to_string()
        };
        let thread = std::thread::current();
        let thread_name = thread.name().unwrap_or("<unnamed>").to_string();
        let backtrace = std::backtrace::Backtrace::force_capture();
        let entry = format!(
            "--- crash {} ---\nthread: {thread_name}\nlocation: {location}\nmessage: {payload}\nbacktrace:\n{backtrace}\n\n",
            now().format("%Y-%m-%d %H:%M:%S")
        );
        let log_path = crash_log_path();
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&log_path) {
            use std::io::Write;
            let _ = f.write_all(entry.as_bytes());
        }
        if thread_name == "main" {
            platform::show_crash_dialog(
                &format!("WakeTheRustApp crashed.\n\nError: {payload}\nLocation: {location}"),
                &log_path,
            );
        }
    }));
}

/// Append a debug-log line when ALARM_CLOCK_DEBUG is set (callable from any thread).
pub fn debug_log_line(msg: &str) {
    let enabled = std::env::var("ALARM_CLOCK_DEBUG").map(|v| v != "0" && !v.is_empty()).unwrap_or(false);
    if !enabled {
        return;
    }
    let path = std::env::var("ALARM_CLOCK_DEBUG_LOG")
        .map(PathBuf::from)
        .unwrap_or_else(|_| data_path().with_extension("log"));
    let line = format!("{} {msg}\n", now().format("%H:%M:%S%.3f"));
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        use std::io::Write;
        let _ = f.write_all(line.as_bytes());
    }
}

/// Start ringing shared alarms: force volume, play sound, mark ringing
/// state (the UI mirrors it), and show the window if the profile wants a popup.
///
/// Popup display: if the main window is open (or the profile wants it
/// opened) the egui child-viewport popup is used — proven interactable
/// in that case. If the main window is hidden in the tray, a separate
/// `--popup` subprocess shows the popup instead: child viewports of a
/// hidden/suspended root never receive input, which froze every
/// park-the-root workaround. Returns the popup child handle (owned by
/// the scheduler loop) when a subprocess was spawned.
fn fire_shared_ring(shared: &Arc<SharedState>, ctx: &egui::Context, _path: &std::path::Path, items: Vec<RingItem>) -> Option<std::process::Child> {
    if items.is_empty() {
        return None;
    }
    let profile = items[0].profile.clone();
    if profile.force_system_volume {
        let r = {
            let mut vr = SharedState::lock(&shared.volume_restore);
            platform::force_system_volume(profile.force_volume_percent, &mut vr)
        };
        if let Err(e) = r {
            debug_log_line(&format!("force volume failed: {e}"));
        }
    }
    if profile.duck_others {
        let mut dr = SharedState::lock(&shared.duck_restore);
        if let Err(e) = platform::duck_other_sessions(&mut dr, profile.duck_percent) {
            debug_log_line(&format!("duck others failed: {e}"));
        }
    }
    if profile.turn_monitor {
        platform::turn_monitor_on();
    }
    let action = audio::resolve_profile(&profile);
    let note = SharedState::lock(&shared.audio).play_action(action);
    let labels = items.iter().map(|i| i.label.clone()).collect::<Vec<_>>().join(", ");
    let ringing = Ringing { items: items.clone(), started_at: now() };
    *SharedState::lock(&shared.ringing) = Some(ringing.clone());
    shared.push_action(ctx, TrayAction::Status(format!("Alarm: {labels} — {note}")));
    if profile.show_message && profile.open_main_ui {
        shared.show_window(ctx);
        return None;
    }
    if profile.show_message {
        // Always via the popup subprocess, whatever the main window's
        // state (visible, minimized, occluded, hidden in tray): the
        // in-app child viewport is unreliable when its parent isn't
        // being painted. Ringing state goes in over stdin, the
        // Snooze/Dismiss answer comes back over stdout (reader
        // thread → popup_result). No disk IPC.
        *SharedState::lock(&shared.popup_result) = None;
        let spawned = std::env::current_exe().ok().and_then(|exe| {
            std::process::Command::new(exe)
                .arg("--popup")
                .arg(std::process::id().to_string())
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .spawn()
                .ok()
        });
        if let Some(mut child) = spawned {
            shared.popup_subprocess_active.store(true, Ordering::SeqCst);
            debug_log_line(&format!("popup subprocess spawned pid={}", child.id()));
            if let Some(mut stdout) = child.stdout.take() {
                let shared_r = shared.clone();
                std::thread::spawn(move || {
                    use std::io::{BufRead, BufReader};
                    let mut line = String::new();
                    let mut reader = BufReader::new(&mut stdout);
                    if reader.read_line(&mut line).unwrap_or(0) > 0 {
                        let mut parts = line.split_whitespace();
                        if let Some(kind) = parts.next() {
                            let act = if kind == "snooze" {
                                PopupAction {
                                    action: "snooze".to_string(),
                                    snooze_minutes: parts.next().and_then(|m| m.parse().ok()).unwrap_or(10),
                                }
                            } else {
                                PopupAction { action: "dismiss".to_string(), snooze_minutes: 0 }
                            };
                            *SharedState::lock(&shared_r.popup_result) = Some(act);
                        }
                    }
                });
            }
            if let Some(mut stdin) = child.stdin.take() {
                use std::io::Write;
                if let Ok(text) = serde_json::to_string(&ringing) {
                    let _ = stdin.write_all(text.as_bytes());
                }
            }
            return Some(child);
        }
        debug_log_line("popup subprocess spawn failed");
        // Fallback: show the main window so the alarm is at least visible
        // and dismissable via the in-app popup.
        shared.show_window(ctx);
    }
    None
}

/// Background scheduler thread: owns alarm/snooze/countdown firing so
/// alarms still go off while the egui loop is suspended (window hidden
/// in the tray). Reads the data file (the UI writes it on every change),
/// writes fired/skip marks back with a fresh read-modify-write.
fn scheduler_loop(shared: Arc<SharedState>, ctx: egui::Context, path: PathBuf) {
    use std::collections::HashSet;
    let system24 = platform::system_uses_24h();
    let mut last_tick = now();
    let mut last_seen_autosave = Instant::now();
    let mut fired: HashSet<String> = HashSet::new();
    let mut data: Option<Data> = None;
    let mut last_mtime: Option<std::time::SystemTime> = None;
    let mut last_tooltip = String::new();
    let mut was_flashing = false;
    // Popup subprocess handle (tray-only alarms). Owned by this thread.
    let mut popup_child: Option<std::process::Child> = None;
    loop {
        std::thread::sleep(std::time::Duration::from_millis(500));
        if shared.quit_requested.load(Ordering::SeqCst) {
            break;
        }

        // Popup subprocess: collect its Snooze/Dismiss decision (pipe
        // result delivered by the reader thread), or notice it exited
        // without one (window closed/killed = dismiss).
        if popup_child.is_some() {
            if let Some(act) = SharedState::lock(&shared.popup_result).take() {
                debug_log_line(&format!("popup action received: {} (+{} min)", act.action, act.snooze_minutes));
                let items: Vec<RingItem> = SharedState::lock(&shared.ringing).clone().map(|r| r.items).unwrap_or_default();
                shared.stop_audio();
                shared.restore_volume();
                *SharedState::lock(&shared.ringing) = None;
                if act.action == "snooze" && !items.is_empty() {
                    let mins = act.snooze_minutes.max(1);
                    SharedState::lock(&shared.snoozes).push(SnoozeEntry { until: now() + Duration::minutes(mins as i64), items });
                }
                kill_popup_child(&mut popup_child);
            } else if SharedState::lock(&shared.ringing).is_none() {
                // Ringing ended elsewhere (expiry, or dismissed in the
                // main UI after opening it): take the popup window away.
                kill_popup_child(&mut popup_child);
            } else if let Some(child) = popup_child.as_mut() {
                match child.try_wait() {
                    Ok(Some(_)) => {
                        debug_log_line("popup subprocess exited without action -> dismiss");
                        shared.stop_audio();
                        shared.restore_volume();
                        *SharedState::lock(&shared.ringing) = None;
                        kill_popup_child(&mut popup_child);
                    }
                    Ok(None) => {}
                    Err(_) => {
                        popup_child = None;
                    }
                }
            }
        }

        let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if data.is_none() || mtime != last_mtime {
            data = Some(load_data(&path));
            last_mtime = mtime;
            if take_data_corrupt_warning() {
                shared.push_action(&ctx, TrayAction::Status("Warning: data file corrupt — backup saved as .corrupt, using defaults".to_string()));
            }
        }
        let Some(data_ref) = data.as_ref() else { continue };
        let now = now();
        let mut to_fire: Vec<RingItem> = Vec::new();

        // Snoozes that came due.
        {
            let mut snoozes = SharedState::lock(&shared.snoozes);
            let mut keep = Vec::new();
            for e in snoozes.drain(..) {
                if e.until <= now {
                    to_fire.extend(e.items);
                } else {
                    keep.push(e);
                }
            }
            *snoozes = keep;
        }

        // Countdown finish / metronome.
        {
            let mut cd = SharedState::lock(&shared.countdown);
            if cd.running {
                if let Some(ends) = cd.ends_at {
                    let remaining = (ends - now).num_seconds();
                    if remaining <= 0 {
                        cd.running = false;
                        cd.remaining_secs = 0.0;
                        let pid = cd.profile_id.clone().unwrap_or_default();
                        let profile = data_ref.profile_by_id(&pid).cloned().unwrap_or_else(|| data_ref.default_profile().clone());
                        to_fire.push(RingItem {
                            alarm_id: "countdown".to_string(),
                            label: s::TIMER_FINISHED.to_string(),
                            occurrence: now,
                            profile,
                        });
                    } else if cd.metronome && remaining != cd.last_tick_second {
                        cd.last_tick_second = remaining;
                        SharedState::lock(&shared.audio).tick();
                    }
                }
            }
        }

        // Due alarms in (last_tick, now].
        let mut marks: Vec<(Id, String, bool)> = Vec::new();
        let mut skipped: Vec<String> = Vec::new();
        for alarm in &data_ref.alarms {
            if !data_ref.effectively_enabled(alarm) {
                continue;
            }
            let Some(occ) = alarm.next_after(last_tick) else { continue };
            if occ > now {
                continue;
            }
            let key = alarm.occurrence_key(occ);
            if fired.contains(&key) || alarm.last_fired_key.as_deref() == Some(key.as_str()) {
                continue;
            }
            fired.insert(key.clone());
            marks.push((alarm.id.clone(), key, alarm.skip_next));
            if alarm.skip_next {
                skipped.push(display_label(&alarm.label));
                continue;
            }
            to_fire.push(RingItem {
                alarm_id: alarm.id.clone(),
                label: display_label(&alarm.label),
                occurrence: occ,
                profile: data_ref.profile_for(alarm).clone(),
            });
        }
        if !marks.is_empty() {
            // Read-modify-write with one reload-and-reapply retry if
            // the UI saved in between (its copy lacks our marks).
            for attempt in 0..=1 {
                let before_mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
                let mut fresh = load_data(&path);
                for (id, key, was_skip) in &marks {
                    if let Some(a) = fresh.alarms.iter_mut().find(|a| &a.id == id) {
                        a.last_fired_key = Some(key.clone());
                        if *was_skip {
                            a.skip_next = false;
                        }
                    }
                }
                let now_mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
                if now_mtime != before_mtime && attempt == 0 {
                    continue;
                }
                if save_data_to(&path, &fresh) {
                    last_mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
                } else {
                    debug_log_line("scheduler: failed to save fired marks");
                    last_mtime = now_mtime;
                }
                data = Some(fresh);
                break;
            }
        }
        if fired.len() > 8192 {
            // The (last_tick, now] window only moves forward and
            // persisted last_fired_key marks remain, so clearing the
            // in-memory set cannot cause a refire.
            fired.clear();
        }
        for label in &skipped {
            shared.push_action(&ctx, TrayAction::Status(format!("Skipped: {label}")));
        }
        last_tick = now;

        if !to_fire.is_empty() {
            if SharedState::lock(&shared.ringing).is_some() {
                SharedState::lock(&shared.pending).extend(to_fire);
            } else if let Some(child) = fire_shared_ring(&shared, &ctx, &path, to_fire) {
                // A previous popup should already be gone; reap it.
                if let Some(mut old) = popup_child.take() {
                    let _ = old.kill();
                    let _ = old.wait();
                }
                popup_child = Some(child);
            }
        }

        // Ringing expiry (max play duration), then advance pending.
        let mut expired = false;
        {
            let mut rg = SharedState::lock(&shared.ringing);
            if let Some(r) = rg.as_ref() {
                if let Some(first) = r.items.first() {
                    let maxmin = first.profile.max_play_minutes;
                    if maxmin > 0 && (now - r.started_at).num_minutes() >= maxmin as i64 {
                        expired = true;
                    }
                }
            }
            if expired {
                *rg = None;
            }
        }
        if expired {
            shared.stop_audio();
            shared.restore_volume();
            kill_popup_child(&mut popup_child);
        }
        if SharedState::lock(&shared.ringing).is_none() {
            let next: Vec<RingItem> = SharedState::lock(&shared.pending).drain(..).collect();
            if !next.is_empty() {
                if let Some(child) = fire_shared_ring(&shared, &ctx, &path, next) {
                    if let Some(mut old) = popup_child.take() {
                        let _ = old.kill();
                        let _ = old.wait();
                    }
                    popup_child = Some(child);
                }
            }
        }

        // Keep the in-app popup suppression flag in sync with the
        // popup child this thread actually owns.
        shared.popup_subprocess_active.store(popup_child.is_some(), Ordering::SeqCst);

        // Periodic last_seen update from here too: while hidden in
        // the tray the UI loop is parked and its autosave never runs.
        if last_seen_autosave.elapsed().as_secs() >= 60 {
            last_seen_autosave = Instant::now();
            let mut fresh = load_data(&path);
            fresh.last_seen_at = Some(shutter(&now));
            if save_data_to(&path, &fresh) {
                last_mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
                data = Some(fresh);
            } else {
                debug_log_line("scheduler: last_seen autosave failed");
            }
        }

        // Tray icon flash (tray-only ringing) + tooltip with next alarm.
        if let Some(tray) = SharedState::lock(&shared.tray).clone() {
            let ringing_snap = SharedState::lock(&shared.ringing).clone();
            let tray_only = ringing_snap
                .as_ref()
                .map(|r| r.items.first().map(|i| !i.profile.show_message).unwrap_or(false))
                .unwrap_or(false);
            if tray_only {
                let phase = (now.and_utc().timestamp() % 2) == 0;
                if phase != was_flashing {
                    was_flashing = phase;
                    if let Some(icon) = make_tray_icon(phase) {
                        let _ = tray.set_icon(Some(icon));
                    }
                }
            } else if was_flashing {
                was_flashing = false;
                if let Some(icon) = load_app_icon().and_then(|(_, _, _, t)| Icon::from_rgba(t, 32, 32).ok()).or_else(|| make_tray_icon(false)) {
                    let _ = tray.set_icon(Some(icon));
                }
            }
            if let Some(d) = data.as_ref() {
                let tip = match d.soonest_next(now) {
                    Some((when, id)) => {
                        let label = d
                            .alarms
                            .iter()
                            .find(|a| a.id == id)
                            .map(|a| display_label(&a.label))
                            .unwrap_or_default();
                        format!(
                            "{}: {}\n{} ({})",
                            s::APP_NAME,
                            label,
                            format_datetime(when, d.settings.time_format.uses_24h(system24), d.settings.date_format),
                            model::format_until(now, when)
                        )
                    }
                    None => format!("{}: no upcoming alarms", s::APP_NAME),
                };
                if tip != last_tooltip {
                    last_tooltip = tip.clone();
                    let _ = tray.set_tooltip(Some(tip));
                }
            }
        }
    }
}

/// Install tray/menu event handlers that run on the tray callback thread.
/// These must never touch App state directly — only SharedState + Context.
fn install_tray_handlers(shared: Arc<SharedState>, ctx: egui::Context) {
    // Tray icon clicks (with debounce for double-click, handled here so it
    // works even while the egui loop is suspended).
    {
        let shared = shared.clone();
        let ctx = ctx.clone();
        TrayIconEvent::set_event_handler(Some(Box::new(move |ev| {
            debug_log_line(&format!("handler tray event {ev:?}"));
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            match ev {
                // Single left-click intentionally does nothing. Only a
                // DoubleClick (below) opens the window; the trailing
                // click-up of a double-click is suppressed.
                TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } => {
                    let now = Instant::now();
                    let suppressed = {
                        let mut s = SharedState::lock(&shared.suppress_click_until);
                        let v = s.map(|t| now < t).unwrap_or(false);
                        if v {
                            *s = None;
                        }
                        v
                    };
                    if !suppressed {
                        // Single left-click does nothing by design:
                        // double-click opens the window (below).
                    }
                }
                TrayIconEvent::DoubleClick { button: MouseButton::Left, .. } => {
                    *SharedState::lock(&shared.suppress_click_until) =
                        Some(Instant::now() + std::time::Duration::from_millis(600));
                    // Open only — double-clicking again while the
                    // window is already open must not hide it.
                    shared.show_window(&ctx);
                }
                _ => {}
            }
            }));
        })));
    }
    // Right-click menu.
    {
        let shared = shared.clone();
        let ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |ev: MenuEvent| {
            let id = ev.id().0.clone();
            debug_log_line(&format!("handler menu event id={id}"));
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            match id.as_str() {
                "toggle" => shared.toggle_window(&ctx),
                "new_alarm" => {
                    shared.new_alarm_request.store(true, Ordering::SeqCst);
                    shared.show_window(&ctx);
                }
                "stop_sound" => {
                    shared.stop_audio();
                    shared.push_action(&ctx, TrayAction::MenuStop);
                }
                "quit" => {
                    debug_log_line("handler menu quit");
                    shared.quit_requested.store(true, Ordering::SeqCst);
                    shared.stop_audio();
                    shared.restore_volume();
                    // Remove the tray icon explicitly: process::exit below
                    // skips destructors (NIM_DELETE), leaving a ghost icon
                    // in Explorer until hovered otherwise.
                    if let Some(tray) = SharedState::lock(&shared.tray).clone() {
                        let _ = tray.set_visible(false);
                    }
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    ctx.request_repaint();
                    // The egui loop may be suspended (window hidden) and never
                    // process the Close command — exit directly from here.
                    // Data is autosaved every 60s and on every change, so
                    // nothing actionable is lost.
                    std::process::exit(0);
                }
                _ => {}
            }
            }));
        })));
    }
}

/// Snapshot of the undoable data (groups/profiles/alarms). Settings are
/// intentionally excluded so undo never reverts preferences.
#[derive(Debug, Clone, PartialEq)]
pub struct UndoSnapshot {
    pub groups: Vec<model::Group>,
    pub profiles: Vec<model::Profile>,
    pub alarms: Vec<model::Alarm>,
}

pub struct App {
    pub data: Data,
    pub path: PathBuf,
    pub tab: Tab,
    pub shared: Arc<SharedState>,
    pub root_ctx: egui::Context,
    pub app_icon: Option<egui::TextureHandle>,
    pub tray: Option<SharedTray>,
    pub tray_stop_item: Option<MenuItem>,
    pub tray_stop_enabled: bool,
    pub status_msg: Option<String>,
    pub selected_group: Option<Id>,
    pub draft: Option<ui::AlarmDraft>,
    pub confirm_delete_group: Option<Id>,
    pub confirm_delete_profile: Option<Id>,
    pub profile_draft: Option<ui::ProfileDraft>,
    pub selected_profile: Option<Id>,
    pub show_new_group: bool,
    pub new_group_name: String,
    pub rename_group_text: String,
    pub renaming_group: Option<Id>,
    pub rename_focus_pending: bool,
    pub ringing: Option<Ringing>,
    /// True while `ringing` is a profile Test preview (UI-local only;
    /// never entered into the scheduler-owned shared ringing state).
    pub test_ringing: bool,
    /// Last save_data failed (disk full/read-only): shown as a
    /// persistent status warning until a save succeeds again.
    pub save_failed: bool,
    /// Ringing identity the in-app popup was last positioned for
    /// (primary-monitor centering applies once per alarm).
    pub popup_positioned_for: Option<NaiveDateTime>,
    /// Ringing identity the in-app popup last took focus for.
    pub popup_focused_for: Option<NaiveDateTime>,
    pub missed: Vec<MissedItem>,
    pub countdown: CountdownState,
    pub stopwatch: StopwatchState,
    pub system24: bool,
    pub last_tick: NaiveDateTime,
    pub applied_dark: Option<bool>,
    pub wake_timer: platform::WakeTimer,
    pub wake_attempted_for: Option<NaiveDateTime>,
    pub last_autosave: Instant,
    pub debug_enabled: bool,
    pub last_heartbeat_sec: i64,
    pub titlebar_height: f32,
    pub window_change_at: Option<Instant>,
    pub alarms_scroll_offset: f32,
    pub time_combo_generation: u32,
    pub dragging_alarm: Option<Id>,
    pub drag_pointer: Option<egui::Pos2>,
    pub dragging_group: Option<Id>,
    pub group_drag_pointer: Option<egui::Pos2>,
    pub card_rects: std::collections::HashMap<Id, egui::Rect>,
    pub group_pill_rects: std::collections::HashMap<Id, egui::Rect>,
    pub undo_stack: Vec<UndoSnapshot>,
    pub redo_stack: Vec<UndoSnapshot>,
    /// Last committed (unchanged) data state + its hash. Undo history
    /// detection hashes the data each frame instead of deep-cloning
    /// it; the clone happens only on frames that actually change data.
    pub undo_state: UndoSnapshot,
    pub undo_hash: u64,
    pub suppress_history_once: bool,
    pub card_widths: std::collections::HashMap<String, f32>,
    pub profiles_scroll_offset: f32,
    pub countdown_scroll_offset: f32,
    pub stopwatch_scroll_offset: f32,
    pub settings_scroll_offset: f32,
    pub about_scroll_offset: f32,
    pub scroll_regions: Vec<(egui::Rect, ScrollKind)>,
}

pub fn now() -> NaiveDateTime {
    Local::now().naive_local()
}

pub fn data_path() -> PathBuf {
    if let Ok(p) = std::env::var("ALARM_CLOCK_DATA") {
        if !p.trim().is_empty() {
            return PathBuf::from(p);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("alarmclock-data.json");
        }
    }
    PathBuf::from("alarmclock-data.json")
}

pub fn load_data(path: &PathBuf) -> Data {
    match std::fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<Data>(text.trim_start_matches('\u{feff}')) {
            Ok(mut d) => {
                if d.profiles.is_empty() {
                    d.profiles.push(Profile::new("Default"));
                }
                d
            }
            Err(_) => {
                DATA_WAS_CORRUPT.store(true, Ordering::SeqCst);
                let corrupt = path.with_extension("json.corrupt");
                let _ = std::fs::rename(path, &corrupt);
                Data::default()
            }
        },
        Err(_) => Data::default(),
    }
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let path = data_path();
        let mut data = load_data(&path);
        setup_fonts(&cc.egui_ctx);
        setup_style(&cc.egui_ctx);
        let system24 = platform::system_uses_24h();
        // Sync the setting with the real Windows autostart state.
        platform::migrate_autostart_name();
        data.settings.run_at_startup = platform::autostart_enabled();

        let now = now();
        // Missed alarms: latest occurrence after the previous run, not yet fired.
        let mut missed: Vec<MissedItem> = Vec::new();
        if let Some(ls) = data.last_seen_at.as_deref().and_then(parse_shutter) {
            for a in &data.alarms {
                if !data.effectively_enabled(a) {
                    continue;
                }
                if let Some(occ) = a.latest_at_or_before(now) {
                    let key = a.occurrence_key(occ);
                    if occ > ls && occ <= now && a.last_fired_key.as_deref() != Some(key.as_str()) && now - occ <= Duration::days(7) {
                        missed.push(MissedItem {
                            alarm_id: a.id.clone(),
                            label: a.label.clone(),
                            when: occ,
                            profile_id: a.profile_id.clone(),
                        });
                    }
                }
            }
            missed.sort_by_key(|m| m.when);
        }

        let selected_group = data.settings.last_group_id.clone().filter(|id| data.group_by_id(id).is_some());
        let rename_group_text = selected_group
            .as_ref()
            .and_then(|id| data.group_by_id(id))
            .map(|g| g.name.clone())
            .unwrap_or_default();
        let selected_profile = data.profiles.first().map(|p| p.id.clone());
        let countdown_profile = data.profiles.first().map(|p| p.id.clone());
        let mut countdown_state = CountdownState {
            profile_id: countdown_profile,
            ..CountdownState::default()
        };
        if let Ok(Some(d)) = model::DateFormat::Iso.parse(&countdown_state.target_date.clone()) {
            countdown_state.target_date = data.settings.date_format.format_date(d);
        }
        // Restore persisted countdown configuration (run state itself
        // is transient and always starts stopped).
        {
            let saved = &data.countdown;
            if let Some(pid) = &saved.profile_id {
                if data.profile_by_id(pid).is_some() {
                    countdown_state.profile_id = Some(pid.clone());
                }
            }
            countdown_state.mode = match saved.mode {
                model::CdMode::Duration => CountdownMode::Duration,
                model::CdMode::Target => CountdownMode::Target,
            };
            countdown_state.h = saved.h;
            countdown_state.m = saved.m;
            countdown_state.sec = saved.sec;
            if !saved.target_date.trim().is_empty() {
                countdown_state.target_date = saved.target_date.clone();
            }
            if !saved.target_time.trim().is_empty() {
                countdown_state.target_time = saved.target_time.clone();
            }
            countdown_state.metronome = saved.metronome;
            if countdown_state.mode == CountdownMode::Duration {
                countdown_state.remaining_secs = (countdown_state.h * 3600 + countdown_state.m * 60 + countdown_state.sec) as f64;
            }
        }

        let app_icon_texture = load_app_icon().and_then(|(rgba, w, h, _)| {
            let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
            Some(cc.egui_ctx.load_texture("app-icon", img, egui::TextureOptions::default()))
        });
        let shared = Arc::new(SharedState::new());
        *SharedState::lock(&shared.countdown) = countdown_state.clone();
        install_tray_handlers(shared.clone(), cc.egui_ctx.clone());
        // Background scheduler: fires alarms/snoozes/countdown even while
        // the egui loop is suspended (window hidden in the tray).
        {
            let shared_t = shared.clone();
            let ctx_t = cc.egui_ctx.clone();
            let path_t = path.clone();
            std::thread::spawn(move || {
                // A panic in the scheduler must never silently kill alarm
                // firing: the panic hook logs it to crash.log, and the
                // loop restarts (fired-alarm marks in the data file and
                // shared state prevent duplicates).
                loop {
                    let shared_c = shared_t.clone();
                    let ctx_c = ctx_t.clone();
                    let path_c = path_t.clone();
                    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        scheduler_loop(shared_c, ctx_c, path_c)
                    })) {
                        Ok(()) => break,
                        Err(_) => {
                            debug_log_line("scheduler panicked; restarting after 1s (see crash.log)");
                            if shared_t.quit_requested.load(Ordering::SeqCst) {
                                break;
                            }
                            std::thread::sleep(std::time::Duration::from_secs(1));
                        }
                    }
                }
            });
        }

        let mut app = Self {
            data,
            path,
            tab: Tab::Alarms,
            shared,
            root_ctx: cc.egui_ctx.clone(),
            app_icon: app_icon_texture,
            tray: None,
            tray_stop_item: None,
            tray_stop_enabled: false,
            status_msg: None,
            selected_group,
            draft: None,
            confirm_delete_group: None,
            confirm_delete_profile: None,
            profile_draft: None,
            selected_profile,
            show_new_group: false,
            new_group_name: String::new(),
            rename_group_text,
            renaming_group: None,
            rename_focus_pending: false,
            ringing: None,
            test_ringing: false,
            save_failed: false,
            popup_positioned_for: None,
            popup_focused_for: None,
            missed,
            countdown: countdown_state,
            stopwatch: StopwatchState::default(),
            system24,
            last_tick: now,
            applied_dark: None,
            wake_timer: platform::WakeTimer::default(),
            wake_attempted_for: None,
            last_autosave: Instant::now(),
            debug_enabled: std::env::var("ALARM_CLOCK_DEBUG").map(|v| v != "0" && !v.is_empty()).unwrap_or(false),
            last_heartbeat_sec: -1,
            titlebar_height: 32.0,
            window_change_at: None,
            alarms_scroll_offset: 0.0,
            time_combo_generation: 0,
            dragging_alarm: None,
            drag_pointer: None,
            dragging_group: None,
            group_drag_pointer: None,
            card_rects: std::collections::HashMap::new(),
            group_pill_rects: std::collections::HashMap::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            undo_state: UndoSnapshot { groups: Vec::new(), profiles: Vec::new(), alarms: Vec::new() },
            undo_hash: 0,
            suppress_history_once: false,
            card_widths: std::collections::HashMap::new(),
            profiles_scroll_offset: 0.0,
            countdown_scroll_offset: 0.0,
            stopwatch_scroll_offset: 0.0,
            settings_scroll_offset: 0.0,
            about_scroll_offset: 0.0,
            scroll_regions: Vec::new(),
        };
        app.undo_state = app.snapshot_triple();
        app.undo_hash = app.data_hash();
        app.data.last_seen_at = Some(shutter(&now));
        app.save_data();
        if take_data_corrupt_warning() {
            app.set_status("Warning: data file was corrupt — started with defaults; backup saved as alarmclock-data.json.corrupt");
        }

        // Tray icon + right-click menu (best effort — the app works without it).
        if let Some(icon) = app.tray_normal_icon() {
            let menu = Menu::new();
            let toggle_item = MenuItem::with_id("toggle", s::TRAY_SHOW_HIDE, true, None);
            let new_alarm_item = MenuItem::with_id("new_alarm", s::TRAY_NEW_ALARM, true, None);
            let stop_item = MenuItem::with_id("stop_sound", s::TRAY_STOP_SOUND, false, None);
            let quit_item = MenuItem::with_id("quit", s::QUIT, true, None);
            let _ = menu.append(&toggle_item);
            let _ = menu.append(&new_alarm_item);
            let _ = menu.append(&PredefinedMenuItem::separator());
            let _ = menu.append(&stop_item);
            let _ = menu.append(&PredefinedMenuItem::separator());
            let _ = menu.append(&quit_item);
            app.tray_stop_item = Some(stop_item);
            match TrayIconBuilder::new()
                .with_tooltip(s::APP_NAME)
                .with_icon(icon)
                .with_menu(Box::new(menu))
                // tray-icon 0.28 defaults menu_on_left_click to true; we
                // want double-click to open, single click to do nothing,
                // and the menu on right-click only.
                .with_menu_on_left_click(false)
                .build()
            {
                Ok(tray) => {
                    let shared_tray = SharedTray(Arc::new(Mutex::new(tray)));
                    *SharedState::lock(&app.shared.tray) = Some(shared_tray.clone());
                    app.tray = Some(shared_tray);
                }
                Err(e) => app.status_msg = Some(format!("Tray icon unavailable: {e}")),
            }
        }
        app
    }

    pub fn uses_24(&self) -> bool {
        self.data.settings.time_format.uses_24h(self.system24)
    }

    pub fn set_status(&mut self, msg: impl Into<String>) {
        self.status_msg = Some(msg.into());
    }

    /// Append a line to the debug log when ALARM_CLOCK_DEBUG is set.
    /// Used to diagnose tray/event-loop issues; silent in normal runs.
    pub fn log_debug(&self, msg: &str) {
        debug_log_line(msg);
    }

    pub fn window_visible(&self) -> bool {
        self.shared.window_visible.load(Ordering::SeqCst)
    }

    pub fn quit_requested(&self) -> bool {
        self.shared.quit_requested.load(Ordering::SeqCst)
    }

    pub fn audio_stop(&self) {
        self.shared.stop_audio();
    }

    pub fn audio_is_playing(&self) -> bool {
        SharedState::lock(&self.shared.audio).is_playing()
    }

    pub fn audio_preview(&self, profile: &Profile) {
        let action = audio::resolve_profile(profile);
        SharedState::lock(&self.shared.audio).preview_action(action);
    }

    /// Profile editor Test: play the sound AND raise the actual alarm
    /// popup (in-app viewport) exactly as a real alarm would. The test
    /// ringing lives only in the UI mirror (`test_ringing`) — it never
    /// enters the scheduler-owned shared state, so Snooze/Dismiss stop
    /// the sound without creating a real snooze or touching real alarms.
    pub fn start_alarm_test(&mut self, profile: Profile) {
        if self.ringing.is_some() || self.test_ringing {
            self.audio_preview(&profile);
            return; // a real ringing (or test) already owns the popup
        }
        // Apply the full profile firing path, like a real alarm:
        // forced system volume, ducking other apps, monitor wake.
        if profile.force_system_volume {
            let r = {
                let mut vr = SharedState::lock(&self.shared.volume_restore);
                platform::force_system_volume(profile.force_volume_percent, &mut vr)
            };
            if let Err(e) = r {
                debug_log_line(&format!("test force volume failed: {e}"));
            }
        }
        if profile.duck_others {
            let mut dr = SharedState::lock(&self.shared.duck_restore);
            if let Err(e) = platform::duck_other_sessions(&mut dr, profile.duck_percent) {
                debug_log_line(&format!("test duck others failed: {e}"));
            }
        }
        if profile.turn_monitor {
            platform::turn_monitor_on();
        }
        self.audio_preview(&profile);
        let mut test_profile = profile;
        test_profile.show_message = true; // always show the window for the test
        self.ringing = Some(Ringing {
            items: vec![RingItem {
                alarm_id: "test".to_string(),
                label: s::TEST_ALARM.to_string(),
                occurrence: now(),
                profile: test_profile,
            }],
            started_at: now(),
        });
        self.test_ringing = true;
    }

    fn stop_alarm_test(&mut self) {
        self.test_ringing = false;
        self.ringing = None;
        // Don't cut/restore over a real alarm if one fired during the test.
        if SharedState::lock(&self.shared.ringing).is_none() {
            self.audio_stop();
            self.shared.restore_volume();
        }
        self.set_status(s::TEST_STOPPED);
    }

    pub fn restore_volume(&self) {
        self.shared.restore_volume();
    }

    /// The real app icon resized for the tray, falling back to the drawn clock.
    pub fn tray_normal_icon(&self) -> Option<Icon> {
        load_app_icon()
            .and_then(|(_, _, _, tray_rgba)| Icon::from_rgba(tray_rgba, 32, 32).ok())
            .or_else(|| make_tray_icon(false))
    }

    /// Persist window position/size/maximized (debounced: saves 800ms
    /// after the last change, so dragging doesn't thrash the disk).
    fn capture_window_rect(&mut self, ctx: &egui::Context) {
        // Minimized windows report minimized geometry here — never
        // persist it as the restore rect.
        let minimized = ctx.input(|i| i.viewport().minimized).unwrap_or(false);
        if self.window_visible() && !minimized {
            let outer = ctx.input(|i| i.viewport().outer_rect);
            let inner = ctx.input(|i| i.viewport().inner_rect);
            let maximized = ctx.input(|i| i.viewport().maximized);
            if let (Some(outer), Some(inner)) = (outer, inner) {
                let rect = [outer.min.x, outer.min.y, inner.width(), inner.height()];
                let changed = match self.data.settings.window_rect {
                    None => true,
                    Some(r) => (r[0] - rect[0]).abs() > 1.0 || (r[1] - rect[1]).abs() > 1.0 || (r[2] - rect[2]).abs() > 1.0 || (r[3] - rect[3]).abs() > 1.0,
                };
                let max_changed = maximized.map(|m| m != self.data.settings.window_maximized).unwrap_or(false);
                if changed || max_changed {
                    self.data.settings.window_rect = Some(rect);
                    if let Some(m) = maximized {
                        self.data.settings.window_maximized = m;
                    }
                    self.window_change_at = Some(Instant::now());
                }
            }
        }
        if let Some(t) = self.window_change_at {
            if t.elapsed() > std::time::Duration::from_millis(800) {
                self.window_change_at = None;
                self.save_data();
            }
        }
    }

    pub fn save_data(&mut self) {
        self.data.last_seen_at = Some(shutter(&now()));
        self.save_failed = !save_data_to(&self.path, &self.data);
    }

    fn data_hash(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.data.groups.hash(&mut h);
        self.data.profiles.hash(&mut h);
        self.data.alarms.hash(&mut h);
        h.finish()
    }

    fn snapshot_triple(&self) -> UndoSnapshot {
        UndoSnapshot {
            groups: self.data.groups.clone(),
            profiles: self.data.profiles.clone(),
            alarms: self.data.alarms.clone(),
        }
    }

    fn apply_snapshot(&mut self, s: UndoSnapshot) {
        self.data.groups = s.groups;
        self.data.profiles = s.profiles;
        self.data.alarms = s.alarms;
        self.wake_attempted_for = None;
    }

    /// Forward mouse-wheel scrolling to the current section when the
    /// pointer is over background areas outside any registered scroll
    /// rect (egui ScrollAreas only respond while hovering them).
    /// Wheel events over a scroll rect are left for egui to handle.
    fn forward_wheel_scroll(&mut self, ctx: &egui::Context) {
        if self.draft.is_some() {
            return;
        }
        let (delta, pointer_pos) = ctx.input(|i| (i.smooth_scroll_delta.y, i.pointer.latest_pos()));
        if delta == 0.0 {
            return;
        }
        let Some(p) = pointer_pos else { return };
        if self.scroll_regions.iter().any(|(r, _)| r.contains(p)) {
            return;
        }
        ctx.input_mut(|i| {
            i.smooth_scroll_delta = egui::Vec2::ZERO;
        });
        let off = match self.tab {
            Tab::Alarms => &mut self.alarms_scroll_offset,
            Tab::Profiles => &mut self.profiles_scroll_offset,
            Tab::Countdown => &mut self.countdown_scroll_offset,
            Tab::Stopwatch => &mut self.stopwatch_scroll_offset,
            Tab::Settings => &mut self.settings_scroll_offset,
            Tab::About => &mut self.about_scroll_offset,
        };
        *off = (*off - delta).max(0.0);
        ctx.request_repaint();
    }

    pub fn do_undo(&mut self) {
        if let Some(snap) = self.undo_stack.pop() {
            let cur = self.snapshot_triple();
            self.redo_stack.push(cur);
            self.apply_snapshot(snap);
            self.suppress_history_once = true;
            self.save_data();
            self.set_status(s::UNDONE);
        }
    }

    pub fn do_redo(&mut self) {
        if let Some(snap) = self.redo_stack.pop() {
            let cur = self.snapshot_triple();
            self.undo_stack.push(cur);
            self.apply_snapshot(snap);
            self.suppress_history_once = true;
            self.save_data();
            self.set_status(s::REDONE);
        }
    }

    pub fn palette(&self) -> ui::Palette {
        ui::Palette::for_dark_mode(self.data.settings.dark_mode)
    }

    fn apply_design(&mut self, ctx: &egui::Context) {
        let key = self.data.settings.dark_mode;
        if self.applied_dark == Some(key) {
            return;
        }
        self.applied_dark = Some(key);
        let pal = self.palette();
        let mut v = if pal.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.panel_fill = pal.bg;
        v.window_fill = pal.panel;
        v.extreme_bg_color = pal.input;
        v.widgets.noninteractive.bg_fill = pal.card;
        v.widgets.noninteractive.weak_bg_fill = pal.card;
        v.widgets.inactive.bg_fill = pal.card;
        v.widgets.inactive.weak_bg_fill = pal.input;
        v.widgets.hovered.bg_fill = pal.border;
        v.widgets.active.bg_fill = pal.accent;
        v.selection.bg_fill = pal.selection_bg();
        v.selection.stroke = egui::Stroke::new(1.0, pal.accent);
        v.hyperlink_color = pal.accent;
        v.warn_fg_color = pal.warning;
        v.error_fg_color = pal.danger;
        ctx.set_visuals(v);
        ctx.global_style_mut(|style| {
            style.spacing.item_spacing = egui::vec2(10.0, 10.0);
            style.spacing.interact_size = egui::vec2(48.0, 36.0);
            style.spacing.button_padding = egui::vec2(14.0, 8.0);
        });
    }

    pub fn countdown_remaining(&self) -> f64 {
        if self.countdown.running {
            if let Some(ends) = self.countdown.ends_at {
                ((ends - now()).num_milliseconds() as f64 / 1000.0).max(0.0)
            } else {
                self.countdown.remaining_secs
            }
        } else {
            self.countdown.remaining_secs
        }
    }

    /// Mirror the scheduler thread's ringing/countdown state for display.
    /// Firing itself lives in scheduler_loop (runs while UI is hidden).
    fn sync_from_shared(&mut self, _ctx: &egui::Context) {
        if !self.test_ringing {
            self.ringing = SharedState::lock(&self.shared.ringing).clone();
        }
        self.countdown = SharedState::lock(&self.shared.countdown).clone();
    }

    pub fn dismiss_ringing(&mut self, _ctx: &egui::Context) {
        if self.test_ringing {
            self.stop_alarm_test();
            return;
        }
        let had = SharedState::lock(&self.shared.ringing).take().is_some() || self.ringing.is_some();
        if !had {
            return;
        }
        self.ringing = None;
        self.audio_stop();
        self.restore_volume();
        // Pending alarms are fired by the scheduler thread next tick.
        if let Some(tray) = &self.tray {
            if let Some(icon) = self.tray_normal_icon() {
                let _ = tray.set_icon(Some(icon));
            }
        }
    }

    pub fn snooze_ringing(&mut self, _ctx: &egui::Context) {
        if self.test_ringing {
            self.stop_alarm_test();
            return;
        }
        let Some(ringing) = self.ringing.clone() else { return };
        let mins = ringing.items.first().map(|i| i.profile.snooze_minutes).unwrap_or(10).max(1);
        self.audio_stop();
        self.restore_volume();
        let until = now() + Duration::minutes(mins as i64);
        self.set_status(format!("Snoozed until {}", format_datetime(until, self.uses_24(), self.data.settings.date_format)));
        *SharedState::lock(&self.shared.ringing) = None;
        self.ringing = None;
        SharedState::lock(&self.shared.snoozes).push(SnoozeEntry { until, items: ringing.items });
        if let Some(tray) = &self.tray {
            if let Some(icon) = self.tray_normal_icon() {
                let _ = tray.set_icon(Some(icon));
            }
        }
    }

    /// Consume tray-thread handler results. Window toggling, quitting and
    /// audio-stop already happened immediately in the handlers (they must,
    /// because this loop is suspended while the window is hidden); here we
    /// only do loop-bound work: status text and opening the new-alarm draft.
    fn poll_tray(&mut self, _ctx: &egui::Context) {
        if self.shared.new_alarm_request.swap(false, Ordering::SeqCst) {
            self.tab = Tab::Alarms;
            self.draft = Some(ui::AlarmDraft::new_for(self));
        }
        let actions: Vec<TrayAction> = {
            let mut q = SharedState::lock(&self.shared.queue);
            q.drain(..).collect()
        };
        for action in actions {
            match action {
                TrayAction::MenuStop => self.set_status(s::SOUND_STOPPED_POPUP),
                TrayAction::Status(s) => self.set_status(s),
            }
        }
        // Keep the menu's "Stop sound" item in sync with ringing state.
        let ringing = self.ringing.is_some();
        if ringing != self.tray_stop_enabled {
            self.tray_stop_enabled = ringing;
            if let Some(item) = &self.tray_stop_item {
                item.set_enabled(ringing);
            }
        }
    }

    // Tray tooltip + flashing icon are owned solely by the scheduler
    // thread (single implementation, works while hidden too).

    fn rearm_wake_timer(&mut self) {
        let now = now();
        let mut earliest: Option<NaiveDateTime> = None;
        for a in &self.data.alarms {
            if !self.data.effectively_enabled(a) {
                continue;
            }
            let p = self.data.profile_for(a);
            if !p.wake_computer {
                continue;
            }
            if let Some(n) = a.next_after(now) {
                if earliest.map(|e| n < e).unwrap_or(true) {
                    earliest = Some(n);
                }
            }
        }
        match earliest {
            Some(when) => {
                if self.wake_attempted_for != Some(when) {
                    self.wake_attempted_for = Some(when);
                    if let Err(e) = self.wake_timer.arm(when) {
                        self.set_status(format!("Wake-from-sleep: {e}"));
                    }
                }
            }
            None => {
                if self.wake_attempted_for.is_some() {
                    self.wake_attempted_for = None;
                    self.wake_timer.disarm();
                }
            }
        }
    }

    fn quit(&mut self, ctx: &egui::Context) {
        self.log_debug("quit() called");
        self.audio_stop();
        self.restore_volume();
        // Remove the tray icon explicitly: SharedState is kept alive by
        // the tray-handler closures after App drops, so the TrayIcon
        // itself would never be dropped (no NIM_DELETE → ghost icon).
        if let Some(tray) = &self.tray {
            let _ = tray.set_visible(false);
        }
        self.save_data();
        self.shared.quit_requested.store(true, Ordering::SeqCst);
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

/// Native window title-bar text: "Friday, 11 December 2026, 12:30:10 PM - WakeTheRustApp"
/// (time part follows the app's 12h/24h setting).
pub fn window_title(dt: NaiveDateTime, use24: bool, date_format: model::DateFormat) -> String {
    let time = if use24 {
        dt.format("%H:%M:%S").to_string()
    } else {
        format!("{} {}", dt.format("%I:%M:%S"), dt.format("%p"))
    };
    format!("{}, {}, {} - {} {}", dt.format("%A"), date_format.format_date(dt.date()), time, s::APP_NAME, s::APP_VERSION)
}

pub fn display_label(label: &str) -> String {
    if label.trim().is_empty() {
        "Alarm".to_string()
    } else {
        label.to_string()
    }
}

pub fn save_data_to(path: &PathBuf, data: &Data) -> bool {
    let tmp = PathBuf::from(format!("{}.tmp", path.display()));
    let Ok(text) = serde_json::to_string_pretty(data) else { return false };
    if std::fs::write(&tmp, text).is_err() {
        return false;
    }
    // std::fs::rename replaces an existing destination on Windows
    // (MoveFileEx with REPLACE_EXISTING): no remove-first window where
    // readers (scheduler reload) could observe a missing file.
    std::fs::rename(&tmp, path).is_ok()
}

/// Set by `load_data` when the data file failed to parse and was
/// quarantined to `.corrupt`; consumed once by whoever loads next
/// (App::new at startup, scheduler on reload) to warn the user.
static DATA_WAS_CORRUPT: AtomicBool = AtomicBool::new(false);

fn take_data_corrupt_warning() -> bool {
    DATA_WAS_CORRUPT.swap(false, Ordering::SeqCst)
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        // A panic in UI code must not take the whole process (and the
        // alarm scheduler with it) down: skip the faulty frame. The
        // panic hook has already logged it to crash.log.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.ui_inner(ui, frame);
        }));
        if result.is_err() {
            debug_log_line("ui() panicked; frame skipped (see crash.log)");
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        }
    }
}

impl App {
    fn ui_inner(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx_owned = ui.ctx().clone();
        let ctx = &ctx_owned;
        // Hidden in the tray: eframe ≥0.34 still calls ui() for
        // invisible windows on heartbeat repaints. Rendering here is
        // actively harmful — creating the alarm child viewport under
        // an invisible parent can block the main thread forever (no
        // redraw ever arrives for it), freezing tray + alarm path.
        // The scheduler thread owns firing/audio and the popup
        // subprocess owns the alarm window while hidden; the UI
        // mirror resyncs on the next visible frame.
        if !self.shared.window_visible.load(Ordering::SeqCst) {
            return;
        }
        self.forward_wheel_scroll(ctx);
        self.scroll_regions.clear();
        {
            let sec = now().and_utc().timestamp();
            if sec != self.last_heartbeat_sec {
                self.last_heartbeat_sec = sec;
                self.log_debug(&format!("tick visible={}", self.window_visible()));
                // Keep the native title bar showing the full date/time clock.
                ctx.send_viewport_cmd(egui::ViewportCommand::Title(window_title(now(), self.uses_24(), self.data.settings.date_format)));
            }
        }
        self.apply_design(ctx);
        self.poll_tray(ctx);
        if self.save_failed {
            self.set_status("Warning: could not save data file (disk full or read-only?)");
        }
        self.capture_window_rect(ctx);

        // Closing the window hides to tray (alarms must keep running).
        if ctx.input(|i| i.viewport().close_requested()) && !self.quit_requested() {
            self.log_debug("close requested -> hide to tray");
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.shared.window_visible.store(false, Ordering::SeqCst);
            self.save_data();
            platform::trim_working_set();
        }

        self.sync_from_shared(ctx);
        self.rearm_wake_timer();

        // Periodic last_seen update so missed-alarm detection stays accurate.
        if self.last_autosave.elapsed().as_secs() >= 60 {
            self.last_autosave = Instant::now();
            self.save_data();
        }

        let frame_hash0 = self.data_hash();
        let pal = self.palette();
        // The collapse strip overlays the first 12px of the main area, so
        // the content margin there is 28px — leaving a visible 16px gap
        // after the strip.
        let content_left: i8 = 28;
        // Sidebar collapse strip is drawn *before* the title bar panel so
        // the title bar always paints above it (it also starts below the
        // measured title-bar height — see render_sidebar_collapse_strip).
        self.render_sidebar_collapse_strip(ui, &pal);
        // Custom frameless title bar (VSCode-grey), spanning the full width.
        egui::Panel::top("titlebar")
            .frame(
                egui::Frame::NONE.fill(pal.titlebar).inner_margin(egui::Margin {
                    left: 12,
                    right: 0,
                    top: 0,
                    bottom: 0,
                }),
            )
            .show(ui, |ui| self.render_titlebar(ui, &pal));
        egui::Panel::left("nav_rail")
                .exact_size(if self.data.settings.sidebar_collapsed { 72.0 } else { 220.0 })
                .resizable(false)
                .frame(egui::Frame::NONE.fill(pal.panel).inner_margin(egui::Margin::same(12)))
                .show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                        .show(ui, |ui| self.render_sidebar(ui, &pal));
                });

        // Header: title, live clock, next alarm, quit.
        egui::Panel::top("header")
            .frame(
                egui::Frame::NONE.fill(pal.panel).inner_margin(egui::Margin {
                    left: content_left,
                    right: 16,
                    top: 8,
                    bottom: 8,
                }),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if let Some(msg) = self.status_msg.clone() {
                        // Truncate dynamically to the width actually available
                        // before the Undo/Redo/toggle/Quit group on the right,
                        // so the text never runs underneath those controls.
                        let painter = ui.painter();
                        let btn_w = |label: &str| {
                            (painter
                                .layout_no_wrap(label.to_owned(), egui::FontId::proportional(ui::T_BUTTON), egui::Color32::WHITE)
                                .rect
                                .width()
                                + 32.0)
                            .max(46.0)
                        };
                        let spacing = ui.spacing().item_spacing.x;
                        let right_w = btn_w("Undo") + btn_w("Redo") + 13.0 + 22.0 + 46.0 + 22.0 + 13.0 + 38.0 + spacing * 7.0;
                        let max_w = (ui.available_width() - right_w - spacing - 8.0).max(0.0);
                        let measure = |s: &str| {
                            painter
                                .layout_no_wrap(s.to_owned(), egui::FontId::proportional(14.0), egui::Color32::WHITE)
                                .rect
                                .width()
                        };
                        let msg_disp: String = if measure(&msg) <= max_w {
                            msg
                        } else {
                            let chars: Vec<char> = msg.chars().collect();
                            let (mut lo, mut hi) = (0usize, chars.len());
                            while lo < hi {
                                let mid = (lo + hi + 1) / 2;
                                let cand: String = chars[..mid].iter().collect::<String>() + "...";
                                if measure(&cand) <= max_w {
                                    lo = mid;
                                } else {
                                    hi = mid - 1;
                                }
                            }
                            let cand: String = chars[..lo].iter().collect::<String>() + "...";
                            if measure(&cand) <= max_w { cand } else { String::new() }
                        };
                        ui.add(
                            egui::Label::new(egui::RichText::new(msg_disp).size(14.0).color(pal.danger))
                                .selectable(false),
                        );
                        ui.add_space(8.0);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui::glyph_button(ui, ui::IconKind::Power, pal.danger, &pal, 38.0, s::QUIT) {
                            self.quit(ctx);
                        }
                        // "moon — slider — sun | Quit": slider knob toward the
                        // sun (right) = light mode, toward the moon = dark mode.
                        let (srect, _) = ui.allocate_exact_size(egui::vec2(13.0, 24.0), egui::Sense::hover());
                        ui.painter().line_segment(
                            [
                                egui::pos2(srect.center().x, srect.top() + 2.0),
                                egui::pos2(srect.center().x, srect.bottom() - 2.0),
                            ],
                            egui::Stroke::new(1.0, pal.border),
                        );
                        let (sun_rect, _) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::click());
                        ui::paint_icon(ui.painter(), sun_rect.center(), 20.0, ui::IconKind::Sun, pal.warning, pal.panel);
                        let mut light = !self.data.settings.dark_mode;
                        if ui::switch(ui, &mut light, &pal) {
                            self.data.settings.dark_mode = !light;
                            self.applied_dark = None;
                            self.save_data();
                        }
                        let (moon_rect, _) = ui.allocate_exact_size(egui::vec2(22.0, 22.0), egui::Sense::click());
                        ui::paint_icon(ui.painter(), moon_rect.center(), 20.0, ui::IconKind::Moon, pal.warning, pal.panel);
                        let (srect2, _) = ui.allocate_exact_size(egui::vec2(13.0, 24.0), egui::Sense::hover());
                        ui.painter().line_segment(
                            [
                                egui::pos2(srect2.center().x, srect2.top() + 2.0),
                                egui::pos2(srect2.center().x, srect2.bottom() - 2.0),
                            ],
                            egui::Stroke::new(1.0, pal.border),
                        );
                        let redo_enabled = !self.redo_stack.is_empty();
                        if ui::painted_button_inner(ui, None, pal.violet, "Redo", ui::BtnMode::Secondary, &pal, 38.0, redo_enabled) {
                            self.do_redo();
                        }
                        let undo_enabled = !self.undo_stack.is_empty();
                        if ui::painted_button_inner(ui, None, pal.accent, "Undo", ui::BtnMode::Secondary, &pal, 38.0, undo_enabled) {
                            self.do_undo();
                        }
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE.fill(pal.bg).inner_margin(egui::Margin {
                    left: content_left,
                    right: 16,
                    top: 12,
                    bottom: 12,
                }),
            )
            .show(ui, |ui| match self.tab {
            Tab::Alarms => self.render_alarms(ui),
            Tab::Profiles => {
                let mut off = self.profiles_scroll_offset;
                let rect = ui::render_scrolled(ui, "profiles", &mut off, &pal, |ui| self.render_profiles(ui));
                self.scroll_regions.push((rect, ScrollKind::Profiles));
                self.profiles_scroll_offset = off;
            }
            Tab::Countdown => {
                let mut off = self.countdown_scroll_offset;
                let rect = ui::render_scrolled(ui, "countdown", &mut off, &pal, |ui| self.render_countdown(ui));
                self.scroll_regions.push((rect, ScrollKind::Countdown));
                self.countdown_scroll_offset = off;
            }
            Tab::Stopwatch => {
                let mut off = self.stopwatch_scroll_offset;
                let rect = ui::render_scrolled(ui, "stopwatch", &mut off, &pal, |ui| self.render_stopwatch(ui));
                self.scroll_regions.push((rect, ScrollKind::Stopwatch));
                self.stopwatch_scroll_offset = off;
            }
            Tab::Settings => {
                let mut off = self.settings_scroll_offset;
                let rect = ui::render_scrolled(ui, "settings", &mut off, &pal, |ui| self.render_settings(ui));
                self.scroll_regions.push((rect, ScrollKind::Settings));
                self.settings_scroll_offset = off;
            }
            Tab::About => {
                let mut off = self.about_scroll_offset;
                let rect = ui::render_scrolled(ui, "about", &mut off, &pal, |ui| self.render_about(ui));
                self.scroll_regions.push((rect, ScrollKind::About));
                self.about_scroll_offset = off;
            }
        });

        self.render_alarm_editor(ctx);
        self.render_confirmations(ctx);
        self.render_missed_window(ctx);
        self.render_alarm_viewport(ctx);
        self.render_resize_grips(ui);

        // History: if this frame changed groups/profiles/alarms (via UI
        // actions), push the pre-change snapshot for Undo. Undo/Redo's own
        // changes are suppressed via suppress_history_once.
        let frame_hash1 = self.data_hash();
        if !self.suppress_history_once && frame_hash1 != frame_hash0 {
            self.undo_stack.push(self.undo_state.clone());
            if self.undo_stack.len() > 50 {
                self.undo_stack.remove(0);
            }
            self.redo_stack.clear();
        }
        self.suppress_history_once = false;
        if frame_hash1 != self.undo_hash {
            self.undo_state = self.snapshot_triple();
            self.undo_hash = frame_hash1;
        }
        // Write countdown edits (UI mirror) back to the shared state
        // the scheduler thread reads.
        *SharedState::lock(&self.shared.countdown) = self.countdown.clone();
        // Persist countdown configuration changes (autosaved like
        // everything else; run state itself stays transient).
        {
            let saved = model::CountdownSettings {
                profile_id: self.countdown.profile_id.clone(),
                mode: match self.countdown.mode {
                    CountdownMode::Duration => model::CdMode::Duration,
                    CountdownMode::Target => model::CdMode::Target,
                },
                h: self.countdown.h,
                m: self.countdown.m,
                sec: self.countdown.sec,
                target_date: self.countdown.target_date.clone(),
                target_time: self.countdown.target_time.clone(),
                metronome: self.countdown.metronome,
            };
            if saved != self.data.countdown {
                self.data.countdown = saved;
                self.save_data();
            }
        }
        // Stopwatch running in its tab while visible: repaint capped
        // at the monitor's refresh rate so the tenths count smoothly.
        // Everywhere else keep the throttled 100ms (10fps) cadence.
        let stopwatch_fast = self.tab == Tab::Stopwatch && self.stopwatch.running() && self.shared.window_visible.load(Ordering::SeqCst);
        if stopwatch_fast {
            match ctx.input(|i| i.viewport().monitor_refresh_rate) {
                Some(hz) if hz > 0.0 => ctx.request_repaint_after(std::time::Duration::from_secs_f32(1.0 / hz)),
                _ => ctx.request_repaint(),
            }
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
}

/// Use the native Windows UI font (Segoe UI) when available — it rasterizes
/// much crisper than egui's thin default Ubuntu-Light at small sizes, which
/// was the main cause of the "blurry" look (display scaling here is 100%).
/// Falls back to egui's bundled fonts on Linux/macOS.
fn setup_fonts(ctx: &egui::Context) {
    // Restrict to Segoe UI + Consolas only: egui's bundled default fonts
    // (Ubuntu-Light, Hack, Noto Emoji) are dropped entirely, so their
    // bytes and any fallback glyph cache never enter the font atlas.
    let segoe = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf").ok();
    let consola = std::fs::read(r"C:\Windows\Fonts\consola.ttf").ok();
    if let Some(bytes) = segoe {
        let mut defs = egui::FontDefinitions::default();
        defs.font_data.clear();
        defs.families.clear();
        defs.font_data.insert("Segoe UI".to_owned(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
        defs.families
            .entry(egui::FontFamily::Proportional)
            .or_default()
            .push("Segoe UI".to_owned());
        if let Some(bytes) = consola {
            defs.font_data.insert("Consolas".to_owned(), std::sync::Arc::new(egui::FontData::from_owned(bytes)));
            defs.families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .push("Consolas".to_owned());
        } else {
            defs.families
                .entry(egui::FontFamily::Monospace)
                .or_default()
                .push("Segoe UI".to_owned());
        }
        ctx.set_fonts(defs);
    }
}

/// Bigger text and roomier controls — the first build's tiny buttons and
/// sparse layout were the other half of the "cheap/empty" first impression.
fn setup_style(ctx: &egui::Context) {
    ctx.global_style_mut(|style| {
        style.spacing.item_spacing = egui::vec2(10.0, 9.0);
        style.spacing.button_padding = egui::vec2(16.0, 9.0);
        style.spacing.interact_size = egui::vec2(48.0, 34.0);
        // Scroll bars float in an overlay layer on top of the content
        // (always drawn when content overflows) at 6px width. Fully
        // opaque even when dormant — egui's default "floating"
        // preset leaves the dormant handle/track transparent
        // (opacity 0), which made the bar effectively invisible
        // until hovered/scrolled.
        style.spacing.scroll.floating = true;
        style.spacing.scroll.bar_width = 6.0;
        style.spacing.scroll.floating_width = 6.0;
        style.spacing.scroll.dormant_background_opacity = 1.0;
        style.spacing.scroll.dormant_handle_opacity = 1.0;
        style.spacing.scroll.active_background_opacity = 1.0;
        style.spacing.scroll.active_handle_opacity = 1.0;
        style.spacing.scroll.interact_background_opacity = 1.0;
        style.spacing.scroll.interact_handle_opacity = 1.0;
        style.spacing.window_margin = egui::Margin::same(12);
        let prop = egui::FontFamily::Proportional;
        let mono = egui::FontFamily::Monospace;
        style.text_styles.insert(egui::TextStyle::Body, egui::FontId::new(16.0, prop.clone()));
        style.text_styles.insert(egui::TextStyle::Button, egui::FontId::new(16.0, prop.clone()));
        style.text_styles.insert(egui::TextStyle::Heading, egui::FontId::new(24.0, prop.clone()));
        style.text_styles.insert(egui::TextStyle::Small, egui::FontId::new(13.0, prop));
        style.text_styles.insert(egui::TextStyle::Monospace, egui::FontId::new(15.0, mono));
    });
}

/// Decode the embedded .ico: returns (largest-frame RGBA, w, h, 32x32 tray RGBA).
pub fn load_app_icon() -> Option<(Vec<u8>, u32, u32, Vec<u8>)> {
    let bytes = include_bytes!("../WakeTheRustApp.ico");
    let reader = image::ImageReader::with_format(std::io::Cursor::new(bytes.as_slice()), image::ImageFormat::Ico);
    // decode() yields the largest frame in the .ico.
    let dyn_img = reader.decode().ok()?;
    let (w, h) = (dyn_img.width(), dyn_img.height());
    let rgba = dyn_img.to_rgba8().into_raw();
    let tray = dyn_img.resize_exact(32, 32, image::imageops::FilterType::Triangle).to_rgba8().into_raw();
    Some((rgba, w, h, tray))
}

pub fn make_tray_icon(alert: bool) -> Option<Icon> {
    let size: u32 = 32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let c = (size as f32 - 1.0) / 2.0;
    let ring: (u8, u8, u8) = if alert { (255, 90, 60) } else { (70, 130, 200) };
    let hand: (u8, u8, u8) = if alert { (255, 210, 180) } else { (240, 245, 255) };
    let dist_point_segment = |px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32| -> f32 {
        let dx = bx - ax;
        let dy = by - ay;
        let len2 = dx * dx + dy * dy;
        let t = if len2 == 0.0 { 0.0 } else { ((px - ax) * dx + (py - ay) * dy) / len2 }.clamp(0.0, 1.0);
        let x = ax + t * dx;
        let y = ay + t * dy;
        ((px - x) * (px - x) + (py - y) * (py - y)).sqrt()
    };
    for y in 0..size as i32 {
        for x in 0..size as i32 {
            let px = x as f32;
            let py = y as f32;
            let d = ((px - c) * (px - c) + (py - c) * (py - c)).sqrt() / c;
            let idx = ((y as u32 * size + x as u32) * 4) as usize;
            let set = |idx: usize, col: (u8, u8, u8), a: u8, rgba: &mut Vec<u8>| {
                rgba[idx] = col.0;
                rgba[idx + 1] = col.1;
                rgba[idx + 2] = col.2;
                rgba[idx + 3] = a;
            };
            if (0.78..=1.0).contains(&d) {
                set(idx, ring, 255, &mut rgba);
            }
            // hands: to 12 and to ~4 o'clock
            let h1 = dist_point_segment(px, py, c, c, c, c - c * 0.55);
            let h2 = dist_point_segment(px, py, c, c, c + c * 0.4, c + c * 0.38);
            if h1 < 1.6 || h2 < 1.6 {
                set(idx, hand, 255, &mut rgba);
            }
            if ((px - c) * (px - c) + (py - c) * (py - c)).sqrt() < 1.8 {
                set(idx, hand, 255, &mut rgba);
            }
        }
    }
    Icon::from_rgba(rgba, size, size).ok()
}

/// Minimal egui app for the `--popup` subprocess: shows only the alarm
/// popup (this process is a normal single-window app, so its buttons
/// always receive input — unlike a child viewport of a hidden root).
/// Ringing state arrives over stdin; Snooze/Dismiss/window-close are
/// reported as one line on stdout, then the process exits.
struct PopupApp {
    ringing: Ringing,
    pal: ui::Palette,
    use24: bool,
    date_format: model::DateFormat,
    done: bool,
    focused: bool,
    parent_pid: u32,
    sized_for: Option<(usize, bool)>,
}

impl PopupApp {
    fn write_action(&self, action: &str, snooze_minutes: u32) {
        use std::io::Write;
        let line = if action == "snooze" {
            format!("snooze {snooze_minutes}\n")
        } else {
            "dismiss\n".to_string()
        };
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(line.as_bytes());
        let _ = out.flush();
    }
    fn finish(&mut self, ctx: &egui::Context, action: &str, snooze_minutes: u32) {
        if self.done {
            return;
        }
        self.write_action(action, snooze_minutes);
        self.done = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

impl eframe::App for PopupApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx_owned = ui.ctx().clone();
        let ctx = &ctx_owned;
        // Window close (OS title-bar X) counts as Dismiss.
        if ctx.input(|i| i.viewport().close_requested()) {
            self.finish(ctx, "dismiss", 0);
            return;
        }
        if self.ringing.items.is_empty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if !self.focused {
            // Take focus on activation (always-on-top alone doesn't
            // guarantee foreground activation for a spawned process).
            self.focused = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
            platform::win32_force_foreground_current();
        }
        if self.parent_pid != 0 && !platform::process_alive(self.parent_pid) {
            // Main process died (quit/killed/crashed): don't orphan.
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        {
            // Size the window to its actual contents (once, plus when
            // the overdue line appears at 5s). First sizing also
            // re-centers on the primary monitor for the final size.
            let overdue = (now() - self.ringing.started_at).num_seconds() > 5;
            let key = (self.ringing.items.len(), overdue);
            if self.sized_for != Some(key) {
                let first = self.sized_for.is_none();
                self.sized_for = Some(key);
                let size = ui::popup_window_size(ui.painter(), &self.ringing, overdue);
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
                if first {
                    if let Some((cx, cy)) = platform::primary_monitor_center(size.x, size.y) {
                        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::Pos2::new(cx, cy)));
                    }
                }
            }
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(500));
        let pal = self.pal;
        let mut do_snooze = false;
        let mut do_dismiss = false;
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(pal.panel).inner_margin(egui::Margin::same(16)))
            .show(ui, |ui| {
                let (snooze, dismiss) = ui::alarm_popup_contents(ui, &self.ringing, &pal, self.use24, self.date_format);
                do_snooze = snooze;
                do_dismiss = dismiss;
            });
        if do_snooze {
            let mins = self.ringing.items.first().map(|i| i.profile.snooze_minutes).unwrap_or(10).max(1);
            self.finish(ctx, "snooze", mins);
        } else if do_dismiss {
            self.finish(ctx, "dismiss", 0);
        }
    }
}

fn run_alarm_popup() {
    let parent_pid: u32 = std::env::args().nth(2).and_then(|a| a.parse().ok()).unwrap_or(0);
    // Ringing state arrives over stdin from the engine (main) process.
    use std::io::Read;
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let ringing = serde_json::from_str::<Ringing>(&input).unwrap_or_else(|_| Ringing { items: Vec::new(), started_at: now() });
    let settings = load_data(&data_path()).settings;
    let pal = ui::Palette::for_dark_mode(settings.dark_mode);
    let use24 = settings.time_format.uses_24h(platform::system_uses_24h());
    let date_format = settings.date_format;
    let mut viewport_builder = egui::ViewportBuilder::default()
        .with_title(s::ALARMS)
        .with_decorations(false)
        .with_resizable(false)
        .with_always_on_top()
        .with_inner_size([580.0, 340.0]);
    if let Some((cx, cy)) = platform::primary_monitor_center(580.0, 340.0) {
        viewport_builder = viewport_builder.with_position(egui::Pos2::new(cx, cy));
    }
    if let Some((rgba, w, h, _)) = load_app_icon() {
        viewport_builder = viewport_builder.with_icon(egui::IconData { rgba, width: w, height: h });
    }
    let options = eframe::NativeOptions {
        viewport: viewport_builder,
        glow_options: eframe::egui_glow::GlowConfiguration { vsync: true, ..Default::default() },
        ..Default::default()
    };
    let _ = eframe::run_native(
        s::ALARMS,
        options,
        Box::new(move |cc| {
            setup_fonts(&cc.egui_ctx);
            setup_style(&cc.egui_ctx);
            let mut v = if pal.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
            v.panel_fill = pal.bg;
            v.window_fill = pal.panel;
            v.extreme_bg_color = pal.input;
            cc.egui_ctx.set_visuals(v);
            Ok(Box::new(PopupApp { ringing, pal, use24, date_format, done: false, focused: false, parent_pid, sized_for: None }))
        }),
    );
}

fn main() {
    install_panic_hook();
    // Popup-subprocess mode: separate process, no single-instance lock
    // (the tray process holds it), no tray icon, no scheduler thread.
    if std::env::args().any(|a| a == "--popup") {
        run_alarm_popup();
        return;
    }
    let _single = match single_instance::SingleInstance::new("AlarmClock-Rust-Egui-App") {
        Ok(inst) => {
            if !inst.is_single() {
                return; // another instance is already running (tray)
            }
            Some(inst)
        }
        Err(_) => None,
    };

    let saved = load_data(&data_path());
    let mut viewport_builder = egui::ViewportBuilder::default()
        .with_title(s::APP_NAME)
        .with_decorations(false)
        .with_inner_size([900.0, 600.0])
        .with_min_inner_size([640.0, 420.0]);
    if let Some(r) = saved.settings.window_rect {
        viewport_builder = viewport_builder
            .with_position(egui::Pos2::new(r[0], r[1]))
            .with_inner_size([r[2].max(400.0), r[3].max(300.0)]);
    }
    if saved.settings.window_maximized {
        viewport_builder = viewport_builder.with_maximized(true);
    }
    if let Some((rgba, w, h, _)) = load_app_icon() {
        viewport_builder = viewport_builder.with_icon(egui::IconData { rgba, width: w, height: h });
    }
    let options = eframe::NativeOptions {
        viewport: viewport_builder,
        glow_options: eframe::egui_glow::GlowConfiguration { vsync: true, ..Default::default() },
        ..Default::default()
    };
    let _ = eframe::run_native(
        s::APP_NAME,
        options,
        Box::new(|cc| {
            let app = App::new(cc);
            Ok(Box::new(app))
        }),
    );
}
