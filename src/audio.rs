//! Audio playback via rodio, with a guarantee: if the configured sound is
//! missing/corrupt/unplayable we fall back to a synthesized beep loop
//! (generated in memory, needs no file), so an alarm never fails silently.

use crate::model::{Profile, SoundSource};
use rodio::{Decoder, DeviceSinkBuilder, MixerDeviceSink, Player, Source};
use std::fs::File;
use std::io::{BufReader, Cursor};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct AudioEngine {
    device: Option<MixerDeviceSink>,
    player: Option<Player>,
    pub preview_playing: bool,
}

// SAFETY: AudioEngine is only ever accessed while holding
// SharedState.audio (a Mutex), so creation/play/stop/drop are serialized.
// rodio's Player controls playback over channels and is thread-safe; the
// cpal stream inside MixerDeviceSink is only started at creation and
// never touched concurrently. The !Send-ness comes from a
// PhantomData<*mut ()> in cpal's stream type, which this serialization
// makes irrelevant.
unsafe impl Send for AudioEngine {}

impl Default for AudioEngine {
    fn default() -> Self {
        Self {
            device: None,
            player: None,
            preview_playing: false,
        }
    }
}

const AUDIO_EXTS: [&str; 8] = ["mp3", "wav", "flac", "ogg", "m4a", "aac", "wma", "aiff"];

/// A profile action resolved **without** holding the audio mutex:
/// file decoding (potentially slow) happens here, only actual
/// playback (`play_action`) needs the device lock.
pub enum ProfileAction {
    Silent,
    Play {
        source: Box<dyn Source<Item = f32> + Send>,
        volume_pct: u8,
        loop_it: bool,
        max_minutes: u32,
        note: String,
    },
    Note(String),
}

fn decode_file_source(path: &Path) -> Result<Box<dyn Source<Item = f32> + Send>, String> {
    let file = File::open(path).map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    let reader = BufReader::new(file);
    let decoder = Decoder::new(reader).map_err(|e| format!("cannot decode {}: {e}", path.display()))?;
    Ok(Box::new(decoder))
}

fn beep_action(volume_pct: u8, loop_it: bool, max_minutes: u32, note: String) -> ProfileAction {
    match Decoder::new(Cursor::new(synthesized_beep_wav())) {
        Ok(decoder) => ProfileAction::Play {
            source: Box::new(decoder),
            volume_pct: volume_pct.max(60),
            loop_it,
            max_minutes,
            note,
        },
        Err(e) => ProfileAction::Note(format!("still no sound ({e})")),
    }
}

/// Split a user-entered argument string on whitespace, honoring
/// double quotes: `"a b" c` → ["a b", "c"]; `\"` escapes a quote.
fn split_args(args: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut has_token = false;
    let mut chars = args.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                in_quotes = !in_quotes;
                has_token = true;
            }
            '\\' if in_quotes && chars.peek() == Some(&'"') => {
                cur.push(chars.next().unwrap());
                has_token = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if has_token {
                    out.push(std::mem::take(&mut cur));
                    has_token = false;
                }
            }
            c => {
                cur.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        out.push(cur);
    }
    out
}

