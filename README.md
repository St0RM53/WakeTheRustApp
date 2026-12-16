# WakeTheRustApp

<p align="center">
  <img width="42%" alt="image" src="https://github.com/user-attachments/assets/e4fa5b30-c17b-4502-9711-349b2216ebe4" />
  <img width="54%" alt="image" src="https://github.com/user-attachments/assets/2f884fb8-bcfd-4089-8f9f-14d138b1c8a1" />
</p>

&nbsp;

A lightweight, portable alarm clock for Windows, written in Rust with egui.
Grouped alarms, wake-up series, reusable sound/volume profiles, and a tray
icon that keeps working while the window is closed.

## Features

- **Unlimited alarms** — one-time (smart today/tomorrow), daily, weekly,
  monthly, yearly, every N minutes/hours, with per-alarm labels.
- **Series creation** — generate a whole run of alarms between two times
  (e.g. 5–6 alarms around when you want to wake up) in one go.
- **Groups** — tabbed categories (Work, Gym, …) with whole-group
  activate/deactivate, inline renaming, drag-and-drop alarms between
  groups, and drag-to-reorder tabs. "All" is always first.
- **Profiles** — everything except time/date lives in reusable profiles:
  sound source (built-in beep, audio file, random file from a folder,
  playlist, program, URL, or silent — with automatic beep fallback if a
  file is missing/corrupt), volume, forced Windows volume with restore,
  ducking other apps' audio to a percentage, loop/max-play, snooze
  length, popup/wake/monitor options.
- **Popup that always works** — a firing alarm shows its own popup window
  (separate process), centered on the primary monitor, always on top and
  focused, even while the main window is hidden in the tray, minimized, or
  covered by other windows. Snooze is large and primary; Dismiss is red
  and separate. Sound keeps playing underneath until you answer.
- **Fast, mistake-proof editing** — vertical-drag hour/minute boxes
  (double-click to type), 12-hour or 24-hour clocks, three date formats,
  and pointer-only buttons everywhere it matters, so Space/Enter can never
  accidentally toggle, snooze, or dismiss anything.
- **Countdown & stopwatch** — duration or until-a-target-date countdown
  (optional metronome tick, progress bar), stopwatch with laps.
- **System integration** — tray icon with menu and next-alarm tooltip,
  wake-from-sleep scheduling, monitor wake, forced system volume with
  restore, run-at-startup, single-instance, missed-alarm catch-up window,
  undo/redo, and JSON backup/restore.
- **Portable** — one exe; all data lives in `alarmclock-data.json` next to
  it (override with the `ALARM_CLOCK_DATA` environment variable). No
  installer, no registry keys.

## Building

Prerequisites: [Rust](https://www.rustup.rs) (MSVC toolchain on Windows).
For the exe icon, `rc.exe` from the Windows SDK is used when available —
without it the build still succeeds, just without the embedded icon.

```sh
cargo build --release
```

The finished binary is `target/release/alarm-clock.exe`. Copy it anywhere
and run it — or grab the prebuilt exe from the
[releases page](https://github.com/St0RM53/WakeTheRustApp/releases).

## License

AGPL-3.0 — see [LICENSE](LICENSE).

Author: [St0RM53](https://github.com/St0RM53)
