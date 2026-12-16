//! OS glue: system time format detection, forced Windows volume,
//! monitor power, wake-from-sleep scheduling, autostart.
//! Non-Windows platforms get safe stubs where the API differs.

use chrono::NaiveDateTime;
use std::path::PathBuf;

// ---------------- system 12h/24h detection ----------------

pub fn system_uses_24h() -> bool {
    #[cfg(windows)]
    {
        if let Some(v) = windows_system_uses_24h() {
            return v;
        }
    }
    true
}

#[cfg(windows)]
fn windows_system_uses_24h() -> Option<bool> {
    use windows::core::PCWSTR;
    use windows::Win32::Globalization::{GetTimeFormatEx, TIME_FORMAT_FLAGS};
    // Ask Windows to format a time using the "tt" (AM/PM designator) pattern.
    // In a 12-hour locale we get back e.g. "AM"; in a 24-hour locale we get "".
    // TIME_NOUSEROVERRIDE (0x8000_0000) makes it use the system locale settings.
    let mut buf = [0u16; 8];
    let fmt: Vec<u16> = "tt\0".encode_utf16().collect();
    let len = unsafe {
        GetTimeFormatEx(
            PCWSTR::null(),
            TIME_FORMAT_FLAGS(0x8000_0000),
            None,
            PCWSTR(fmt.as_ptr()),
            Some(&mut buf[..]),
        )
    };
    if len <= 1 {
        Some(true) // just the NUL terminator (or failure) -> no AM/PM designator
    } else {
        Some(false)
    }
}

// ---------------- forced system volume (Windows) ----------------

#[derive(Debug, Default, Clone)]
pub struct VolumeRestore {
    pub active: bool,
    pub scalar: f32,
    pub muted: bool,
}

pub fn force_system_volume(percent: u8, restore: &mut VolumeRestore) -> Result<(), String> {
    #[cfg(windows)]
    {
        return windows_force_volume(percent, restore);
    }
    #[cfg(not(windows))]
    {
        let _ = (percent, restore);
        Err("force-volume is implemented for Windows in this build".to_string())
    }
}

pub fn restore_system_volume(restore: &mut VolumeRestore) {
    if !restore.active {
        return;
    }
    #[cfg(windows)]
    {
        let _ = windows_set_volume(restore.scalar, restore.muted);
    }
    restore.active = false;
}

#[cfg(windows)]
fn windows_default_device() -> Result<windows::Win32::Media::Audio::IMMDevice, String> {
    use windows::Win32::Media::Audio::{eMultimedia, eRender, IMMDeviceEnumerator, MMDeviceEnumerator};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};
    // Initialize COM (MTA) once per thread instead of leaking a
    // reference on every volume call.
    thread_local! {
        static COM_MTA_INIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    COM_MTA_INIT.with(|c| {
        if !c.get() {
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            c.set(true);
        }
    });
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| format!("audio enumerator: {e}"))?;
        enumerator
            .GetDefaultAudioEndpoint(eRender, eMultimedia)
            .map_err(|e| format!("default audio endpoint: {e}"))
    }
}

#[cfg(windows)]
fn windows_endpoint_volume() -> Result<windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume, String> {
    use windows::Win32::System::Com::CLSCTX_ALL;
    let device = windows_default_device()?;
    unsafe {
        let volume: windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume =
            device.Activate(CLSCTX_ALL, None).map_err(|e| format!("activate volume: {e}"))?;
        Ok(volume)
    }
}

/// Sessions ducked by `duck_other_sessions` (original volume each),
/// restored by `restore_ducked_sessions`.
#[derive(Default)]
pub struct DuckRestore {
    #[cfg(windows)]
    pub sessions: Vec<(windows::Win32::Media::Audio::ISimpleAudioVolume, f32)>,
    #[cfg(not(windows))]
    pub sessions: Vec<()>,
}

// SAFETY: DuckRestore is only accessed under SharedState.duck_restore
// (a Mutex), so all session COM calls are serialized; the underlying
// MTA COM objects are thread-safe across apartments.
unsafe impl Send for DuckRestore {}
unsafe impl Sync for DuckRestore {}