/// Resolve a profile's sound action (decode/spawn/open) without any
/// audio device access. Fallback chain preserved: any decode/spawn
/// failure falls back to the synthesized beep.
pub fn resolve_profile(profile: &Profile) -> ProfileAction {
    let vol = profile.volume;
    let lp = profile.loop_sound;
    let mm = profile.max_play_minutes;
    match &profile.sound {
        SoundSource::Silent => ProfileAction::Silent,
        SoundSource::SynthesizedBeep => beep_action(vol, lp, mm, "built-in beep".to_string()),
        SoundSource::File(p) => match decode_file_source(p) {
            Ok(source) => ProfileAction::Play { source, volume_pct: vol, loop_it: lp, max_minutes: mm, note: format!("playing {}", p.display()) },
            Err(e) => beep_action(vol, lp, mm, format!("fallback beep — {e}")),
        },
        SoundSource::FolderRandom(dir) => match random_audio_in(dir) {
            Some(p) => match decode_file_source(&p) {
                Ok(source) => ProfileAction::Play { source, volume_pct: vol, loop_it: lp, max_minutes: mm, note: format!("playing {} (random from folder)", p.display()) },
                Err(e) => beep_action(vol, lp, mm, format!("fallback beep — {e}")),
            },
            None => beep_action(vol, lp, mm, format!("fallback beep — no audio files found in {}", dir.display())),
        },
        SoundSource::PlaylistFile(list) => match first_existing_in_playlist(list) {
            Some(p) => match decode_file_source(&p) {
                Ok(source) => ProfileAction::Play { source, volume_pct: vol, loop_it: lp, max_minutes: mm, note: format!("playing {}", p.display()) },
                Err(e) => beep_action(vol, lp, mm, format!("fallback beep — {e}")),
            },
            None => beep_action(vol, lp, mm, format!("fallback beep — playlist {} has no playable file", list.display())),
        },
        SoundSource::Program { path, args } => match std::process::Command::new(path).args(split_args(args)).spawn() {
            Ok(_) => ProfileAction::Note(format!("launched {path}")),
            Err(e) => beep_action(vol, lp, mm, format!("fallback beep — cannot run {path}: {e}")),
        },
        SoundSource::Url { url } => match open::that(url) {
            Ok(()) => ProfileAction::Note(format!("opened {url}")),
            Err(e) => beep_action(vol, lp, mm, format!("fallback beep — cannot open {url}: {e}")),
        },
    }
}

impl AudioEngine {
    fn fresh_player(&mut self) -> Result<(), String> {
        if self.device.is_none() {
            let device = DeviceSinkBuilder::open_default_sink().map_err(|e| format!("no audio output device: {e:?}"))?;
            self.device = Some(device);
        }
        if let Some(old) = self.player.take() {
            old.pause();
        }
        let player = {
            let mixer = self.device.as_ref().unwrap().mixer();
            Player::connect_new(mixer)
        };
        self.player = Some(player);
        Ok(())
    }

    fn play_source(&mut self, source: Box<dyn Source<Item = f32> + Send>, volume_pct: u8, loop_it: bool, max_minutes: u32) -> Result<(), String> {
        self.fresh_player()?;
        let player = self.player.as_ref().unwrap();
        player.set_volume((volume_pct as f32 / 100.0).clamp(0.0, 1.0));
        let boxed: Box<dyn Source<Item = f32> + Send> = if loop_it {
            Box::new(source.repeat_infinite())
        } else {
            source
        };
        if max_minutes > 0 {
            player.append(boxed.take_duration(std::time::Duration::from_secs(max_minutes as u64 * 60)));
        } else if loop_it {
            // Loop effectively forever (until stop()), cap at a day as a safety net.
            player.append(boxed.take_duration(std::time::Duration::from_secs(24 * 60 * 60)));
        } else {
            player.append(boxed);
        }
        player.play();
        Ok(())
    }

    /// Play a previously resolved profile action (device access only;
    /// resolving/decoding happened outside the audio mutex).
    /// Returns a short human note about what happened. Never panics.
    pub fn play_action(&mut self, action: ProfileAction) -> String {
        self.preview_playing = false;
        match action {
            ProfileAction::Silent => "silent".to_string(),
            ProfileAction::Note(note) => note,
            ProfileAction::Play { source, volume_pct, loop_it, max_minutes, note } => match self.play_source(source, volume_pct, loop_it, max_minutes) {
                Ok(()) => note,
                Err(e) => format!("still no sound ({e})"),
            },
        }
    }

    /// One-shot preview of a profile (editor "Test" button).
    pub fn preview_action(&mut self, action: ProfileAction) {
        let _ = self.play_action(action);
        self.preview_playing = true;
    }

    /// Short metronome tick (only used when nothing else should be sounding).
    pub fn tick(&mut self) {
        if self.is_playing() {
            return;
        }
        let bytes = short_tick_wav();
        if let Ok(decoder) = Decoder::new(Cursor::new(bytes)) {
            let _ = self.play_source(Box::new(decoder), 25, false, 0);
        }
    }

    pub fn is_playing(&self) -> bool {
        match &self.player {
            Some(p) => !p.empty(),
            None => false,
        }
    }

    pub fn stop(&mut self) {
        if let Some(p) = self.player.take() {
            p.pause();
        }
        self.preview_playing = false;
    }
}

