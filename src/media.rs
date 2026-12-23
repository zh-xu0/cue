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
    /// The brightness curve of an HDR video, which needs converting for
    /// ordinary screens; none for all other videos.
    pub hdr: Option<&'static str>,
    pub audio_codec: Option<String>,
    /// The kind of every sound track.
    pub tracks: Vec<String>,
    /// The rate for a video made from nothing, such as only the captions. It
    /// differs from `fps_text` when the recorder left out frames.
    pub steady: String,
    /// Frames do not come at an even pace.
    pub uneven: bool,
    /// Pixels are not square, so the picture has to be stretched.
    pub stretch: bool,
    /// Nothing says which colours it has.
    pub untagged: bool,
}

/// Puts the sound where it belongs if it starts late or has gaps.
pub const IN_STEP: &str = "aresample=async=1:first_pts=0";

/// What to say when a file is of no use. The details come after an empty line.
pub fn cannot_open(path: &Path, why: &str) -> String {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if !path.exists() {
        return format!("{name} is not there any more. It was moved, renamed or deleted.\n\n{}", path.display());
    }
    format!("CUE cannot open {name}. Choose a video (such as MP4, MOV or MKV) or a transcript (TXT, SRT or VTT).\n\n{why}")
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
        return Err(cannot_open(&path, &tools::tail(&String::from_utf8_lossy(&out.stderr))));
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    let streams = v["streams"].as_array().cloned().unwrap_or_default();
    let of = |kind: &str| {
        streams.iter().find(|s| s["codec_type"] == kind && s["disposition"]["attached_pic"] != 1)
    };
    let s = of("video").ok_or_else(|| match of("audio") {
        Some(_) => "This file has only sound in it. CUE needs a video.".to_string(),
        None => cannot_open(&path, "No video was found in it."),
    })?;
    let dim = |k: &str| s[k].as_u64().filter(|v| *v > 0).ok_or_else(|| cannot_open(&path, "The size of the picture could not be read."));
    let (mut width, mut height) = (dim("width")? as u32, dim("height")? as u32);
    // Old cameras and discs store pixels that are not square.
    let shape = s["sample_aspect_ratio"].as_str().and_then(|r| {
        let (a, b) = r.split_once(':')?;
        Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?).filter(|r| r.is_finite() && (0.2..5.0).contains(r))
    });
    let shape = shape.unwrap_or(1.0);
    let stretch = (shape - 1.0).abs() > 0.005;
    if stretch {
        let even = |v: f64| ((v / 2.0).round() as u32 * 2).max(2);
        if shape > 1.0 { width = even(width as f64 * shape) } else { height = even(height as f64 / shape) }
    }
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
    let usual = [24.0, 25.0, 30.0, 50.0, 60.0, 120.0].into_iter().flat_map(|f| [f, f * 1000.0 / 1001.0]);
    let whole = rate("r_frame_rate").filter(|(f, _)| usual.clone().any(|u| (u - f).abs() < 0.01));
    let steady = whole.filter(|(f, _)| fps < *f && fps > f * 0.8).map_or(fps_text.clone(), |w| w.1);
    let uneven = rate("r_frame_rate").is_some_and(|(f, _)| (f - fps).abs() > fps * 0.002);
    let number = |j: &serde_json::Value| j.as_str().and_then(|d| d.parse::<f64>().ok());
    let secs = |j: &serde_json::Value| number(j).filter(|d| *d > 0.0);
    // Everything is counted from where the file starts. In an MKV its length
    // is counted from zero instead.
    let begin = number(&v["format"]["start_time"]).unwrap_or(0.0);
    let late = number(&s["start_time"]).map_or(0.0, |t| (t - begin).max(0.0));
    let mkv = v["format"]["format_name"].as_str().is_some_and(|n| n.contains("matroska"));
    let duration = secs(&s["duration"])
        .map(|d| d + late)
        .or_else(|| secs(&v["format"]["duration"]).map(|d| if mkv && begin > 0.1 && d > begin { d - begin } else { d }))
        .ok_or_else(|| cannot_open(&path, "The length of the video could not be read."))?;
    let tracks: Vec<String> =
        streams.iter().filter(|s| s["codec_type"] == "audio").map(|s| s["codec_name"].as_str().unwrap_or("").to_string()).collect();
    let pix_fmt = s["pix_fmt"].as_str().unwrap_or("").to_string();
    let known = |k: &str| s[k].as_str().is_some_and(|v| v != "unknown");
    let untagged = !known("color_space") && !known("color_primaries") && pix_fmt.starts_with("yuv");
    Ok(VideoInfo {
        path,
        width,
        height,
        duration,
        fps,
        fps_text,
        pix_fmt,
        tracks,
        steady,
        uneven,
        stretch,
        untagged,
        hdr: ["smpte2084", "arib-std-b67"].into_iter().find(|t| s["color_transfer"] == *t),
        audio_codec: of("audio").and_then(|a| a["codec_name"].as_str()).map(String::from),
    })
}