/// Lower every *other* process's audio session volume to `percent`
/// of its current level (our own sessions untouched), remembering
/// originals for restore.
pub fn duck_other_sessions(restore: &mut DuckRestore, percent: u8) -> Result<(), String> {
    restore_ducked_sessions(restore);
    #[cfg(windows)]
    {
        return windows_duck_others(restore, percent);
    }
    #[cfg(not(windows))]
    {
        let _ = restore;
        Err("audio ducking is implemented for Windows in this build".to_string())
    }
}

pub fn restore_ducked_sessions(restore: &mut DuckRestore) {
    #[cfg(windows)]
    {
        for (vol, orig) in restore.sessions.drain(..) {
            let _ = unsafe { vol.SetMasterVolume(orig.clamp(0.0, 1.0), std::ptr::null()) };
        }
    }
    #[cfg(not(windows))]
    {
        restore.sessions.clear();
    }
}

#[cfg(windows)]
fn windows_duck_others(restore: &mut DuckRestore, percent: u8) -> Result<(), String> {
    use windows::core::Interface;
    use windows::Win32::Media::Audio::{IAudioSessionControl2, IAudioSessionManager2, ISimpleAudioVolume};
    use windows::Win32::System::Com::CLSCTX_ALL;
    let device = windows_default_device()?;
    unsafe {
        let mgr: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None).map_err(|e| format!("activate session manager: {e}"))?;
        let enumerator = mgr.GetSessionEnumerator().map_err(|e| format!("session enumerator: {e}"))?;
        let count = enumerator.GetCount().map_err(|e| format!("session count: {e}"))?;
        let own_pid = std::process::id();
        for i in 0..count {
            let Ok(session) = enumerator.GetSession(i as i32) else { continue };
            let Ok(ctl2) = session.cast::<IAudioSessionControl2>() else { continue };
            let Ok(pid) = ctl2.GetProcessId() else { continue };
            if pid == own_pid {
                continue;
            }
            let Ok(vol) = ctl2.cast::<ISimpleAudioVolume>() else { continue };
            let Ok(cur) = vol.GetMasterVolume() else { continue };
            if vol.SetMasterVolume((cur * (percent as f32 / 100.0)).clamp(0.0, 1.0), std::ptr::null()).is_ok() {
                restore.sessions.push((vol, cur));
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
fn windows_force_volume(percent: u8, restore: &mut VolumeRestore) -> Result<(), String> {
    let volume = windows_endpoint_volume()?;
    unsafe {
        let level = volume.GetMasterVolumeLevelScalar().map_err(|e| format!("get volume: {e}"))?;
        let muted = volume.GetMute().map_err(|e| format!("get mute: {e}"))?;
        restore.scalar = level;
        restore.muted = muted.as_bool();
        restore.active = true;
        let target = (percent as f32 / 100.0).clamp(0.0, 1.0);
        volume
            .SetMasterVolumeLevelScalar(target, std::ptr::null())
            .map_err(|e| format!("set volume: {e}"))?;
        volume.SetMute(false, std::ptr::null()).map_err(|e| format!("unmute: {e}"))?;
        Ok(())
    }
}

#[cfg(windows)]
fn windows_set_volume(scalar: f32, muted: bool) -> Result<(), String> {
    let volume = windows_endpoint_volume()?;
    unsafe {
        volume
            .SetMasterVolumeLevelScalar(scalar.clamp(0.0, 1.0), std::ptr::null())
            .map_err(|e| format!("restore volume: {e}"))?;
        volume.SetMute(muted, std::ptr::null()).map_err(|e| format!("restore mute: {e}"))?;
        Ok(())
    }
}

// ---------------- monitor power ----------------

pub fn turn_monitor_on() {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, HWND_BROADCAST, SC_MONITORPOWER, WM_SYSCOMMAND};
        unsafe {
            // SC_MONITORPOWER with -1 wakes the monitor.
            let _ = SendMessageW(
                HWND_BROADCAST,
                WM_SYSCOMMAND,
                Some(windows::Win32::Foundation::WPARAM(SC_MONITORPOWER as usize)),
                Some(windows::Win32::Foundation::LPARAM(-1)),
            );
        }
    }
    #[cfg(not(windows))]
    {
        // macOS/Linux: no portable API wired up yet; the alarm popup appearing
        // is the fallback signal.
    }
}

// ---------------- wake from sleep ----------------

/// A persistent OS wake timer. On Windows this is a waitable timer created
/// with TIMER_MODIFY_WAKE, which wakes the machine from sleep when it fires.
/// The app re-arms it whenever the next wake-alarm changes.
pub struct WakeTimer {
    #[cfg(windows)]
    handle: Option<windows::Win32::Foundation::HANDLE>,
    armed_for: Option<NaiveDateTime>,
}

impl Default for WakeTimer {
    fn default() -> Self {
        Self {
            #[cfg(windows)]
            handle: None,
            armed_for: None,
        }
    }
}

impl WakeTimer {
    pub fn armed_for(&self) -> Option<NaiveDateTime> {
        self.armed_for
    }

    /// Arm (or re-arm) the timer for `when`. Re-arming with the same time is a no-op.
    pub fn arm(&mut self, when: NaiveDateTime) -> Result<(), String> {
        if self.armed_for == Some(when) {
            return Ok(());
        }
        #[cfg(windows)]
        {
            use windows::Win32::System::Threading::{
                CreateWaitableTimerExW, SetWaitableTimerEx, CREATE_WAITABLE_TIMER_MANUAL_RESET, TIMER_MODIFY_STATE,
            };
            // CREATE_WAITABLE_TIMER_MODIFY_WAKE (0x2) is what allows the timer to wake the machine.
            const CREATE_WAITABLE_TIMER_MODIFY_WAKE: u32 = 0x0000_0002;
            if self.handle.is_none() {
                let handle = unsafe {
                    CreateWaitableTimerExW(
                        None,
                        windows::core::PCWSTR::null(),
                        CREATE_WAITABLE_TIMER_MANUAL_RESET | CREATE_WAITABLE_TIMER_MODIFY_WAKE,
                        TIMER_MODIFY_STATE.0,
                    )
                    .map_err(|e| format!("create wake timer: {e}"))?
                };
                self.handle = Some(handle);
            }
            let _ = unsafe { windows::Win32::System::Threading::CancelWaitableTimer(self.handle.unwrap()) };
            // FILETIME: 100-ns intervals since 1601-01-01.
            let unix_secs = when.and_utc().timestamp();
            let due: i64 = (unix_secs + 11_644_473_600) * 10_000_000;
            unsafe {
                SetWaitableTimerEx(self.handle.unwrap(), &due, 0, None, None, None, 0)
                    .map_err(|e| format!("arm wake timer: {e}"))?;
            }
        }
        #[cfg(not(windows))]
        {
            let _ = when;
            return Err("wake-from-sleep scheduling is Windows-only in this build".to_string());
        }
        self.armed_for = Some(when);
        Ok(())
    }

    pub fn disarm(&mut self) {
        #[cfg(windows)]
        if let Some(h) = self.handle {
            let _ = unsafe { windows::Win32::System::Threading::CancelWaitableTimer(h) };
        }
        self.armed_for = None;
    }
}

impl Drop for WakeTimer {
    fn drop(&mut self) {
        #[cfg(windows)]
        if let Some(h) = self.handle.take() {
            let _ = unsafe { windows::Win32::Foundation::CloseHandle(h) };
        }
    }
}

// ---------------- main window show/hide (Win32 direct) ----------------

/// Show/hide the main window directly via Win32, bypassing egui. Used by the
/// tray-thread handlers: when the egui loop is suspended (window hidden or
/// occluded), viewport commands alone may not wake it, but ShowWindow on
/// the actual HWND always works, and the resulting paint/activate messages
/// resume the egui loop.
#[cfg(windows)]
struct EnumState {
    pid: u32,
    found: windows::Win32::Foundation::HWND,
    fallback: windows::Win32::Foundation::HWND,
}

#[cfg(windows)]
unsafe extern "system" fn enum_main_proc(hwnd: windows::Win32::Foundation::HWND, lparam: windows::Win32::Foundation::LPARAM) -> windows::core::BOOL {
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowTextLengthW, GetWindowTextW, IsWindowVisible};
    use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
    unsafe {
        let state = &mut *(lparam.0 as *mut EnumState);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != state.pid {
            return windows::core::BOOL(1);
        }
        if state.fallback.is_invalid() && IsWindowVisible(hwnd).as_bool() {
            state.fallback = hwnd;
        }
        let len = GetWindowTextLengthW(hwnd);
        if len > 0 {
            let mut buf = vec![0u16; (len + 1) as usize];
            let copied = GetWindowTextW(hwnd, &mut buf);
            if copied > 0 {
                let title = String::from_utf16_lossy(&buf[..copied as usize]);
                if title.contains("WakeTheRustApp") {
                    state.found = hwnd;
                    return windows::core::BOOL(0);
                }
            }
        }
        windows::core::BOOL(1)
    }
}