pub fn random_audio_in(dir: &Path) -> Option<PathBuf> {
    let mut files: Vec<PathBuf> = Vec::new();
    let rd = std::fs::read_dir(dir).ok()?;
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_file() {
            if let Some(ext) = p.extension().and_then(|e| e.to_str()) {
                if AUDIO_EXTS.contains(&ext.to_lowercase().as_str()) {
                    files.push(p);
                }
            }
        }
    }
    files.sort();
    if files.is_empty() {
        return None;
    }
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as usize).unwrap_or(0);
    Some(files[nanos % files.len()].clone())
}

pub fn first_existing_in_playlist(list: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(list).ok()?;
    let base = list.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let p = PathBuf::from(line);
        let resolved = if p.is_absolute() { p } else { base.join(p) };
        if resolved.is_file() {
            return Some(resolved);
        }
    }
    None
}

fn short_tick_wav() -> Vec<u8> {
    let sample_rate: u32 = 44100;
    let total = (sample_rate as f32 * 0.06) as usize;
    let mut data: Vec<u8> = Vec::with_capacity(44 + total * 2);
    data.extend_from_slice(b"RIFF");
    data.extend_from_slice(&(((total * 2) + 36) as u32).to_le_bytes());
    data.extend_from_slice(b"WAVEfmt ");
    data.extend_from_slice(&16u32.to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&sample_rate.to_le_bytes());
    data.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    data.extend_from_slice(&2u16.to_le_bytes());
    data.extend_from_slice(&16u16.to_le_bytes());
    data.extend_from_slice(b"data");
    data.extend_from_slice(&((total * 2) as u32).to_le_bytes());
    for i in 0..total {
        let t = i as f32 / sample_rate as f32;
        let envelope = 1.0 - (i as f32 / total as f32);
        let v = ((2.0 * std::f32::consts::PI * 1200.0 * t).sin() * 0.5 * envelope * i16::MAX as f32) as i16;
        data.extend_from_slice(&v.to_le_bytes());
    }
    data
}

/// Two seconds of alarm beeps (880 Hz bursts) as a WAV byte stream.
pub fn synthesized_beep_wav() -> Vec<u8> {
    let sample_rate: u32 = 44100;
    let seconds = 3;
    let total = (sample_rate * seconds) as usize;
    let mut data: Vec<u8> = Vec::with_capacity(44 + total * 2);
    let byte_rate = sample_rate * 2;
    data.extend_from_slice(b"RIFF");
    data.extend_from_slice(&(((total * 2) + 36) as u32).to_le_bytes());
    data.extend_from_slice(b"WAVE");
    data.extend_from_slice(b"fmt ");
    data.extend_from_slice(&16u32.to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes()); // PCM
    data.extend_from_slice(&1u16.to_le_bytes()); // mono
    data.extend_from_slice(&sample_rate.to_le_bytes());
    data.extend_from_slice(&byte_rate.to_le_bytes());
    data.extend_from_slice(&2u16.to_le_bytes());
    data.extend_from_slice(&16u16.to_le_bytes());
    data.extend_from_slice(b"data");
    data.extend_from_slice(&((total * 2) as u32).to_le_bytes());
    let mut fixed = data;
    for i in 0..total {
        let t = i as f32 / sample_rate as f32;
        let on = (t % 0.9) < 0.35;
        let v: i16 = if on { ((2.0 * std::f32::consts::PI * 880.0 * t).sin() * 0.55 * i16::MAX as f32) as i16 } else { 0 };
        fixed.extend_from_slice(&v.to_le_bytes());
    }
    fixed
}

#[cfg(test)]
mod tests {
    use super::split_args;

    #[test]
    fn split_plain() {
        assert_eq!(split_args("--flag value"), vec!["--flag", "value"]);
    }

    #[test]
    fn split_quoted_paths() {
        assert_eq!(
            split_args("\"C:\\Program Files\\app.exe\" /x \"a b\""),
            vec!["C:\\Program Files\\app.exe", "/x", "a b"]
        );
    }

    #[test]
    fn split_empty_and_quotes() {
        assert_eq!(split_args(""), Vec::<String>::new());
        assert_eq!(split_args("\"\" a"), vec!["", "a"]);
        assert_eq!(split_args("  spaced   out  "), vec!["spaced", "out"]);
    }
}
