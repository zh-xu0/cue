//! Reading video details, and playback for the preview through ffmpeg pipes.
use crate::tools;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

#[derive(Clone, Debug, PartialEq)]
pub struct VideoInfo {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub fps: f64,
    /// Exact rate, such as `30000/1001`.
    pub fps_text: String,
    pub pix_fmt: String,
    pub audio_codec: Option<String>,
}

pub fn probe(path: &Path) -> Result<VideoInfo, String> {
    let path = tools::absolute(path);
    let out = tools::command("ffprobe")
        .args(["-v", "error", "-show_streams", "-show_format", "-of", "json"])
        .arg(&path)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Could not start ffprobe: {e}"))?;
    if !out.status.success() {
        return Err(format!("This file could not be read as a video.\n{}", tools::tail(&String::from_utf8_lossy(&out.stderr))));
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    let streams = v["streams"].as_array().cloned().unwrap_or_default();
    let of = |kind: &str| {
        streams.iter().find(|s| s["codec_type"] == kind && s["disposition"]["attached_pic"] != 1)
    };
    let s = of("video").ok_or("This file has no video in it.")?;
    let dim = |k: &str| s[k].as_u64().filter(|v| *v > 0).ok_or("The video size could not be read.");
    let (mut width, mut height) = (dim("width")? as u32, dim("height")? as u32);
    let rotation = s["side_data_list"]
        .as_array()
        .and_then(|l| l.iter().find_map(|d| d["rotation"].as_f64()))
        .unwrap_or(0.0);
    if (rotation.abs() as i64) % 180 == 90 {
        std::mem::swap(&mut width, &mut height); // phone video; ffmpeg turns it upright
    }
    let rate = |k: &str| {
        let t = s[k].as_str()?;
        let (a, b) = t.split_once('/')?;
        let f = a.parse::<f64>().ok()? / b.parse::<f64>().ok()?;
        (f.is_finite() && (1.0..=480.0).contains(&f)).then(|| (f, t.to_string()))
    };
    let (fps, fps_text) = rate("avg_frame_rate").or_else(|| rate("r_frame_rate")).unwrap_or((30.0, "30/1".into()));
    let secs = |j: &serde_json::Value| j.as_str().and_then(|d| d.parse::<f64>().ok()).filter(|d| *d > 0.0);
    let duration = secs(&s["duration"])
        .or_else(|| secs(&v["format"]["duration"]))
        .ok_or("The video length could not be read.")?;
    Ok(VideoInfo {
        path,
        width,
        height,
        duration,
        fps,
        fps_text,
        pix_fmt: s["pix_fmt"].as_str().unwrap_or("").into(),
        audio_codec: of("audio").and_then(|a| a["codec_name"].as_str()).map(String::from),
    })
}

pub struct Frame {
    pub t: f64,
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

/// Size used for preview frames: small enough to stream, sharp enough to judge.
pub fn preview_size(info: &VideoInfo) -> (usize, usize) {
    let k = (1280.0 / info.width.max(info.height) as f64).min(1.0);
    let even = |v: u32| (((v as f64 * k) / 2.0).round() as usize * 2).max(2);
    (even(info.width), even(info.height))
}

struct Kill(Child);
impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Shows single frames while paused. Only the newest request is served.
pub struct Scrubber {
    slot: Arc<(Mutex<(Option<f64>, bool)>, Condvar)>,
    pub frames: Receiver<Frame>,
}

impl Scrubber {
    pub fn new(info: &VideoInfo, wake: impl Fn() + Send + 'static) -> Self {
        let slot = Arc::new((Mutex::new((None, false)), Condvar::new()));
        let (tx, frames) = sync_channel(4);
        let (s, info) = (slot.clone(), info.clone());
        std::thread::spawn(move || loop {
            let t = {
                let mut g = s.0.lock().unwrap();
                loop {
                    if g.1 {
                        return;
                    }
                    if let Some(t) = g.0.take() {
                        break t;
                    }
                    g = s.1.wait(g).unwrap();
                }
            };
            if let Some(f) = grab(&info, t) {
                if tx.send(f).is_err() {
                    return;
                }
                wake();
            }
        });
        Scrubber { slot, frames }
    }
    pub fn request(&self, t: f64) {
        self.slot.0.lock().unwrap().0 = Some(t);
        self.slot.1.notify_one();
    }
}

impl Drop for Scrubber {
    fn drop(&mut self) {
        self.slot.0.lock().unwrap().1 = true;
        self.slot.1.notify_one();
    }
}

pub fn grab(info: &VideoInfo, t: f64) -> Option<Frame> {
    let (w, h) = preview_size(info);
    // Asking for the very end returns nothing, so stay one frame inside.
    let t = t.clamp(0.0, (info.duration - 1.5 / info.fps).max(0.0));
    let out = tools::command("ffmpeg")
        .args(["-v", "error", "-nostdin", "-ss", &format!("{t:.4}"), "-i"])
        .arg(&info.path)
        .args(["-map", "0:v:0", "-frames:v", "1", "-vf", &format!("scale={w}:{h}:flags=bilinear"), "-pix_fmt", "rgba", "-f", "rawvideo", "-"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    (out.stdout.len() == w * h * 4).then_some(Frame { t, w, h, rgba: out.stdout })
}

struct Audio {
    _stream: cpal::Stream,
    _child: Kill,
    /// Sample frames handed to the sound card.
    played: Arc<AtomicU64>,
    rate: f64,
    started: Arc<AtomicBool>,
}

fn open_audio(info: &VideoInfo, from: f64, speed: f64, volume: f32) -> Option<Audio> {
    info.audio_codec.as_ref()?;
    let device = cpal::default_host().default_output_device()?;
    let config: cpal::StreamConfig = device.default_output_config().ok()?.into();
    let (rate, ch) = (config.sample_rate, config.channels as usize);
    let mut cmd = tools::command("ffmpeg");
    cmd.args(["-v", "error", "-nostdin", "-ss", &format!("{from:.4}"), "-i"])
        .arg(&info.path)
        .args(["-map", "0:a:0", "-af", &format!("aresample=async=1:first_pts=0,atempo={speed}")])
        .args(["-ac", "2", "-ar", &rate.to_string(), "-f", "f32le", "-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped());
    let mut child = Kill(cmd.spawn().ok()?);
    let mut pipe = child.0.stdout.take()?;
    let (tx, rx) = sync_channel::<Vec<f32>>(16);
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 8192];
        loop {
            let mut n = 0;
            while n < buf.len() {
                match pipe.read(&mut buf[n..]) {
                    Ok(0) | Err(_) => break,
                    Ok(k) => n += k,
                }
            }
            let n = n / 8 * 8;
            let samples = buf[..n].chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
            if n == 0 || tx.send(samples).is_err() {
                return;
            }
        }
    });
    let played = Arc::new(AtomicU64::new(0));
    let started = Arc::new(AtomicBool::new(false));
    let (p, s) = (played.clone(), started.clone());
    let (mut cur, mut pos, mut ended) = (Vec::new(), 0usize, false);
    let stream = device
        .build_output_stream(
            config,
            move |out: &mut [f32], _: &cpal::OutputCallbackInfo| {
                let mut count = 0;
                for frame in out.chunks_mut(ch) {
                    if pos >= cur.len() && !ended {
                        match rx.try_recv() {
                            Ok(v) => {
                                cur = v;
                                pos = 0;
                                s.store(true, Ordering::Relaxed);
                            }
                            Err(TryRecvError::Disconnected) => ended = true,
                            Err(TryRecvError::Empty) => {}
                        }
                    }
                    let (l, r) = if pos + 1 < cur.len() {
                        pos += 2;
                        (cur[pos - 2] * volume, cur[pos - 1] * volume)
                    } else {
                        (0.0, 0.0)
                    };
                    // While waiting for data the clock waits too; after the end it runs on.
                    if l != 0.0 || r != 0.0 || pos > 0 && pos <= cur.len() && !cur.is_empty() || ended {
                        count += 1;
                    }
                    match frame {
                        [m] => *m = (l + r) / 2.0,
                        [a, b, rest @ ..] => {
                            *a = l;
                            *b = r;
                            rest.fill(0.0);
                        }
                        [] => {}
                    }
                }
                p.fetch_add(count, Ordering::Relaxed);
                if ended {
                    s.store(true, Ordering::Relaxed);
                }
            },
            |_| {},
            None,
        )
        .ok()?;
    stream.play().ok()?;
    Some(Audio { _stream: stream, _child: child, played, rate: rate as f64, started })
}

/// One run of playback from a start time. Dropping it stops everything.
pub struct Player {
    from: f64,
    speed: f64,
    duration: f64,
    audio: Option<Audio>,
    clock: Option<Instant>,
    opened: Instant,
    /// Smooths the audio clock, which advances one buffer at a time.
    last: (u64, Instant),
    shown: f64,
    frames: Receiver<Frame>,
    pending: Option<Frame>,
    _child: Kill,
}

impl Player {
    pub fn start(info: &VideoInfo, from: f64, speed: f64, volume: f32) -> Result<Player, String> {
        let (w, h) = preview_size(info);
        let fps = info.fps.min(30.0);
        let mut cmd = tools::command("ffmpeg");
        cmd.args(["-v", "error", "-nostdin", "-ss", &format!("{from:.4}"), "-i"])
            .arg(&info.path)
            .args(["-map", "0:v:0", "-vf", &format!("fps={fps},scale={w}:{h}:flags=bilinear"), "-pix_fmt", "rgba", "-f", "rawvideo", "-"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped());
        let mut child = Kill(cmd.spawn().map_err(|e| format!("Could not start ffmpeg: {e}"))?);
        let mut pipe = child.0.stdout.take().unwrap();
        let (tx, frames) = sync_channel(6);
        std::thread::spawn(move || {
            for n in 0u64.. {
                let mut rgba = vec![0u8; w * h * 4];
                if pipe.read_exact(&mut rgba).is_err() {
                    return;
                }
                if tx.send(Frame { t: from + n as f64 / fps, w, h, rgba }).is_err() {
                    return;
                }
            }
        });
        let now = Instant::now();
        Ok(Player {
            from,
            speed,
            duration: info.duration,
            audio: open_audio(info, from, speed, volume),
            clock: None,
            opened: now,
            last: (0, now),
            shown: from,
            frames,
            pending: None,
            _child: child,
        })
    }

    /// Current media time. Never runs backwards.
    pub fn time(&mut self) -> f64 {
        // A sound device that accepts a stream but never runs must not freeze playback.
        if let Some(a) = &self.audio {
            if !a.started.load(Ordering::Relaxed) && self.opened.elapsed().as_secs_f64() > 3.0 {
                self.audio = None;
            }
        }
        let elapsed = match &self.audio {
            Some(a) => {
                let p = a.played.load(Ordering::Relaxed);
                if p != self.last.0 {
                    self.last = (p, Instant::now());
                }
                let extra = if p == 0 { 0.0 } else { self.last.1.elapsed().as_secs_f64().min(0.05) };
                p as f64 / a.rate + extra
            }
            None => {
                // Start counting once the first picture is ready.
                if self.clock.is_none() {
                    if self.pending.is_none() {
                        self.pending = self.frames.try_recv().ok();
                    }
                    if self.pending.is_some() || self.opened.elapsed().as_secs_f64() > 3.0 {
                        self.clock = Some(Instant::now());
                    }
                }
                self.clock.map_or(0.0, |c| c.elapsed().as_secs_f64())
            }
        };
        self.shown = (self.from + elapsed * self.speed).max(self.shown).min(self.duration);
        self.shown
    }

    pub fn finished(&self) -> bool {
        self.shown >= self.duration - 0.001
    }

    /// The newest frame due at time `t`, if there is a new one.
    pub fn frame(&mut self, t: f64) -> Option<Frame> {
        let mut due = None;
        loop {
            if self.pending.is_none() {
                self.pending = self.frames.try_recv().ok();
            }
            match &self.pending {
                Some(f) if f.t <= t + 0.005 => due = self.pending.take(),
                _ => return due,
            }
        }
    }
}