#[cfg(windows)]
fn find_main_hwnd() -> Option<windows::Win32::Foundation::HWND> {
    use windows::Win32::Foundation::{LPARAM, HWND};
    use windows::Win32::UI::WindowsAndMessaging::EnumWindows;
    unsafe {
        let mut state = EnumState {
            pid: std::process::id(),
            found: HWND::default(),
            fallback: HWND::default(),
        };
        let _ = EnumWindows(Some(enum_main_proc), LPARAM(&mut state as *mut EnumState as isize));
        if !state.found.is_invalid() {
            Some(state.found)
        } else if !state.fallback.is_invalid() {
            Some(state.fallback)
        } else {
            None
        }
    }
}

/// Top-left position (egui points) that centers a window of the given
/// size on the **primary** monitor's work area. The primary monitor's
/// origin is always (0,0) in virtual-screen coordinates; DPI converts
/// physical pixels to egui points (zoom factor 1).
pub fn primary_monitor_center(win_w: f32, win_h: f32) -> Option<(f32, f32)> {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromPoint, MONITORINFOEXW, MONITOR_DEFAULTTOPRIMARY};
        use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
        unsafe {
            let h = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
            if !GetMonitorInfoW(h, &mut info.monitorInfo).as_bool() {
                return None;
            }
            let (mut dpi_x, mut dpi_y) = (0u32, 0u32);
            let _ = GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);
            let scale = if dpi_x > 0 { dpi_x as f32 / 96.0 } else { 1.0 };
            let work = info.monitorInfo.rcWork;
            let w = (work.right - work.left) as f32 / scale;
            let hgt = (work.bottom - work.top) as f32 / scale;
            let ox = work.left as f32 / scale;
            let oy = work.top as f32 / scale;
            return Some((ox + ((w - win_w) / 2.0).max(0.0), oy + ((hgt - win_h) / 2.0).max(0.0)));
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (win_w, win_h);
        None
    }
}