impl VideoInfo {
    /// Whether it has more than the usual 8 bits per colour.
    pub fn deep(&self) -> bool {
        let depth = self.pix_fmt.trim_end_matches("le").trim_end_matches("be");
        self.hdr.is_some() || ["p10", "p12", "p14", "p16", "p010", "p012", "p016", "p210"].iter().any(|d| depth.ends_with(d))
    }

    /// ffmpeg filters that come before all others: they give the picture square
    /// pixels, and the usual colours if it does not say which it has.
    pub fn prepare(&self) -> String {
        let mut f = String::new();
        if self.untagged && self.width.min(self.height) >= 720 {
            f += "setparams=colorspace=bt709:color_primaries=bt709:color_trc=bt709,";
        }
        if self.stretch {
            f += &format!("scale={}:{}:flags=bicubic,setsar=1,", self.width, self.height);
        }
        f
    }

    /// ffmpeg filters that turn an HDR picture into an ordinary one.
    pub fn flatten(&self) -> String {
        self.hdr.map_or(String::new(), |curve| {
            format!(
                "zscale=tin={curve}:min=2020_ncl:pin=2020:t=linear:npl=100,format=gbrpf32le,zscale=p=709,\
                 tonemap=hable:desat=0,zscale=t=709:m=709:r=limited,format=yuv420p,\
                 sidedata=mode=delete:type=MASTERING_DISPLAY_METADATA,sidedata=mode=delete:type=CONTENT_LIGHT_LEVEL,"
            )
        })
    }
}