/// Ask Windows to trim this process's working set (pages idle memory out;
/// commit size is unchanged, pages reload on touch). Called when hiding
/// to the tray, where the app spends most of its life.
pub fn trim_working_set() {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

/// Modal crash dialog (Windows MessageBox). Used by the panic hook so a
/// main-thread crash is never silent — with `windows_subsystem = "windows"`
/// panic output would otherwise go to a stderr that does not exist.
pub fn show_crash_dialog(message: &str, log_path: &std::path::Path) {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK, MB_TOPMOST};
        let text = format!("{message}\n\nCrash details were written to:\n{}", log_path.display());
        let wide_text: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        let title: Vec<u16> = "WakeTheRustApp — crash".encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let _ = MessageBoxW(
                None,
                windows::core::PCWSTR(wide_text.as_ptr()),
                windows::core::PCWSTR(title.as_ptr()),
                MB_OK | MB_ICONERROR | MB_TOPMOST,
            );
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (message, log_path);
    }
}

/// Force this process's window into the foreground (AttachThreadInput
/// trick so Windows allows a background process to steal activation).
/// Used by the alarm popup subprocess, which must take focus when it
/// appears even though it was spawned from the tray.
pub fn win32_force_foreground_current() {
    #[cfg(windows)]
    {
        use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
        use windows::Win32::UI::WindowsAndMessaging::{BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow};
        if let Some(hwnd) = find_main_hwnd() {
            unsafe {
                let fg = GetForegroundWindow();
                let mut fg_pid = 0u32;
                let fg_tid = GetWindowThreadProcessId(fg, Some(&mut fg_pid));
                let cur_tid = GetCurrentThreadId();
                let attached = if fg_tid != 0 && fg_tid != cur_tid {
                    AttachThreadInput(cur_tid, fg_tid, true).as_bool()
                } else {
                    false
                };
                let _ = SetForegroundWindow(hwnd);
                let _ = BringWindowToTop(hwnd);
                if attached {
                    let _ = AttachThreadInput(cur_tid, fg_tid, false);
                }
            }
        }
    }
}

/// True while the process still exists (popup orphan detection).
pub fn process_alive(pid: u32) -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        unsafe {
            match OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
                Ok(h) => {
                    let mut code: u32 = 0;
                    let alive = GetExitCodeProcess(h, &mut code).map(|_| code == 259).unwrap_or(false);
                    let _ = CloseHandle(h);
                    alive
                }
                Err(_) => false,
            }
        }
    }
    #[cfg(unix)]
    {
        std::path::Path::new(&format!("/proc/{pid}")).exists()
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = pid;
        true
    }
}

pub fn win32_show_main_window(show: bool) {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{SetForegroundWindow, ShowWindow, SW_HIDE, SW_SHOW};
        if let Some(hwnd) = find_main_hwnd() {
            unsafe {
                let _ = ShowWindow(hwnd, if show { SW_SHOW } else { SW_HIDE });
                if show {
                    let _ = SetForegroundWindow(hwnd);
                }
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = show;
    }
}

// ---------------- autostart ----------------

pub fn set_autostart(enabled: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    set_autostart_for(enabled, &exe)
}

pub fn set_autostart_for(enabled: bool, exe: &PathBuf) -> Result<(), String> {
    use auto_launch::AutoLaunchBuilder;
    let auto = AutoLaunchBuilder::new()
        .set_app_name("WakeTheRustApp")
        .set_app_path(exe.to_string_lossy().as_ref())
        .build()
        .map_err(|e| format!("autostart setup: {e}"))?;
    if enabled {
        auto.enable().map_err(|e| format!("autostart enable: {e}"))
    } else {
        auto.disable().map_err(|e| format!("autostart disable: {e}"))
    }
}

/// One-time migration of the autostart entry from the old "AlarmClock"
/// name to "WakeTheRustApp" (keeps run-at-startup working after the rename).
pub fn migrate_autostart_name() {
    use auto_launch::AutoLaunchBuilder;
    if let Ok(exe) = std::env::current_exe() {
        let path = exe.to_string_lossy().to_string();
        let old = AutoLaunchBuilder::new().set_app_name("AlarmClock").set_app_path(&path).build();
        if let Ok(old) = old {
            if old.is_enabled().unwrap_or(false) {
                let _ = old.disable();
                let _ = set_autostart_for(true, &exe);
            }
        }
    }
}

pub fn autostart_enabled() -> bool {
    use auto_launch::AutoLaunchBuilder;
    if let Ok(exe) = std::env::current_exe() {
        if let Ok(auto) = AutoLaunchBuilder::new()
            .set_app_name("WakeTheRustApp")
            .set_app_path(exe.to_string_lossy().as_ref())
            .build()
        {
            return auto.is_enabled().unwrap_or(false);
        }
    }
    false
}