/// An ordinary colour as it has to be stored in an HDR video. Otherwise white
/// captions would be as bright as the screen can go.
pub fn to_hdr(curve: &str, rgb: [u8; 3]) -> [u8; 3] {
    let [r, g, b] = rgb.map(|v| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    });
    // From the colours of ordinary video to the wider ones of HDR (BT.2087).
    let wide = [
        0.6274 * r + 0.3293 * g + 0.0433 * b,
        0.0691 * r + 0.9195 * g + 0.0114 * b,
        0.0164 * r + 0.0880 * g + 0.8956 * b,
    ];
    wide.map(|v| {
        // White becomes 203 nits, the usual level for text (BT.2408).
        let code = if curve == "smpte2084" {
            let p = (v * 203.0 / 10_000.0).max(0.0).powf(0.159_301_76);
            ((0.835_937_5 + 18.851_563 * p) / (1.0 + 18.6875 * p)).powf(78.84375)
        } else {
            let v = v * 0.265;
            if v <= 1.0 / 12.0 { (3.0 * v).sqrt() } else { 0.178_832_77 * (12.0 * v - 0.284_668_92).ln() + 0.559_910_7 }
        };
        (code.clamp(0.0, 1.0) * 255.0).round() as u8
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
        .args(["-map", "0:v:0", "-frames:v", "1", "-vf", &format!("{}scale={w}:{h}:flags=bilinear,{}null", info.prepare(), info.flatten()), "-pix_fmt", "rgba", "-f", "rawvideo", "-"])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    (out.stdout.len() == w * h * 4).then_some(Frame { t, w, h, rgba: out.stdout })
}

/// How loud the sound is through the whole video, for drawing on the timeline.
pub struct Wave {
    peaks: Arc<Mutex<Vec<u8>>>,
    stop: Arc<AtomicBool>,
}

impl Wave {
    /// Peaks for each second.
    pub const RATE: usize = 100;

    /// Listens in the background. None if the video has no sound.
    pub fn start(info: &VideoInfo, wake: impl Fn() + Send + 'static) -> Option<Wave> {
        info.audio_codec.as_ref()?;
        let w = Wave { peaks: Arc::default(), stop: Arc::default() };
        let (peaks, stop, path) = (w.peaks.clone(), w.stop.clone(), info.path.clone());
        std::thread::spawn(move || {
            const HZ: usize = 8000;
            let child = tools::command("ffmpeg")
                .args(["-v", "error", "-nostdin", "-i"])
                .arg(&path)
                .args(["-map", "0:a:0", "-af", IN_STEP, "-ac", "1", "-ar", &HZ.to_string(), "-f", "s16le", "-"])
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .stdout(Stdio::piped())
                .spawn();
            let Ok(mut child) = child.map(Kill) else { return };
            tools::tie(&child.0);
            let mut pipe = child.0.stdout.take().unwrap();
            // One second at a time.
            let mut buf = vec![0u8; HZ * 2];
            for n in 0.. {
                let mut len = 0;
                while let Ok(k @ 1..) = pipe.read(&mut buf[len..]) {
                    len += k;
                }
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                let loud = |b: &[u8]| {
                    let top = b.chunks_exact(2).map(|s| i16::from_le_bytes([s[0], s[1]]).unsigned_abs()).max().unwrap_or(0);
                    (top >> 7).min(255) as u8
                };
                peaks.lock().unwrap().extend(buf[..len].chunks(HZ * 2 / Self::RATE).map(loud));
                let done = len < buf.len();
                if done || n % 30 == 0 {
                    wake();
                }
                if done {
                    return;
                }
            }
        });
        Some(w)
    }

    /// The loudest moment in each of `n` equal parts of a stretch of time, 0 to 1.
    pub fn shape(&self, from: f64, to: f64, n: usize) -> Vec<f32> {
        let peaks = self.peaks.lock().unwrap();
        let at = |i: usize| (((from + (to - from) * i as f64 / n as f64) * Self::RATE as f64).max(0.0) as usize).min(peaks.len());
        (0..n)
            .map(|i| {
                let (a, b) = (at(i), at(i + 1).max(at(i) + 1).min(peaks.len()));
                peaks[a.min(b)..b].iter().max().map_or(0.0, |v| *v as f32 / 255.0)
            })
            .collect()
    }
}

impl Drop for Wave {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

struct Audio {
    _stream: cpal::Stream,
    _child: Kill,
    /// Sample frames handed to the sound card.
    played: Arc<AtomicU64>,
    rate: f64,
    started: Arc<AtomicBool>,
    /// How often the sound card has asked for sound.
    asked: Arc<AtomicU64>,
}

fn open_audio(info: &VideoInfo, from: f64, speed: f64, volume: f32) -> Option<Audio> {
    info.audio_codec.as_ref()?;
    let device = cpal::default_host().default_output_device()?;
    let config: cpal::StreamConfig = device.default_output_config().ok()?.into();
    let (rate, ch) = (config.sample_rate, config.channels as usize);
    let mut cmd = tools::command("ffmpeg");
    cmd.args(["-v", "error", "-nostdin", "-ss", &format!("{from:.4}"), "-i"])
        .arg(&info.path)
        .args(["-map", "0:a:0", "-af", &format!("{IN_STEP},atempo={speed}")])
        .args(["-ac", "2", "-ar", &rate.to_string(), "-f", "f32le", "-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped());
    let mut child = Kill(cmd.spawn().ok()?);
    tools::tie(&child.0);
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
    let asked = Arc::new(AtomicU64::new(0));
    let (p, s, a) = (played.clone(), started.clone(), asked.clone());
    let (mut cur, mut pos, mut ended) = (Vec::new(), 0usize, false);
    let stream = device
        .build_output_stream(
            config,
            move |out: &mut [f32], _: &cpal::OutputCallbackInfo| {
                a.fetch_add(1, Ordering::Relaxed);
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
                    let ready = pos + 1 < cur.len();
                    let (l, r) = if ready {
                        pos += 2;
                        (cur[pos - 2] * volume, cur[pos - 1] * volume)
                    } else {
                        (0.0, 0.0)
                    };
                    // While waiting for data the clock waits too; after the end it runs on.
                    if ready || ended {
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
    Some(Audio { _stream: stream, _child: child, played, rate: rate as f64, started, asked })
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
    /// When the sound card last asked for sound.
    alive: (u64, Instant),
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
            .args(["-map", "0:v:0", "-vf", &format!("{}fps={fps},scale={w}:{h}:flags=bilinear,{}null", info.prepare(), info.flatten()), "-pix_fmt", "rgba", "-f", "rawvideo", "-"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .stdout(Stdio::piped());
        let mut child = Kill(cmd.spawn().map_err(|e| format!("Could not start ffmpeg: {e}"))?);
        tools::tie(&child.0);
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
            alive: (0, now),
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
        // Headphones that are pulled out stop asking. Go on without sound.
        if let Some(a) = &self.audio {
            let n = a.asked.load(Ordering::Relaxed);
            if n != self.alive.0 {
                self.alive = (n, Instant::now());
            } else if n > 0 && self.alive.1.elapsed().as_secs_f64() > 1.0 {
                self.audio = None;
                self.from = self.shown;
                self.clock = Some(Instant::now());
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
