//! Reading video details, and playback for the preview through ffmpeg pipes.
use crate::tools;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::ErrorKind;
use std::io::{BufRead, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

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
    /// What the recorder calls them, such as "Mic", if it says so.
    pub track_names: Vec<String>,
    /// Which of them is played and listened to: the first that can be read, or
    /// the one that somebody chose.
    pub sound: usize,
    /// How much later than the file each of them begins, if ffmpeg forgets that.
    pub late: Vec<f64>,
    /// The file has no list of its pictures, so ffmpeg jumps too far ahead.
    pub blind: bool,
    /// Every picture is two halves woven together, as from an old camcorder.
    pub woven: bool,
    /// The rate for a video made from nothing, such as only the captions. It
    /// differs from `fps_text` when the recorder left out frames.
    pub steady: String,
    /// Frames do not come at an even pace, or there are very few.
    pub uneven: bool,
    /// Pictures may stand still for long, even if the file says nothing of it.
    pub gappy: bool,
    /// Pixels are not square, so the picture has to be stretched.
    pub stretch: bool,
    /// Nothing says which colours it has.
    pub untagged: bool,
    /// Its colours have the label "bt470bg", as from many Android phones.
    pub old_pal: bool,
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
        .map_err(|e| tools::no_start("ffprobe", &e))?;
    if !out.status.success() {
        return Err(cannot_open(&path, &tools::tail(&String::from_utf8_lossy(&out.stderr))));
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    let streams = v["streams"].as_array().cloned().unwrap_or_default();
    let of = |kind: &str| streams.iter().find(|s| s["codec_type"] == kind && s["disposition"]["attached_pic"] != 1);
    let s = of("video").ok_or_else(|| match of("audio") {
        Some(_) => "This file has only sound in it. CUE needs a video.".to_string(),
        None => cannot_open(&path, "No video was found in it."),
    })?;
    let dim = |k: &str| s[k].as_u64().filter(|v| *v > 0).ok_or_else(|| cannot_open(&path, "The size of the picture could not be read."));
    // Some files say that their edges are cut off. FFmpeg cuts them by itself.
    let cut = |a: &str, b: &str| {
        let of = |k: &str| s["side_data_list"].as_array().and_then(|l| l.iter().find_map(|d| d[k].as_u64())).unwrap_or(0);
        of(a) + of(b)
    };
    let left = |whole: u64, cut: u64| if cut < whole { (whole - cut) as u32 } else { whole as u32 };
    let mut width = left(dim("width")?, cut("crop_left", "crop_right"));
    let mut height = left(dim("height")?, cut("crop_top", "crop_bottom"));
    // Old cameras and discs store pixels that are not square.
    let shape = s["sample_aspect_ratio"].as_str().and_then(|r| {
        let (a, b) = r.split_once(':')?;
        Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?).filter(|r| r.is_finite() && (0.2..5.0).contains(r))
    });
    let shape = shape.unwrap_or(1.0);
    let stretch = (shape - 1.0).abs() > 0.005;
    if stretch {
        let even = |v: f64| ((v / 2.0).round() as u32 * 2).max(2);
        if shape > 1.0 {
            width = even(width as f64 * shape)
        } else {
            height = even(height as f64 / shape)
        }
    }
    let rotation = s["side_data_list"].as_array().and_then(|l| l.iter().find_map(|d| d["rotation"].as_f64())).unwrap_or(0.0);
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
    // The rate that fits every picture, if there is one. Phones leave out a
    // picture now and then, or are a hair too fast. Some recorders only save
    // one when the screen changes, and web pages keep any time at all.
    let whole = rate("r_frame_rate");
    let jumpy = whole.as_ref().is_none_or(|(f, _)| (f - fps).abs() > fps * 0.002);
    let uneven = jumpy || fps < 20.0;
    let known = |f: f64| [false, true].into_iter().any(|a| (usual(f, a).0 - f).abs() < 0.01);
    let american = whole.as_ref().is_some_and(|w| w.1.ends_with("/1001"));
    let steady = match whole {
        Some((f, t)) if known(f) && (fps > f * 0.8 || f < 31.0) => t,
        _ if !uneven => fps_text.clone(),
        // The same pictures, each of them a few times.
        Some((f, _)) if !jumpy && f.fract() == 0.0 => format!("{}/1", f * (24.0 / f).ceil()),
        // Many phones go from 30 pictures a second to 24 in the dark. The rate
        // that fits all of those would be 120.
        _ if fps > 20.0 => usual(fps, american).1,
        // There may be many more while something moves.
        Some((f, t)) if known(f) && f < 61.0 => t,
        _ => "30/1".into(),
    };
    let number = |j: &serde_json::Value| j.as_str().and_then(|d| d.parse::<f64>().ok());
    let secs = |j: &serde_json::Value| number(j).filter(|d| *d > 0.0);
    // Everything is counted from where the file starts. In an MKV its length
    // is counted from zero instead.
    let begin = number(&v["format"]["start_time"]).unwrap_or(0.0);
    let late = number(&s["start_time"]).map_or(0.0, |t| (t - begin).max(0.0));
    let mkv = v["format"]["format_name"].as_str().is_some_and(|n| n.contains("matroska"));
    let kind = v["format"]["format_name"].as_str().unwrap_or("");
    // A film can be made of photos too, one after the other. Phones keep a photo in the same kind of file as a video.
    let phone = v["format"]["tags"]["major_brand"].as_str().is_some_and(|b| ["heic", "heix", "mif1", "avif"].contains(&b));
    let photo = phone || kind == "image2" || kind.ends_with("_pipe");
    let duration = secs(&s["duration"])
        .map(|d| d + late)
        .or_else(|| secs(&v["format"]["duration"]).map(|d| if mkv && begin > 0.1 && d > begin { d - begin } else { d }))
        .or_else(|| last_picture(&path, begin).map(|t| t + 1.0 / fps))
        .filter(|d| !photo || *d > 1.5 / fps)
        .ok_or_else(|| cannot_open(&path, if photo { "It is a photo, not a video." } else { "The length of the video could not be read." }))?;
    // People may go on talking after the last picture that was saved.
    let whole = secs(&v["format"]["duration"]).filter(|w| uneven && !mkv && *w > duration + 0.5);
    let duration = whole.unwrap_or(duration);
    let tracks: Vec<String> = streams.iter().filter(|s| s["codec_type"] == "audio").map(|s| s["codec_name"].as_str().unwrap_or("").to_string()).collect();
    let blind = kind.split(',').any(|k| matches!(k, "mpegts" | "mpeg"));
    let late = |s: &serde_json::Value| number(&s["start_time"]).filter(|_| blind).map_or(0.0, |t| (t - begin).max(0.0));
    let late = streams.iter().filter(|s| s["codec_type"] == "audio").map(late).collect();
    let title = |s: &serde_json::Value| s["tags"]["title"].as_str().or(s["tags"]["TITLE"].as_str()).unwrap_or("").trim().to_string();
    let track_names = streams.iter().filter(|s| s["codec_type"] == "audio").map(title).collect();
    let sound = tracks.iter().position(|t| readable(t));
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
        steady,
        uneven,
        gappy: uneven || mkv,
        stretch,
        untagged,
        old_pal: s["color_space"] == "bt470bg",
        hdr: ["smpte2084", "arib-std-b67"].into_iter().find(|t| s["color_transfer"] == *t),
        audio_codec: sound.map(|n| tracks[n].clone()),
        sound: sound.unwrap_or(0),
        late,
        blind,
        woven: s["field_order"].as_str().is_some_and(|o| ["tt", "bb", "tb", "bt"].contains(&o)),
        tracks,
        track_names,
    })
}

/// Reads a rate such as "30000/1001".
pub fn rate(text: &str) -> Option<f64> {
    let (a, b) = text.split_once('/')?;
    Some(a.parse::<f64>().ok()? / b.parse::<f64>().ok()?).filter(|f| f.is_finite() && *f > 0.0)
}

/// Goes right behind the filters that repeat a picture while it stands still.
/// FFmpeg hands on all of those copies at once, and every filter after this one
/// would make a new picture of each: a few minutes would fill the memory. Here
/// a tiny picture beats the time, and they come one by one. The real ones have
/// to be the first input: what is known about the whole video comes from there.
pub fn one_by_one(rate: &str) -> String {
    format!("[all];color=s=16x16:r={rate},fps={rate}:start_time=0[beat];[all][beat]streamselect=inputs=2:map=0,")
}

/// The rate that editors know which is nearest to this one. American ones are a
/// hair slower than a whole number.
fn usual(fps: f64, american: bool) -> (f64, String) {
    let whole = [24.0, 25.0, 30.0, 50.0, 60.0, 120.0].into_iter().min_by(|a: &f64, b| (a / fps).ln().abs().total_cmp(&(b / fps).ln().abs())).unwrap();
    if american {
        (whole / 1.001, format!("{whole}000/1001"))
    } else {
        (whole, format!("{whole}/1"))
    }
}

/// How the pictures of a video come.
pub struct Pace {
    /// The longest time that one picture stands still.
    pub still: f64,
    /// The usual rate for how fast they come while something moves.
    pub rate: String,
    /// When each of them comes.
    pub times: Vec<f64>,
}

/// Looks at the time of every picture. This reads the whole file, or only its
/// first two minutes if just the rate is wanted.
pub fn pace(info: &VideoInfo, all: bool, cancel: &AtomicBool) -> Option<Pace> {
    let mut c = tools::command("ffprobe");
    if !all {
        c.args(["-read_intervals", "%+120"]);
    }
    c.args(["-v", "quiet", "-select_streams", "V:0", "-show_entries", "format=start_time:packet=pts_time", "-of", "csv"]).arg(&info.path);
    let mut child = Kill::new(c.stdin(Stdio::null()).stderr(Stdio::null()).stdout(Stdio::piped()).spawn().ok()?);
    let (mut times, mut begin) = (Vec::new(), 0.0);
    for line in std::io::BufReader::new(child.stdout.take()?).lines().map_while(Result::ok) {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let mut parts = line.split(',');
        match (parts.next(), parts.next().and_then(|t| t.parse::<f64>().ok())) {
            (Some("packet"), Some(t)) => times.push(t),
            (Some("format"), Some(t)) => begin = t,
            _ => {}
        }
    }
    let mut times: Vec<f64> = times.into_iter().map(|t| t - begin).filter(|t| *t < info.duration).collect();
    times.sort_by(f64::total_cmp);
    times.dedup();
    // The sound is often a little longer than the picture.
    let ends = [*times.first()?, info.duration - times.last()? - 0.5];
    let still = times.windows(2).map(|w| w[1] - w[0]).chain(ends).fold(0.0, f64::max);
    // Every one of them may come a little early or late, so four at a time, and
    // of those the fastest quarter.
    let mut four: Vec<f64> = times.windows(5).map(|w| (w[4] - w[0]) / 4.0).collect();
    four.sort_by(f64::total_cmp);
    let Some(step) = four.get(four.len() / 4) else { return Some(Pace { still, rate: info.steady.clone(), times }) };
    // Slow ones are shown a few times each.
    let fast = if 1.0 / step < 19.0 { (23.5 * step).ceil() / step } else { 1.0 / step };
    let same = rate(&info.steady).is_some_and(|s| (s / fast - 1.0).abs() < 0.02);
    let rate = if same { info.steady.clone() } else { usual(fast, info.steady.ends_with("/1001")).1 };
    Some(Pace { still, rate, times })
}

/// Whether ffmpeg can turn this kind of sound into sound. New iPhones add a
/// track that only Apple can read, beside an ordinary one.
fn readable(track: &str) -> bool {
    !matches!(track, "" | "none" | "unknown" | "apple_apac")
}

/// When the last picture is shown, for files that do not say how long they
/// are: a recorder that crashed, or a web page. This reads the whole file.
fn last_picture(path: &Path, begin: f64) -> Option<f64> {
    let mut c = tools::command("ffprobe");
    c.args(["-v", "quiet", "-select_streams", "V:0", "-show_entries", "packet=pts_time", "-of", "csv=p=0"]).arg(path);
    let out = c.stdin(Stdio::null()).output().ok()?;
    let times = out.stdout.split(|b| *b == b'\n').rev().take(100);
    let times = times.filter_map(|l| std::str::from_utf8(l).ok()?.trim().trim_end_matches(',').parse::<f64>().ok());
    times.max_by(f64::total_cmp).map(|t| t - begin).filter(|t| *t > 0.0)
}

impl VideoInfo {
    /// The sound tracks that can be used, by number and kind.
    pub fn sounds(&self) -> impl Iterator<Item = (usize, &str)> {
        self.tracks.iter().map(String::as_str).enumerate().filter(|t| readable(t.1))
    }

    /// Plays and listens to this track, or to the first one if it is not there.
    /// Returns whether that is another one than before.
    pub fn choose_sound(&mut self, wanted: Option<usize>) -> bool {
        let first = self.sounds().next().map(|t| t.0);
        let Some(n) = wanted.filter(|w| self.sounds().any(|t| t.0 == *w)).or(first) else { return false };
        self.audio_codec = Some(self.tracks[n].clone());
        std::mem::replace(&mut self.sound, n) != n
    }

    /// What a sound track is called in the window.
    pub fn sound_name(&self, n: usize) -> String {
        match self.track_names.get(n).map_or("", String::as_str) {
            "" => format!("Track {}", n + 1),
            name => format!("Track {}: {name}", n + 1),
        }
    }

    /// Stored as red, green and blue, as some recordings of a screen are.
    pub fn is_rgb(&self) -> bool {
        ["rgb", "bgr", "gbr", "argb", "abgr", "0rgb", "0bgr"].iter().any(|k| self.pix_fmt.starts_with(k))
    }

    /// Pictures a second while something moves. The average is less if the
    /// recorder saves none while the screen stands still.
    pub fn pictures(&self) -> f64 {
        if self.uneven {
            rate(&self.steady).unwrap_or(30.0)
        } else {
            self.fps
        }
    }

    /// The silence before the sound begins, as an ffmpeg filter. In such a file
    /// ffmpeg counts from the first sound if it does not read the pictures. It
    /// opened the file at time `from`.
    pub fn silence(&self, from: f64) -> String {
        let late = self.late.get(self.sound).map_or(0.0, |l| l - from);
        if late > 0.01 {
            format!("adelay={:.0}:all=1,", late * 1000.0)
        } else {
            String::new()
        }
    }

    /// Has ffmpeg open the video at time `t`. What this returns goes in front
    /// of all other filters, for the picture and for the sound.
    fn open_at(&self, c: &mut Command, t: f64) -> (String, String) {
        if !self.blind {
            c.args(["-ss", &format!("{t:.6}"), "-i"]).arg(&self.path);
            return Default::default();
        }
        // Begin well before, and leave out what is too early.
        let from = (t - 10.0).max(0.0);
        if from > 0.0 {
            c.args(["-ss", &format!("{from:.6}")]);
        }
        c.arg("-i").arg(&self.path);
        let cut = t - from;
        let (picture, sound) = (format!("trim=start={cut:.6},setpts=PTS-{cut:.6}/TB,"), format!("atrim=start={cut:.6},asetpts=PTS-{cut:.6}/TB,"));
        let silence = self.silence(from);
        if cut > 0.0 {
            (picture, silence + &sound)
        } else {
            (String::new(), silence)
        }
    }

    /// Has ffmpeg open a video in which a picture may be on the screen for long.
    /// It begins `back` seconds before `t`, at a picture that needs no other.
    /// What this returns goes in front of all other filters: it repeats each
    /// picture until the next, also the very last, and gives the one of time `t`
    /// first, and then one for every step, up to `count`.
    fn open_still(&self, c: &mut Command, t: f64, back: f64, count: f64) -> String {
        let at = (t + 0.002 - back).max(0.0);
        c.args(["-noaccurate_seek", "-ss", &format!("{at:.6}"), "-i"]).arg(&self.path);
        let steady = &self.steady;
        // The very first one is also shown before its time, while there is only sound.
        let first = if back > t { ":start_time=0" } else { "" };
        let end = (count - 0.1) / self.pictures();
        format!("settb=AVTB,setpts=PTS-{:.6}/TB,fps={steady}:round=up{first},tpad=stop=-1:stop_mode=clone,trim=start=0:end={end:.6},", t + 0.002 - at)
    }

    /// Whether it has more than the usual 8 bits per colour.
    pub fn deep(&self) -> bool {
        let depth = self.pix_fmt.trim_end_matches("le").trim_end_matches("be");
        self.hdr.is_some() || ["p10", "p12", "p14", "p16", "p010", "p012", "p016", "p210"].iter().any(|d| depth.ends_with(d))
    }

    /// ffmpeg filters that come before all others: they give the picture square
    /// pixels, and the usual colours if it does not say which it has.
    pub fn prepare(&self) -> String {
        let mut f = String::new();
        if self.woven {
            f += "bwdif=mode=send_frame:deint=interlaced,";
        }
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
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    // From the colours of ordinary video to the wider ones of HDR (BT.2087).
    let wide = [0.6274 * r + 0.3293 * g + 0.0433 * b, 0.0691 * r + 0.9195 * g + 0.0114 * b, 0.0164 * r + 0.0880 * g + 0.8956 * b];
    wide.map(|v| {
        // White becomes 203 nits, the usual level for text (BT.2408).
        let code = if curve == "smpte2084" {
            let p = (v * 203.0 / 10_000.0).max(0.0).powf(0.159_301_76);
            ((0.835_937_5 + 18.851_563 * p) / (1.0 + 18.6875 * p)).powf(78.84375)
        } else {
            let v = v * 0.265;
            if v <= 1.0 / 12.0 {
                (3.0 * v).sqrt()
            } else {
                0.178_832_77 * (12.0 * v - 0.284_668_92).ln() + 0.559_910_7
            }
        };
        (code.clamp(0.0, 1.0) * 255.0).round() as u8
    })
}

#[derive(Clone)]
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

/// Ends ffmpeg when nobody needs it any more.
struct Kill(Option<Child>);

impl Kill {
    fn new(c: Child) -> Kill {
        tools::tie(&c);
        Kill(Some(c))
    }
}

impl std::ops::Deref for Kill {
    type Target = Child;
    fn deref(&self) -> &Child {
        self.0.as_ref().unwrap()
    }
}

impl std::ops::DerefMut for Kill {
    fn deref_mut(&mut self) -> &mut Child {
        self.0.as_mut().unwrap()
    }
}

impl Drop for Kill {
    fn drop(&mut self) {
        let Some(mut c) = self.0.take() else { return };
        let _ = c.kill();
        // With a graphics card it takes a tenth of a second to end. The window
        // must not stand still for that long, so somebody else waits for it.
        if !matches!(c.try_wait(), Ok(Some(_))) {
            let _ = std::thread::Builder::new().spawn(move || c.wait());
        }
    }
}

/// Which picture is wanted, and whether the mouse is still moving.
#[derive(Clone, Copy)]
struct Wish {
    t: f64,
    quick: bool,
    /// It is on the screen already. Only the ones around it are missing.
    seen: bool,
}

#[derive(Default)]
struct Slot {
    wish: Option<Wish>,
    /// Where somebody may go next, the likeliest first.
    soon: Vec<f64>,
    /// No time for those now.
    busy: bool,
    /// When a picture was last asked for, or `soon` changed.
    since: Option<Instant>,
    /// The one of `soon` that is being fetched right now.
    making: Option<f64>,
    over: bool,
}

impl Slot {
    /// Whether the picture that is being fetched in advance is of no use any
    /// more. Then the caller stops ffmpeg.
    fn gives_up(&mut self, useless: impl Fn(f64) -> bool) -> bool {
        self.making.take_if(|t| useless(*t)).is_some()
    }

    /// The next picture to fetch in advance, and how long to wait before that.
    fn missing(&self, ahead: &[(f64, Option<Frame>)]) -> Option<(f64, Duration)> {
        let t = *self.soon.iter().find(|t| !self.busy && !ahead.iter().any(|a| a.0 == **t))?;
        Some((t, Scrubber::QUIET.saturating_sub(self.since.map_or(Duration::ZERO, |s| s.elapsed()))))
    }
}

/// The ffmpeg that is looking for a picture, and whether a similar one is on
/// the screen already.
type Looking = Arc<Mutex<Option<(Child, bool)>>>;

/// Shows single frames while paused. Only the newest request is served.
pub struct Scrubber {
    slot: Arc<(Mutex<Slot>, Condvar)>,
    looking: Looking,
    pub frames: Receiver<Frame>,
}

impl Scrubber {
    /// Nothing is fetched in advance before the last choice is this long ago,
    /// or going quickly through many captions would start an ffmpeg for each.
    const QUIET: Duration = Duration::from_millis(100);
    /// How many single pictures are kept: the ones that were wanted in advance,
    /// and the last ones that were seen, for going back to them. Each needs up
    /// to 4 MB.
    const KEPT: usize = 20;

    pub fn new(info: &VideoInfo, wake: impl Fn() + Send + 'static) -> Self {
        let slot: Arc<(Mutex<Slot>, Condvar)> = Arc::default();
        let looking = Looking::default();
        let (tx, frames) = sync_channel(4);
        let (s, info, l) = (slot.clone(), info.clone(), looking.clone());
        std::thread::spawn(move || {
            let gone = std::cell::Cell::new(false);
            let send = |f: Frame| {
                gone.set(gone.get() || tx.send(f).is_err());
                wake();
            };
            let stale = || s.0.lock().unwrap().wish.is_some();
            let (mut kept, mut last) = (Around::default(), -1.0);
            // By the very time that is asked for. One that ffmpeg cannot give is
            // remembered as well, or it would be tried for ever.
            let mut ahead: Vec<(f64, Option<Frame>)> = Vec::new();
            while !gone.get() {
                let mut wish = {
                    let mut g = s.0.lock().unwrap();
                    loop {
                        if g.over {
                            return;
                        }
                        if let Some(w) = g.wish.take() {
                            break w;
                        }
                        if g.soon.is_empty() {
                            ahead.clear();
                        }
                        g = match g.missing(&ahead) {
                            None => s.1.wait(g).unwrap(),
                            Some((_, left)) if !left.is_zero() => s.1.wait_timeout(g, left).unwrap().0,
                            Some((t, _)) => {
                                g.making = Some(t);
                                drop(g);
                                let f = exact(&info, t, &l, false);
                                let mut g = s.0.lock().unwrap();
                                if g.making.take().is_some() || f.is_some() {
                                    keep(&mut ahead, t, f, &g.soon);
                                }
                                g
                            }
                        };
                    }
                };
                // Somebody goes from picture to picture, and not anywhere else.
                let step = wish.seen || !wish.quick && (wish.t - last).abs() < 2.5 / info.pictures();
                last = wish.t;
                if let Some(f) = kept.at(&info, wish.t) {
                    if !wish.seen {
                        send(f);
                    }
                    continue;
                }
                if !step {
                    // Up to 60 MB that nobody steps through any more.
                    kept = Around::default();
                }
                let found = ahead.iter().find(|a| a.0 == wish.t && !wish.seen);
                if let Some(f) = found.and_then(|a| a.1.clone()) {
                    send(f.clone());
                    keep(&mut ahead, wish.t, Some(f), &s.0.lock().unwrap().soon);
                    wish.seen = true;
                }
                // While dragging, the nearest picture that can be had at once.
                // It is shown before the exact one is looked for.
                let near = (wish.quick && !wish.seen).then(|| near(&info, wish.t, &l)).flatten();
                let similar = near.is_some();
                if let Some(f) = near {
                    send(f);
                    if stale() {
                        continue;
                    }
                }
                if let Some(f) = (!wish.seen).then(|| exact(&info, wish.t, &l, similar)).flatten() {
                    keep(&mut ahead, wish.t, Some(f.clone()), &s.0.lock().unwrap().soon);
                    send(f);
                }
                if !step || stale() {
                    continue;
                }
                // The next steps are there at once if the pictures around this
                // one are ready. Getting them together takes as long as one.
                kept = Around::default();
                let mut waits: Option<f64> = None;
                around(&info, wish.t, &l, &mut kept, &mut |kept| {
                    let mut g = s.0.lock().unwrap();
                    if g.over {
                        return false;
                    }
                    if let Some(w) = g.wish.filter(|w| kept.will_have(w.t)) {
                        (waits, g.wish) = (Some(w.t), None);
                        last = w.t;
                    }
                    let elsewhere = g.wish.is_some();
                    drop(g);
                    if let Some(f) = waits.and_then(|t| kept.at(&info, t)) {
                        waits = None;
                        send(f);
                    }
                    !elsewhere
                });
                if let Some(f) = waits.filter(|_| !stale()).and_then(|t| exact(&info, t, &l, false)) {
                    send(f);
                }
            }
        });
        Scrubber { slot, looking, frames }
    }

    /// Asks for the picture at a time.
    pub fn request(&self, t: f64) {
        self.ask(Wish { t, quick: false, seen: false });
    }

    /// The picture at this time is on the screen, as the video has just stopped
    /// there. Makes the steps from it to the next ones quick.
    pub fn settle(&self, t: f64) {
        self.ask(Wish { t, quick: false, seen: true });
    }

    /// The same while the mouse moves: a picture from close by comes first.
    pub fn drag(&self, t: f64) {
        self.ask(Wish { t, quick: true, seen: false });
    }

    /// Says where somebody may go next, the likeliest first. Those pictures are
    /// fetched as soon as nothing else is wanted, and not while CUE is `busy`.
    /// Without any such place, all pictures that were kept for this go.
    pub fn expect(&self, soon: Vec<f64>, busy: bool) {
        let mut g = self.slot.0.lock().unwrap();
        if g.busy == busy && g.soon == soon {
            return;
        }
        (g.soon, g.busy, g.since) = (soon, busy, Some(Instant::now()));
        let useless = busy || g.making.is_some_and(|t| !g.soon.contains(&t));
        if g.gives_up(|_| useless) {
            self.stop_if(|_| true);
        }
        drop(g);
        self.slot.1.notify_one();
    }

    /// Ends the ffmpeg that is looking for a picture, if that one is `similar`
    /// or not. Whoever calls this holds the slot, so that no other one can have
    /// begun meanwhile: it would be the one that somebody waits for.
    fn stop_if(&self, which: impl Fn(bool) -> bool) {
        if let Some((c, _)) = self.looking.lock().unwrap().as_mut().filter(|l| which(l.1)) {
            let _ = c.kill();
        }
    }

    /// The video plays now, so nobody waits for a picture any more.
    pub fn rest(&self) {
        let mut g = self.slot.0.lock().unwrap();
        (g.wish, g.making) = (None, None);
        self.stop_if(|_| true);
    }

    fn ask(&self, wish: Wish) {
        let mut g = self.slot.0.lock().unwrap();
        (g.wish, g.since) = (Some(wish), Some(Instant::now()));
        // The very one that is wanted may be on its way already.
        let useless = g.gives_up(|t| t != wish.t);
        // An exact picture nobody waits for any more. Others are left to
        // finish, or a key that is held would never show anything.
        self.stop_if(|similar| similar || useless);
        drop(g);
        self.slot.1.notify_one();
    }
}

impl Drop for Scrubber {
    fn drop(&mut self) {
        self.slot.0.lock().unwrap().over = true;
        self.slot.1.notify_one();
        if let Some((c, _)) = &mut *self.looking.lock().unwrap() {
            let _ = c.kill();
        }
    }
}

/// Keeps a picture for when somebody comes to this time. Another one goes for
/// it, the one not seen for the longest time that nobody is expected to want.
fn keep(ahead: &mut Vec<(f64, Option<Frame>)>, t: f64, f: Option<Frame>, soon: &[f64]) {
    ahead.retain(|a| a.0 != t);
    ahead.push((t, f));
    if ahead.len() > Scrubber::KEPT {
        let old = ahead.iter().position(|a| !soon.contains(&a.0)).unwrap_or(0);
        ahead.remove(old);
    }
}

/// How far to go back for `open_still`. ffmpeg finds a place in an MP4 by the
/// time at which a picture is decoded. After a still part that may be long
/// before it is shown, and then ffmpeg begins with a picture from the future.
/// The one that is wanted is missing then, and has to be looked for from
/// further back.
fn further_back() -> impl Iterator<Item = f64> {
    std::iter::successors(Some(0.0), |b| Some(if *b == 0.0 { 1.0 } else { b * 2.0 }))
}

/// Reads the times of the pictures from what the filter "showinfo" says. They
/// come before the pictures themselves.
fn told_times(log: impl Read + Send + 'static) -> Receiver<f64> {
    let (tx, times) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut unit = 0.0;
        // The title of an old video may be no proper text.
        let lines = std::io::BufReader::new(log).split(b'\n').map_while(Result::ok);
        for l in lines.map(|l| String::from_utf8_lossy(&l).into_owned()).filter(|l| l.contains("showinfo")) {
            let word = |name: &str| l.split_once(name).and_then(|x| x.1.split_whitespace().next().map(|w| w.trim_end_matches(',').to_string()));
            if let Some(tb) = word("config in time_base:").and_then(|w| rate(&w)) {
                unit = tb;
            } else if let Some(pts) = word(" pts:").and_then(|w| w.parse::<f64>().ok()) {
                let _ = tx.send(pts * unit);
            }
        }
    });
    times
}

/// A few pictures one after another, all from one run of ffmpeg.
#[derive(Default)]
struct Around {
    /// ffmpeg gave every picture from here on, up to `to`.
    from: f64,
    to: f64,
    /// With their times. Those of a recording with still parts come at a steady
    /// pace, and each is the one that is on the screen then.
    list: Vec<(f64, Frame)>,
}

impl Around {
    const SIDE: f64 = 8.0;

    /// The very same picture that `exact` would find.
    fn at(&self, info: &VideoInfo, t: f64) -> Option<Frame> {
        let gap = 1.0 / info.fps;
        let t = t.clamp(0.0, (info.duration - gap).max(0.0));
        let found = if info.gappy {
            self.list.iter().find(|s| (s.0 - t).abs() < 1e-4)
        } else {
            let first = (t - gap + 0.001).max(0.0);
            self.list.iter().find(|s| s.0 >= first).filter(|_| first > self.from - 1e-6)
        };
        found.map(|(_, f)| Frame { t, w: f.w, h: f.h, rgba: f.rgba.clone() })
    }

    /// Whether this time is among the ones that are being fetched.
    fn will_have(&self, t: f64) -> bool {
        self.from < t && t < self.to
    }
}

/// Fetches the pictures before and after `t`. `more` is called after each one,
/// and says whether to go on.
fn around(info: &VideoInfo, t: f64, looking: &Looking, kept: &mut Around, more: &mut dyn FnMut(&Around) -> bool) -> Option<()> {
    if info.blind {
        return None; // ffmpeg cannot go to a certain time in it
    }
    let step = 1.0 / info.pictures();
    let before = Around::SIDE.min((t / step).floor());
    let from = (t - before * step - if info.gappy { 0.0 } else { 1.0 / info.fps - 0.001 }).max(0.0);
    (kept.from, kept.to) = (from, t + (Around::SIDE + 0.5) * step);
    let (w, h) = preview_size(info);
    let count = before + Around::SIDE + 1.0;
    for back in further_back() {
        let mut c = tools::command("ffmpeg");
        c.args(["-hide_banner", "-nostats", "-v", "info", "-nostdin"]);
        let cut = if info.gappy { info.open_still(&mut c, from, back, count) } else { info.open_at(&mut c, from).0 };
        let filters = format!("{cut}showinfo=checksum=0,{}scale={w}:{h}:flags=bilinear,{}null", info.prepare(), info.flatten());
        c.args(["-map", "0:V:0", "-frames:v", &count.to_string(), "-fps_mode", "passthrough", "-vf", &filters, "-pix_fmt", "rgba", "-f", "rawvideo", "-"]);
        let mut child = c.stdin(Stdio::null()).stderr(Stdio::piped()).stdout(Stdio::piped()).spawn().ok()?;
        tools::tie(&child);
        let (mut pipe, times) = (child.stdout.take()?, told_times(child.stderr.take()?));
        *looking.lock().unwrap() = Some((child, false));
        let missing = loop {
            let mut rgba = vec![0u8; w * h * 4];
            if pipe.read_exact(&mut rgba).is_err() {
                // The next one may come later than all that are wanted.
                break kept.list.is_empty() && ended_well(looking);
            }
            let Ok(at) = times.recv_timeout(Duration::from_secs(2)) else { break false };
            if info.gappy && kept.list.is_empty() && at > step / 2.0 {
                break true;
            }
            let at = if info.gappy { from + kept.list.len() as f64 * step } else { from + at };
            kept.list.push((at, Frame { t: at, w, h, rgba }));
            if !more(kept) {
                break false;
            }
        };
        stop(looking);
        if !missing || !info.gappy || back > from {
            break;
        }
    }
    Some(())
}

/// Stops ffmpeg if it is still looking.
fn stop(looking: &Looking) {
    let child = looking.lock().unwrap().take();
    drop(child.map(|c| Kill(Some(c.0))));
}

/// Whether ffmpeg came to its end by itself, without a mistake. This waits for
/// it, so it must have closed its pipe already.
fn ended_well(looking: &Looking) -> bool {
    let child = looking.lock().unwrap().take();
    child.is_some_and(|mut c| c.0.wait().is_ok_and(|s| s.success()))
}

/// The picture that is on the screen at time `t`.
pub fn grab(info: &VideoInfo, t: f64) -> Option<Frame> {
    exact(info, t, &Looking::default(), false)
}

fn exact(info: &VideoInfo, t: f64, looking: &Looking, similar: bool) -> Option<Frame> {
    let gap = 1.0 / info.fps;
    let t = t.clamp(0.0, (info.duration - gap).max(0.0));
    // ffmpeg gives the first picture that is not too early. So ask for a moment
    // just after the one before, or rounding would often skip a picture. The
    // length may be a little off, and then there is none at the very end.
    let from = (t - gap + 0.001).max(0.0);
    if info.gappy && !info.blind {
        // Nothing at all if the first one would come later. To take two halves
        // apart, ffmpeg needs the ones after it as well.
        let (count, first) = if info.woven { (3.0, format!("select='lt(t,{:.6})+gt(selected_n,0)',", 0.9 / info.pictures())) } else { (1.0, String::new()) };
        // The one before may be from long ago.
        for back in further_back().take_while(|b| *b <= 2.0 * t + 1.0) {
            let mut c = tools::command("ffmpeg");
            c.args(["-v", "error", "-nostdin"]);
            let cut = info.open_still(&mut c, t, back, count) + &first;
            match still(info, c, &cut, looking, similar) {
                Ok(f) => return Some(Frame { t, ..f }),
                Err(stopped) if stopped => return None,
                Err(_) => {}
            }
        }
        // Perhaps it can be had like any other.
    }
    let one = |from: f64| {
        let mut c = tools::command("ffmpeg");
        c.args(["-v", "error", "-nostdin"]);
        let (cut, _) = info.open_at(&mut c, from);
        still(info, c, &cut, looking, similar).ok()
    };
    let last = t + 3.0 * gap > info.duration;
    let picture = one(from).or_else(|| last.then(|| one((from - 2.0 * gap).max(0.0))).flatten())?;
    Some(Frame { t, ..picture })
}

/// The picture before `t` that does not depend on any other.
fn near(info: &VideoInfo, t: f64, looking: &Looking) -> Option<Frame> {
    if info.blind {
        return None;
    }
    let mut c = tools::command("ffmpeg");
    c.args(["-v", "error", "-nostdin", "-noaccurate_seek", "-skip_frame", "nokey", "-ss", &format!("{t:.6}"), "-i"]).arg(&info.path);
    Some(Frame { t, ..still(info, c, "", looking, false).ok()? })
}

/// One picture. Without one, this tells whether ffmpeg was stopped or could not
/// do it. Otherwise there is none.
fn still(info: &VideoInfo, mut c: Command, cut: &str, looking: &Looking, similar: bool) -> Result<Frame, bool> {
    let (w, h) = preview_size(info);
    let filters = format!("{cut}{}scale={w}:{h}:flags=bilinear,{}null", info.prepare(), info.flatten());
    c.args(["-map", "0:V:0", "-frames:v", "1", "-fps_mode", "passthrough", "-vf", &filters, "-pix_fmt", "rgba", "-f", "rawvideo", "-"]);
    let mut child = c.stdin(Stdio::null()).stderr(Stdio::null()).stdout(Stdio::piped()).spawn().map_err(|_| true)?;
    tools::tie(&child);
    let mut pipe = child.stdout.take().ok_or(true)?;
    *looking.lock().unwrap() = Some((child, similar));
    let mut rgba = vec![0u8; w * h * 4];
    if pipe.read_exact(&mut rgba).is_ok() {
        stop(looking);
        return Ok(Frame { t: 0.0, w, h, rgba });
    }
    Err(!ended_well(looking))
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
        let (sound, filters) = (format!("0:a:{}", info.sound), format!("{}{IN_STEP}", info.silence(0.0)));
        std::thread::spawn(move || {
            const HZ: usize = 8000;
            let child = tools::command("ffmpeg")
                .args(["-v", "error", "-nostdin", "-i"])
                .arg(&path)
                .args(["-map", &sound, "-af", &filters, "-ac", "1", "-ar", &HZ.to_string(), "-f", "s16le", "-"])
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .stdout(Stdio::piped())
                .spawn();
            let Ok(mut child) = child.map(Kill::new) else { return };
            let mut pipe = child.stdout.take().unwrap();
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
                    let top = b.as_chunks().0.iter().map(|s| i16::from_le_bytes(*s).unsigned_abs()).max().unwrap_or(0);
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

/// What the window and the sound card tell each other.
#[derive(Default)]
struct Talk {
    /// Sample frames handed to the sound card.
    played: AtomicU64,
    started: AtomicBool,
    /// How often the sound card has asked for sound.
    asked: AtomicU64,
    /// The first picture is ready, so the sound may begin.
    go: AtomicBool,
    /// Sample frames that are left out next.
    skip: AtomicU64,
    /// The bits of an f32.
    volume: AtomicU32,
    /// The sound card is gone, or the computer uses another one now.
    lost: AtomicBool,
}

struct Audio {
    stream: cpal::Stream,
    _child: Kill,
    rate: f64,
    talk: Arc<Talk>,
}

/// The sound as it comes from ffmpeg.
struct Feed {
    blocks: Receiver<Vec<f32>>,
    now: Vec<f32>,
    pos: usize,
    /// How many pairs to leave out.
    skip: usize,
    ended: bool,
}

impl Feed {
    /// The next sample for left and right. None at the end, or while ffmpeg is
    /// not that far yet.
    fn next(&mut self) -> Option<(f32, f32)> {
        loop {
            let over = self.skip.min((self.now.len() - self.pos) / 2);
            self.skip -= over;
            self.pos += 2 * over;
            if let [l, r, ..] = self.now[self.pos..] {
                self.pos += 2;
                return Some((l, r));
            }
            match self.blocks.try_recv() {
                Ok(v) => (self.now, self.pos) = (v, 0),
                Err(e) => {
                    self.ended = e == TryRecvError::Disconnected;
                    return None;
                }
            }
        }
    }
}

/// The sound card stands still until it is told to play.
fn open_audio(info: &VideoInfo, from: f64, speed: f64) -> Option<Audio> {
    info.audio_codec.as_ref()?;
    let device = cpal::default_host().default_output_device()?;
    let config: cpal::StreamConfig = device.default_output_config().ok()?.into();
    let (rate, ch) = (config.sample_rate, config.channels as usize);
    let mut cmd = tools::command("ffmpeg");
    cmd.args(["-v", "error", "-nostdin"]);
    let (_, cut) = info.open_at(&mut cmd, from);
    cmd.args(["-map", &format!("0:a:{}", info.sound), "-af", &format!("{cut}{IN_STEP},atempo={speed}")])
        .args(["-ac", "2", "-ar", &rate.to_string(), "-f", "f32le", "-"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped());
    let mut child = Kill::new(cmd.spawn().ok()?);
    let mut pipe = child.stdout.take()?;
    let (tx, blocks) = sync_channel::<Vec<f32>>(16);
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
            let samples = buf[..n].as_chunks().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
            if n == 0 || tx.send(samples).is_err() {
                return;
            }
        }
    });
    let talk: Arc<Talk> = Arc::default();
    let (t, e) = (talk.clone(), talk.clone());
    let mut feed = Feed { blocks, now: Vec::new(), pos: 0, skip: 0, ended: false };
    let stream = device
        .build_output_stream(
            config,
            move |out: &mut [f32], _: &cpal::OutputCallbackInfo| {
                t.asked.fetch_add(1, Ordering::Relaxed);
                if !t.go.load(Ordering::Acquire) {
                    return out.fill(0.0);
                }
                feed.skip += t.skip.swap(0, Ordering::Relaxed) as usize;
                let volume = f32::from_bits(t.volume.load(Ordering::Relaxed));
                let mut count = 0;
                for frame in out.chunks_mut(ch) {
                    let next = feed.next();
                    // While waiting for data the clock waits too; after the end it runs on.
                    count += (next.is_some() || feed.ended) as u64;
                    let (l, r) = next.map_or((0.0, 0.0), |(l, r)| (l * volume, r * volume));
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
                t.played.fetch_add(count, Ordering::Relaxed);
                if count > 0 {
                    t.started.store(true, Ordering::Relaxed);
                }
            },
            move |why| {
                // After anything else, such as a short gap, it goes on by itself.
                if matches!(why.kind(), ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated) {
                    e.lost.store(true, Ordering::Relaxed);
                }
            },
            None,
        )
        .ok()?;
    Some(Audio { stream, _child: child, rate: rate as f64, talk })
}

/// How much of the video is decoded while it plays. A computer that is too
/// slow for all of it gets less, so that the picture stays with the sound.
#[derive(Clone, Copy, PartialEq, PartialOrd, Debug)]
enum Effort {
    All,
    /// Without the pictures that no other picture needs.
    Less,
    /// Only the pictures that need no other: one every second or so.
    Least,
}

/// Works with every card on Windows. For a kind of video that the card does not
/// know, ffmpeg uses the processor.
const CARD: &str = if cfg!(windows) { "d3d11va" } else { "auto" };
/// How often the graphics card has let playback down since CUE was opened.
static LET_DOWN: AtomicU8 = AtomicU8::new(0);
/// How long first pictures take on this computer, in milliseconds. One that took
/// long counts for more than those after it.
static TOOK: AtomicU32 = AtomicU32::new(u32::MAX);

impl VideoInfo {
    /// Large or fast enough that the graphics card should decode it. All others
    /// are easy for any processor, and cannot fail because of a driver.
    pub fn heavy(&self) -> bool {
        self.width as f64 * self.height as f64 * self.fps > 1920.0 * 1080.0 * 48.0
    }
}

/// The pictures of the video from a certain time on.
struct Reel {
    frames: Receiver<Frame>,
    pending: Option<Frame>,
    effort: Effort,
    /// Decoded by the graphics card, as far as it can.
    card: bool,
    /// ffmpeg has ended.
    over: bool,
    /// Since when it has to keep up with the sound.
    due: Instant,
    /// Seconds from one picture to the next.
    step: f64,
    /// The time of the newest picture that has arrived.
    newest: f64,
    child: Kill,
}

impl Reel {
    /// Each picture is the one that `exact` gives for its time. So nothing
    /// changes on the screen when the video stops, or goes on.
    fn open(info: &VideoInfo, from: f64, effort: Effort, card: Option<&str>) -> Result<Reel, String> {
        let opened = Instant::now();
        let (w, h) = preview_size(info);
        let fps = info.pictures().min(if effort == Effort::All { 30.0 } else { 15.0 });
        let mut cmd = tools::command("ffmpeg");
        cmd.args(["-nostdin", "-hide_banner", "-nostats", "-v", if info.gappy { "info" } else { "error" }]);
        match effort {
            Effort::All => {}
            Effort::Less => drop(cmd.args(["-skip_frame", "noref"])),
            // From the one before, or a later one would be shown too early.
            Effort::Least => drop(cmd.args(["-noaccurate_seek", "-skip_frame", "nokey"])),
        }
        if info.gappy && effort != Effort::Least {
            cmd.arg("-noaccurate_seek");
        }
        if let Some(name) = card {
            cmd.args(["-hwaccel", name]);
        }
        // The one that is on the screen then has begun a little earlier.
        let (at, early, tell) = if info.gappy { (from, 0.002, "showinfo=checksum=0,") } else { ((from - 1.0 / info.fps + 0.001).max(0.0), 0.001, "") };
        let (cut, _) = info.open_at(&mut cmd, at);
        let time = format!("settb=AVTB,setpts=PTS-{:.6}/TB,", from - at + early);
        let filters = format!(
            "{cut}{tell}{time}{}fps={fps}:start_time=0:round=up{}scale={w}:{h}:flags=bilinear,{}null",
            info.prepare(),
            one_by_one(&fps.to_string()),
            info.flatten()
        );
        cmd.args(["-map", "0:V:0", "-vf", &filters, "-pix_fmt", "rgba", "-f", "rawvideo", "-"])
            .stdin(Stdio::null())
            .stderr(if info.gappy { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped());
        let mut child = Kill::new(cmd.spawn().map_err(|e| tools::no_start("ffmpeg", &e))?);
        let mut pipe = child.stdout.take().unwrap();
        let times = child.stderr.take().map(told_times);
        let (tx, frames) = sync_channel(6);
        let info = info.clone();
        std::thread::spawn(move || {
            // When the first picture is shown, and the one from before it.
            let (mut begin, mut before) = (0.0, None);
            for n in 0u64.. {
                let mut rgba = vec![0u8; w * h * 4];
                if pipe.read_exact(&mut rgba).is_err() {
                    return;
                }
                let at = n as f64 / fps;
                if n == 0 {
                    if effort == Effort::All {
                        let (new, old) = (opened.elapsed().as_millis() as u32, TOOK.load(Ordering::Relaxed));
                        TOOK.store(if old == u32::MAX { new } else { new.max(old / 4 * 3) }, Ordering::Relaxed);
                    }
                    begin = times.as_ref().and_then(|t| t.recv_timeout(Duration::from_secs(2)).ok()).unwrap_or(0.0) - early;
                    // It is a picture from the future, see `further_back`.
                    if begin > 0.0 && from > 0.0 {
                        before = grab(&info, from);
                    }
                }
                if let Some(f) = before.as_ref().filter(|_| at < begin) {
                    rgba.clone_from(&f.rgba);
                }
                if tx.send(Frame { t: from + at, w, h, rgba }).is_err() {
                    return;
                }
            }
        });
        Ok(Reel { frames, pending: None, effort, card: card.is_some(), over: false, due: opened, step: 1.0 / fps, newest: from, child })
    }

    /// Whether the next picture is there.
    fn ready(&mut self) -> bool {
        if self.pending.is_none() {
            self.pending = match self.frames.try_recv() {
                Ok(f) => Some(f),
                Err(e) => {
                    self.over |= e == TryRecvError::Disconnected;
                    None
                }
            };
            if let Some(f) = &self.pending {
                self.newest = f.t;
            }
        }
        self.pending.is_some()
    }
}

/// One run of playback from a start time. Dropping it stops everything.
pub struct Player {
    info: VideoInfo,
    from: f64,
    speed: f64,
    duration: f64,
    audio: Option<Audio>,
    clock: Option<Instant>,
    opened: Instant,
    /// When the sound was allowed to begin.
    begun: Option<Instant>,
    /// Smooths the audio clock, which advances one buffer at a time.
    last: (u64, Instant),
    /// When the sound card last asked for sound.
    alive: (u64, Instant),
    /// It has lost its sound.
    deaf: bool,
    shown: f64,
    /// Where it was last told to play from. Pictures from before that only lead
    /// there.
    begin: f64,
    /// The time of the picture that was given last.
    seen: Option<f64>,
    /// When the window last asked for a picture. It does not while it is
    /// minimised.
    looked: Instant,
    reel: Reel,
}

/// How long the sound waits for the first picture.
const WAIT: Duration = Duration::from_millis(2500);
/// The same if a first picture comes within `SOON` on this computer. It catches
/// up in no time then, and what somebody asks for is heard at once.
const SHORT_WAIT: Duration = Duration::from_millis(250);
const SOON: u32 = 900;
/// How long a picture that comes after the sound may take to catch up.
const GRACE: Duration = Duration::from_millis(1500);
/// How far the picture may fall behind the sound, in seconds of waiting.
const BEHIND: f64 = 0.7;
/// A second ahead, as with Shift and an arrow key, ffmpeg gets to sooner than a
/// new one would.
const AHEAD: f64 = 1.05;
/// The window did not ask for this long, so nobody could see it.
const AWAY: Duration = Duration::from_secs(1);

impl Player {
    /// `card` allows the graphics card to help with large videos.
    pub fn start(info: &VideoInfo, from: f64, speed: f64, volume: f32, card: bool) -> Result<Player, String> {
        let mut p = Player::waiting(info, from, speed, card)?;
        p.go(from, volume);
        Ok(p)
    }

    /// One that has everything ready, and waits for `go`.
    pub fn waiting(info: &VideoInfo, from: f64, speed: f64, card: bool) -> Result<Player, String> {
        let card = card && info.heavy() && LET_DOWN.load(Ordering::Relaxed) < 2;
        let reel = Reel::open(info, from, Effort::All, card.then_some(CARD))?;
        let now = Instant::now();
        Ok(Player {
            info: info.clone(),
            from,
            speed,
            duration: info.duration,
            audio: open_audio(info, from, speed),
            clock: None,
            opened: now,
            begun: None,
            last: (0, now),
            alive: (0, now),
            deaf: false,
            shown: from,
            begin: from,
            seen: None,
            looked: now,
            reel,
        })
    }

    /// Plays from `t`. What lies between is left out, but it never goes back.
    pub fn go(&mut self, t: f64, volume: f32) {
        let now = Instant::now();
        let over = t - self.shown;
        if over > 0.0 {
            (self.from, self.shown) = (self.from + over, t);
            self.reel.due = now; // ffmpeg has to get there first
            if let Some(a) = &self.audio {
                a.talk.skip.fetch_add((over / self.speed * a.rate) as u64, Ordering::Relaxed);
            }
        }
        self.begin = self.shown;
        (self.last.1, self.alive.1, self.looked) = (now, now, now);
        self.begun = self.begun.map(|_| now);
        if self.clock.is_some() {
            (self.from, self.clock) = (self.shown, Some(now));
        }
        self.set_volume(volume);
        self.sound_on();
    }

    fn sound_on(&self) {
        if let Some(a) = &self.audio {
            a.talk.go.store(self.begun.is_some(), Ordering::Release);
            let _ = a.stream.play();
        }
    }

    /// Stands still, and can go on at once. Gives the time of the picture on the
    /// screen, if that is the one which belongs there.
    pub fn rest(&mut self) -> Option<f64> {
        if let Some(a) = &self.audio {
            // Not every sound card can stand still. Then it gets silence.
            if a.stream.pause().is_err() {
                a.talk.go.store(false, Ordering::Release);
            }
        }
        self.seen.filter(|s| self.fit() && self.shown - s < 1.5 * self.reel.step)
    }

    /// Whether it may go on later. A new one is better if this one has lost its
    /// sound, or shows only some of the pictures.
    pub fn fit(&self) -> bool {
        let lost = self.audio.as_ref().is_some_and(|a| a.talk.lost.load(Ordering::Relaxed));
        !self.deaf && !lost && self.reel.effort == Effort::All
    }

    /// Whether this one, which plays now, gets to `t` sooner than a new one.
    pub fn near(&self, t: f64, speed: f64) -> bool {
        self.fit() && self.begun.is_some() && self.speed == speed && t >= self.shown && t - self.reel.newest < AHEAD
    }

    /// Current media time. Never runs backwards.
    pub fn time(&mut self) -> f64 {
        // A card or driver that cannot do it gives no picture at all.
        if self.begun.is_none() && self.reel.card && !self.reel.ready() && self.reel.over {
            LET_DOWN.store(2, Ordering::Relaxed);
            if let Ok(reel) = Reel::open(&self.info, self.from, Effort::All, None) {
                (self.reel, self.opened) = (reel, Instant::now());
            }
        }
        // Sound and picture begin together, if that does not take long.
        let soon = self.audio.is_some() && TOOK.load(Ordering::Relaxed) < SOON;
        let ready = self.reel.ready();
        if self.begun.is_none() && (ready || self.opened.elapsed() > if soon { SHORT_WAIT } else { WAIT }) {
            self.begun = Some(Instant::now());
            if !ready {
                self.reel.due += GRACE;
            }
            self.sound_on();
        }
        // A sound device that accepts a stream but never runs must not freeze playback.
        if let (Some(a), Some(begun)) = (&self.audio, self.begun) {
            if !a.talk.started.load(Ordering::Relaxed) && begun.elapsed().as_secs_f64() > 3.0 {
                (self.audio, self.deaf) = (None, true);
            }
        }
        self.keep_sound();
        let elapsed = match &self.audio {
            Some(a) => {
                let p = a.talk.played.load(Ordering::Relaxed);
                if p != self.last.0 {
                    self.last = (p, Instant::now());
                }
                let extra = if p == 0 { 0.0 } else { self.last.1.elapsed().as_secs_f64().min(0.05) };
                p as f64 / a.rate + extra
            }
            None => {
                // Start counting once the first picture is ready.
                if self.clock.is_none() && self.begun.is_some() {
                    self.clock = Some(Instant::now());
                }
                self.clock.map_or(0.0, |c| c.elapsed().as_secs_f64())
            }
        };
        self.shown = (self.from + elapsed * self.speed).max(self.shown).min(self.duration);
        self.shown
    }

    /// Headphones that are pulled out stop asking for sound. Then the computer
    /// uses its loudspeakers, so go on with those, or without any sound.
    fn keep_sound(&mut self) {
        let Some(a) = &self.audio else { return };
        let (n, now) = (a.talk.asked.load(Ordering::Relaxed), Instant::now());
        if n != self.alive.0 {
            self.alive = (n, now);
        }
        if !a.talk.lost.load(Ordering::Relaxed) && (n == 0 || self.alive.1.elapsed().as_secs_f64() < 1.0) {
            return;
        }
        // Not if this one never worked, or it would be tried for ever.
        let another = a.talk.started.load(Ordering::Relaxed).then(|| open_audio(&self.info, self.shown, self.speed)).flatten();
        if let Some(b) = &another {
            b.talk.volume.store(a.talk.volume.load(Ordering::Relaxed), Ordering::Relaxed);
        }
        (self.deaf, self.audio) = (another.is_none(), another);
        (self.from, self.last, self.alive) = (self.shown, (0, now), (0, now));
        self.begun = self.begun.map(|_| now);
        self.sound_on();
    }

    /// Heard at once, without starting again.
    pub fn set_volume(&self, v: f32) {
        if let Some(a) = &self.audio {
            a.talk.volume.store(v.to_bits(), Ordering::Relaxed);
        }
    }

    pub fn finished(&self) -> bool {
        self.shown >= self.duration - 0.001
    }

    /// The newest frame due at time `t`, if there is a new one.
    pub fn frame(&mut self, t: f64) -> Option<Frame> {
        let away = std::mem::replace(&mut self.looked, Instant::now()).elapsed() > AWAY;
        let mut due = None;
        while self.reel.ready() && self.reel.pending.as_ref().is_some_and(|f| f.t <= t + 0.005) {
            due = self.reel.pending.take();
        }
        self.catch_up(t, away);
        let due = due.filter(|f| f.t + self.reel.step > self.begin);
        self.seen = due.as_ref().map(|f| f.t).or(self.seen);
        due
    }

    /// Goes on from where the sound is, with less to do, if this computer
    /// cannot decode the video as fast as it is played.
    fn catch_up(&mut self, t: f64, away: bool) {
        // Nothing is late when ffmpeg has given all there is. The sound of a
        // recording may go on after its last picture.
        if self.reel.over && self.reel.child.try_wait().is_ok_and(|s| s.is_some_and(|s| s.success())) {
            return;
        }
        let waited = self.reel.due.elapsed().as_secs_f64();
        let ended = self.reel.newest + 0.5 > self.duration || t + 1.0 > self.duration;
        let late = self.begun.is_some() && t - self.reel.newest > BEHIND * self.speed && waited > 2.0 * BEHIND;
        // The ones that need no other may be many seconds apart.
        if !late || ended || self.reel.effort == Effort::Least && waited < 5.0 {
            return;
        }
        // Nobody took the pictures while the window was minimised. That is not
        // the fault of the computer, so go on just as before.
        if away {
            let card = self.reel.card.then_some(CARD);
            if let Ok(reel) = Reel::open(&self.info, (t + 0.5 * self.speed).min(self.duration), self.reel.effort, card) {
                self.reel = reel;
            }
            return;
        }
        let less = match self.reel.effort {
            // Perhaps the card has stopped, or is slower than the processor.
            Effort::All if self.reel.card => {
                LET_DOWN.fetch_add(1, Ordering::Relaxed);
                Effort::All
            }
            Effort::All => Effort::Less,
            _ => Effort::Least,
        };
        // Opening it takes a moment too.
        if let Ok(reel) = Reel::open(&self.info, (t + 0.5 * self.speed).min(self.duration), less, None) {
            self.reel = reel;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn made(dir: &Path, name: &str, filter: &str, more: &[&str]) -> VideoInfo {
        let path = dir.join(name);
        let mut c = tools::command("ffmpeg");
        c.args(["-v", "error", "-f", "lavfi", "-i", filter, "-fps_mode", "passthrough", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p"]);
        assert!(c.args(more).arg(&path).status().unwrap().success());
        probe(&path).unwrap()
    }

    #[test]
    fn photos_are_refused_and_films_made_of_photos_open() {
        let dir = tools::TempDir::new().unwrap();
        let make = |name: &str, more: &[&str]| {
            let path = dir.path().join(name);
            let mut c = tools::command("ffmpeg");
            c.args(["-v", "error", "-f", "lavfi", "-i", "testsrc2=s=160x120:r=10:d=1"]).args(more);
            assert!(c.arg(&path).status().unwrap().success(), "{name}");
            path
        };
        for name in ["a.jpg", "a.png", "a.bmp"] {
            let e = probe(&make(name, &["-frames:v", "1"])).err().unwrap_or_else(|| panic!("{name} opened"));
            assert!(e.starts_with("CUE cannot open") && e.ends_with("It is a photo, not a video."), "{name}: {e}");
        }
        // The photo of a phone, as far as its own marks tell.
        let phone = make("a.mp4", &["-frames:v", "1"]);
        let mut data = std::fs::read(&phone).unwrap();
        data[8..12].copy_from_slice(b"heic");
        std::fs::write(&phone, data).unwrap();
        assert!(probe(&phone).unwrap_err().ends_with("It is a photo, not a video."));
        for name in ["b.avi", "b.mov", "b.mjpeg"] {
            let info = probe(&make(name, &["-c:v", "mjpeg"])).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(info.duration > 0.3, "{name}: {}", info.duration);
        }
    }

    /// In such files ffmpeg counts from the first sound.
    #[test]
    fn sound_that_begins_late_is_heard_late() {
        let dir = tools::TempDir::new().unwrap();
        for (name, late) in [("a.ts", 3.0), ("b.ts", 8.0), ("a.mpg", 3.0), ("a.mp4", 3.0)] {
            let mut c = tools::command("ffmpeg");
            c.args(["-v", "error", "-f", "lavfi", "-i", "testsrc2=s=160x120:r=25:d=18", "-itsoffset", &late.to_string()]);
            c.args(["-f", "lavfi", "-i", "sine=d=9", "-c:v", "libx264", "-preset", "ultrafast"]).arg(dir.path().join(name));
            assert!(c.status().unwrap().success());
            let info = probe(&dir.path().join(name)).unwrap();
            for t in [0.0, 1.5, 7.0, 10.0, 11.0] {
                let mut c = tools::command("ffmpeg");
                c.args(["-v", "error"]);
                let (_, cut) = info.open_at(&mut c, t);
                let sound =
                    c.args(["-map", "0:a:0", "-af", &format!("{cut}{IN_STEP}"), "-ac", "1", "-ar", "8000", "-f", "f32le", "-"]).output().unwrap().stdout;
                let loud = sound.as_chunks::<4>().0.iter().position(|b| f32::from_le_bytes(*b).abs() > 0.02);
                let (loud, want) = (loud.unwrap() as f64 / 8000.0, (late - t).max(0.0));
                assert!((loud - want).abs() < 0.1, "{name} at {t}: {loud}, not {want}");
            }
        }
    }

    #[test]
    fn pictures_that_are_fetched_together_are_the_right_ones() {
        let dir = tools::TempDir::new().unwrap();
        for info in [
            made(dir.path(), "even.mp4", "testsrc2=s=320x180:r=30000/1001:d=4", &["-g", "25"]),
            made(dir.path(), "obs.mkv", "testsrc2=s=320x180:r=30:d=4", &["-g", "40"]),
            made(dir.path(), "still.mp4", "testsrc2=s=320x180:r=30:d=4,select='lt(t,1)+gt(t,1.6)'", &["-g", "40"]),
            made(dir.path(), "new.mp4", "testsrc2=s=320x180:r=30:d=4,select='lt(t,1)+gt(t,1.6)'", &["-force_key_frames", "1.61", "-preset", "medium"]),
            // The sound begins before the first picture.
            made(dir.path(), "late.mkv", "testsrc2=s=320x180:r=30:d=4,setpts=PTS+0.4/TB[out0];sine=d=4.4[out1]", &[]),
        ] {
            let step = 1.0 / info.pictures();
            for middle in [0.0, 3.0, 27.0, 40.0, 58.0, (info.duration / step).floor() - 2.0] {
                let mut kept = Around::default();
                let mut calls = 0;
                around(&info, middle * step, &Looking::default(), &mut kept, &mut |_| {
                    calls += 1;
                    true
                });
                assert!(calls >= 9, "{}: {calls} at {middle}", info.path.display());
                for n in [-8, -5, -1, 0, 1, 4, 8] {
                    let t = ((middle + n as f64) * step).max(0.0);
                    let one = grab(&info, t).unwrap();
                    match kept.at(&info, t) {
                        Some(f) => assert!(f.rgba == one.rgba, "{} {t}: another picture", info.path.display()),
                        // Only the very last ones may be missing.
                        None => assert!(t > info.duration - 3.0 * step, "{} {t}: none", info.path.display()),
                    }
                }
                assert!(kept.at(&info, (middle + 11.0) * step).is_none() || (middle + 11.0) * step > info.duration - step);
            }
        }
    }

    #[test]
    fn times_are_read_also_when_the_title_is_no_proper_text() {
        let log = b"    title : caf\xe9\n[Parsed_showinfo_0 @ 0x1] config in time_base: 1/1000, frame_rate: 30/1\n\
            [Parsed_showinfo_0 @ 0x1] n:   0 pts:   1500 pts_time:1.5 duration: 33 fmt:yuv420p\n";
        assert_eq!(told_times(&log[..]).iter().collect::<Vec<_>>(), [1.5]);
    }

    #[test]
    fn steps_from_picture_to_picture_show_each_one() {
        let dir = tools::TempDir::new().unwrap();
        let info = made(dir.path(), "even.mp4", "testsrc2=s=320x180:r=30:d=4", &[]);
        let s = Scrubber::new(&info, || {});
        let wait = Duration::from_secs(20);
        for n in 20..45 {
            let t = n as f64 / 30.0;
            s.request(t);
            let f = s.frames.recv_timeout(wait).unwrap();
            assert!(f.rgba == grab(&info, t).unwrap().rgba, "picture {n}");
        }
        // Somewhere else, while the ones around are still on their way.
        s.request(10.0 / 30.0);
        s.request(11.0 / 30.0);
        s.request(3.0);
        let last = std::iter::from_fn(|| s.frames.recv_timeout(Duration::from_secs(3)).ok()).last().unwrap();
        assert!(last.rgba == grab(&info, 3.0).unwrap().rgba);
    }

    /// Waits until everything is there that was wanted in advance.
    fn fetched(s: &Scrubber) {
        let begun = Instant::now();
        // Nothing more to fetch: the thread waits, and has no ffmpeg.
        let idle = |g: &Slot| g.making.is_none() && g.wish.is_none() && g.since.is_some_and(|t| t.elapsed() > Scrubber::QUIET);
        let mut calm = 0;
        while calm < 20 {
            assert!(begun.elapsed().as_secs() < 20, "it fetches for ever");
            calm = if idle(&s.slot.0.lock().unwrap()) && s.looking.lock().unwrap().is_none() { calm + 1 } else { 0 };
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn pictures_where_somebody_may_go_next_are_there_at_once() {
        let dir = tools::TempDir::new().unwrap();
        // Only one picture that needs no other, so that each takes its time.
        let info = made(dir.path(), "v.mp4", "testsrc2=s=1280x720:r=30:d=12", &["-g", "900", "-preset", "medium"]);
        let s = Scrubber::new(&info, || {});
        let took = |t: f64| {
            let begun = Instant::now();
            s.request(t);
            let f = s.frames.recv_timeout(Duration::from_secs(20)).unwrap();
            let took = begun.elapsed();
            assert!(f.t == t && f.rgba == grab(&info, t).unwrap().rgba, "another picture at {t}");
            took
        };
        s.expect(vec![0.0], true);
        let slow = took(10.0);
        let soon = [11.0, 9.0, 11.5];
        s.expect(soon.to_vec(), false);
        fetched(&s);
        assert!(s.frames.try_recv().is_err(), "a picture that nobody asked for");
        for t in soon {
            let now = took(t);
            assert!(now < slow / 4, "{now:?} at {t}, and {slow:?} without");
        }
        // The one that was seen before is still there.
        assert!(took(10.0) < slow / 4);
        // Not while the video plays, and nothing is kept for a window that is not used.
        s.expect(vec![8.0], true);
        std::thread::sleep(Scrubber::QUIET * 3);
        assert!(s.slot.0.lock().unwrap().making.is_none());
        s.expect(Vec::new(), false);
        std::thread::sleep(Duration::from_millis(50));
        assert!(took(11.0) > slow / 4);
    }

    #[test]
    fn the_pictures_seen_last_are_kept_the_longest() {
        let mut ahead = Vec::new();
        let there = |ahead: &[(f64, Option<Frame>)], t: f64| ahead.iter().any(|a| a.0 == t);
        for n in 0..30 {
            keep(&mut ahead, n as f64, None, &[3.0]);
        }
        assert_eq!(ahead.len(), Scrubber::KEPT);
        assert!(there(&ahead, 3.0), "one that somebody may want next is gone");
        assert!(there(&ahead, 11.0) && !there(&ahead, 10.0));
        // Seen once more, so the next oldest goes instead.
        keep(&mut ahead, 11.0, None, &[3.0]);
        keep(&mut ahead, 30.0, None, &[3.0]);
        assert!(there(&ahead, 11.0) && !there(&ahead, 12.0));
        assert_eq!(ahead.len(), Scrubber::KEPT);
    }

    #[test]
    fn going_quickly_through_many_places_fetches_nothing_in_advance() {
        let dir = tools::TempDir::new().unwrap();
        // Late in this one a picture takes so long that it can be caught on its way.
        let info = made(dir.path(), "v.mp4", "testsrc2=s=1280x720:r=30:d=12", &["-g", "900", "-preset", "medium"]);
        let s = Scrubber::new(&info, || {});
        let making = || s.slot.0.lock().unwrap().making;
        let until = |t: f64| {
            let begun = Instant::now();
            while making() != Some(t) {
                assert!(begun.elapsed().as_secs() < 20, "{t} is not fetched in advance");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        let seen = |t: f64| loop {
            let f = s.frames.recv_timeout(Duration::from_secs(20)).unwrap_or_else(|_| panic!("the picture at {t} never comes"));
            if f.t == t {
                return f.rgba == grab(&info, t).unwrap().rgba;
            }
        };
        for n in 0..20 {
            let (t, begun) = (n as f64 / 4.0, Instant::now());
            s.request(t);
            s.expect(vec![t + 0.25, t - 0.25, t + 0.5], false);
            std::thread::sleep(Duration::from_millis(5));
            // A busy computer may have slept for longer.
            assert!(making().is_none() || begun.elapsed() >= Scrubber::QUIET, "at {t}");
        }
        // The last one is what is seen in the end.
        assert!(seen(4.75));
        // The one that is on its way is not begun again when it is wanted.
        s.expect(vec![11.5], false);
        until(11.5);
        s.request(11.5);
        assert!(seen(11.5));
        // Another one is wanted. The one on its way ends, and only that.
        for n in 0..10 {
            let t = n as f64 / 10.0;
            s.expect(vec![11.0 + t / 2.0], false);
            until(11.0 + t / 2.0);
            s.request(t);
            assert!(seen(t));
        }
    }

    /// Large pictures do not fit into the pipe, so ffmpeg waits for somebody to
    /// take them.
    #[test]
    fn looking_for_pictures_can_be_broken_off() {
        let dir = tools::TempDir::new().unwrap();
        let info = made(dir.path(), "v.mp4", "testsrc2=s=1280x720:r=30:d=4,select='lt(t,1)+gt(t,1.5)'", &["-force_key_frames", "1.52", "-preset", "medium"]);
        // At 1.4 s ffmpeg begins with a picture from the future.
        for (t, all) in [(0.5, false), (1.4, false), (1.4, true)] {
            let (tx, rx) = std::sync::mpsc::channel();
            let info = info.clone();
            std::thread::spawn(move || {
                let mut kept = Around::default();
                around(&info, t + Around::SIDE / 30.0, &Looking::default(), &mut kept, &mut |_| all);
                let _ = tx.send(kept.list.len());
            });
            let got = rx.recv_timeout(Duration::from_secs(15)).unwrap_or_else(|_| panic!("it waits for ever at {t}"));
            assert_eq!(got, if all { 17 } else { 1 });
        }
    }

    /// The picture on the screen stays when the video stops. So it has to be the
    /// very one that is found when somebody looks for that time.
    #[test]
    fn a_moving_picture_is_the_one_that_is_found_for_its_time() {
        let dir = tools::TempDir::new().unwrap();
        let clip = |name: &str, rate: &str, more: &[&str]| made(dir.path(), name, &format!("testsrc2=s=320x180:r={rate}:d=3"), more);
        let still = "testsrc2=s=320x180:r=30:d=3,select='lt(t,1)+gt(t,1.6)'";
        for info in [
            clip("24.mp4", "24000/1001", &["-g", "30"]),
            clip("25.mp4", "25", &["-g", "30"]),
            clip("30.mp4", "30", &["-g", "30", "-preset", "medium"]),
            clip("50.mp4", "50", &["-g", "40"]),
            clip("60.mp4", "60000/1001", &["-g", "40"]),
            clip("60.mkv", "60", &["-g", "40"]),
            clip("30.ts", "30", &["-g", "30"]),
            made(dir.path(), "still.mp4", still, &["-g", "40"]),
            made(dir.path(), "late.mkv", "testsrc2=s=320x180:r=30:d=3,setpts=PTS+0.4/TB[out0];sine=d=3.4[out1]", &[]),
        ] {
            for from in [0.0, 0.3, 1.2345, 1.5] {
                let reel = Reel::open(&info, from, Effort::All, None).unwrap();
                for f in reel.frames.iter().step_by(7).take(3) {
                    assert!((f.t - from).abs() < 1.0);
                    assert!(f.rgba == grab(&info, f.t).unwrap().rgba, "{} from {from}: another picture at {}", info.path.display(), f.t);
                }
            }
        }
    }

    /// Plays until the next picture, and gives its time and how long it took.
    pub(crate) fn next(p: &mut Player) -> (f64, Duration) {
        let begun = Instant::now();
        loop {
            let t = p.time();
            if let Some(f) = p.frame(t) {
                return (f.t, begun.elapsed());
            }
            assert!(begun.elapsed().as_secs() < 20, "no picture at {t}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn a_video_that_stands_still_goes_on_at_once() {
        let dir = tools::TempDir::new().unwrap();
        let info = made(dir.path(), "v.mp4", "testsrc2=s=1280x720:r=30:d=8[out0];sine=d=8[out1]", &["-g", "300"]);
        let mut p = Player::start(&info, 4.0, 1.0, 0.0, false).unwrap();
        // More if this computer has a lot to do.
        let soon = next(&mut p).1.max(Duration::from_millis(250)) / 2;
        let before = (0..8).map(|_| next(&mut p).0).last().unwrap();
        let stood = Instant::now();
        assert_eq!(p.rest(), Some(before));
        assert!(stood.elapsed() < soon, "stopping took {:?}", stood.elapsed());
        std::thread::sleep(Duration::from_millis(700));
        p.go(before, 0.0);
        let (after, took) = next(&mut p);
        // It has not moved on meanwhile, and nothing is missing.
        assert!((after - before - 1.0 / 30.0).abs() < 0.034, "from {before} to {after}");
        assert!(took < soon, "going on took {took:?}");
        // A little further on, without showing what is left out.
        p.rest();
        let to = p.shown + 0.3;
        p.go(to, 0.0);
        let (t, _) = next(&mut p);
        assert!(t > to - 1.0 / 30.0 && p.time() >= to, "{t} instead of {to}");
        let end = Instant::now();
        drop(p);
        assert!(end.elapsed() < soon, "ending took {:?}", end.elapsed());
    }

    /// Somebody pulls out the headphones.
    #[test]
    fn the_sound_goes_on_with_another_sound_card() {
        let dir = tools::TempDir::new().unwrap();
        let info = made(dir.path(), "v.mp4", "testsrc2=s=320x180:r=30:d=8[out0];sine=d=8[out1]", &[]);
        let mut p = Player::start(&info, 1.0, 1.0, 0.0, false).unwrap();
        if p.audio.is_none() {
            return; // there is none in this computer
        }
        let lose = |p: &Player| p.audio.as_ref().unwrap().talk.lost.store(true, Ordering::Relaxed);
        while p.time() < 1.3 {
            next(&mut p);
        }
        let before = p.time();
        lose(&p);
        assert!(!p.fit());
        let after = p.time();
        assert!(p.fit() && p.audio.is_some() && (before..before + 0.1).contains(&after), "{before} to {after}");
        let begun = Instant::now();
        while p.time() < before + 0.5 {
            next(&mut p);
            assert!(begun.elapsed().as_secs() < 5);
        }
        assert!(p.audio.is_some_and(|a| a.talk.played.load(Ordering::Relaxed) > 0));
        // One that never worked is not tried again and again.
        let mut p = Player::start(&info, 1.0, 1.0, 0.0, false).unwrap();
        lose(&p);
        p.time();
        assert!(p.audio.is_none() && !p.fit());
        next(&mut p);
    }

    #[test]
    fn a_part_of_the_sound_can_be_left_out() {
        let (tx, blocks) = sync_channel(4);
        let mut feed = Feed { blocks, now: Vec::new(), pos: 0, skip: 0, ended: false };
        let block = |from: i32| (from..from + 4).flat_map(|n| [n as f32, -n as f32]).collect::<Vec<_>>();
        tx.send(block(0)).unwrap();
        assert_eq!(feed.next(), Some((0.0, 0.0)));
        feed.skip += 6;
        // The rest of it is not there yet.
        assert_eq!((feed.next(), feed.ended), (None, false));
        tx.send(block(4)).unwrap();
        assert_eq!((feed.next(), feed.next()), (Some((7.0, -7.0)), None));
        feed.skip += 100;
        drop(tx);
        assert_eq!((feed.next(), feed.ended), (None, true));
    }

    /// The computer is not too slow only because nothing moves in the video.
    #[test]
    fn playing_from_a_long_still_part_goes_on_as_usual() {
        let dir = tools::TempDir::new().unwrap();
        let info = made(dir.path(), "v.mp4", "testsrc2=s=1280x720:r=30:d=47,select='lt(t,1)+gt(t,46)'", &["-force_key_frames", "46.02", "-preset", "medium"]);
        assert!(info.gappy);
        let mut p = Player::start(&info, 2.0, 1.0, 0.0, false).unwrap();
        let (first, one) = (p.reel.child.id(), grab(&info, 2.0).unwrap());
        next(&mut p);
        let (mut n, clock) = (0, Instant::now());
        while clock.elapsed().as_secs_f64() < 3.5 {
            let t = p.time();
            if let Some(f) = p.frame(t) {
                assert!(f.rgba == one.rgba, "another picture at {t}");
                n += 1;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(p.reel.child.id() == first && p.reel.effort == Effort::All, "{:?}", p.reel.effort);
        assert!(n > 60, "only {n} pictures");
    }

    #[test]
    fn a_minimised_window_does_not_make_the_video_worse() {
        let dir = tools::TempDir::new().unwrap();
        let info = made(dir.path(), "v.mp4", "testsrc2=s=320x180:r=30:d=30", &[]);
        let mut p = Player::start(&info, 0.0, 1.0, 0.0, false).unwrap();
        let begun = Instant::now();
        let look = |p: &mut Player, secs: f64| {
            let t = Instant::now();
            while t.elapsed().as_secs_f64() < secs {
                p.frame(begun.elapsed().as_secs_f64());
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        p.begun = Some(begun);
        look(&mut p, 1.0);
        // Nobody asks for a while.
        std::thread::sleep(Duration::from_millis(2500));
        look(&mut p, 1.0);
        assert!(p.reel.effort == Effort::All && p.reel.newest > begun.elapsed().as_secs_f64() - 0.3);
        // But a computer that is too slow gets less to do.
        p.reel.newest = 0.0;
        p.reel.pending = None;
        p.reel.due = Instant::now() - Duration::from_secs(5);
        p.looked = Instant::now();
        p.catch_up(begun.elapsed().as_secs_f64(), false);
        assert!(p.reel.effort == Effort::Less);
    }

    /// A recording of a screen where nothing moved any more, but somebody
    /// went on talking.
    #[test]
    fn sound_after_the_last_picture_does_not_start_the_video_again() {
        let dir = tools::TempDir::new().unwrap();
        let path = dir.path().join("talk.mp4");
        let ok = tools::command("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", "testsrc2=s=320x180:r=30:d=8", "-f", "lavfi", "-i", "sine=d=8"])
            .args(["-vf", "select='lt(t,0.4)+between(t,0.8,1)',format=yuv420p", "-fps_mode", "vfr", "-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac"])
            .arg(&path)
            .status()
            .unwrap();
        assert!(ok.success());
        let info = probe(&path).unwrap();
        assert!(info.uneven && (info.duration - 8.0).abs() < 0.1, "{}", info.duration);
        let mut p = Player::start(&info, 0.2, 2.0, 0.0, false).unwrap();
        let (first, begun) = (p.reel.child.id(), Instant::now());
        while p.time() < 6.0 && begun.elapsed().as_secs() < 20 {
            let t = p.time();
            p.frame(t);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(p.reel.child.id() == first && p.reel.effort == Effort::All && p.reel.over);
    }

    #[test]
    fn pictures_come_at_their_time_however_few_there_are() {
        let dir = tools::TempDir::new().unwrap();
        let path = dir.path().join("n.mp4");
        // Every picture is a little brighter, with one in two seconds that needs no other.
        let ok = tools::command("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", "color=black:s=64x64:r=30:d=7,format=gray,geq=lum='16+N'"])
            .args(["-c:v", "libx264", "-qp", "1", "-g", "60", "-keyint_min", "60", "-sc_threshold", "0", "-pix_fmt", "yuv420p"])
            .arg(&path)
            .status()
            .unwrap();
        assert!(ok.success());
        let info = probe(&path).unwrap();
        let kinds = [(Effort::All, 0.08, None), (Effort::All, 0.08, Some(CARD)), (Effort::Less, 0.08, None), (Effort::Least, 2.05, None)];
        for (effort, most, card) in kinds {
            let reel = Reel::open(&info, 2.5, effort, card).unwrap();
            let frames: Vec<Frame> = reel.frames.iter().collect();
            // Without any graphics card there are none, and `Player` goes on without it.
            if card.is_some() && frames.is_empty() {
                continue;
            }
            assert!(frames.len() > 45, "{effort:?}");
            for f in frames {
                let real = (f.rgba[(32 * 64 + 32) * 4] as f64 - 16.0) / 30.0;
                assert!(real - f.t < 0.08 && f.t - real < most, "{effort:?}: the picture of {real} at {}", f.t);
            }
        }
    }

    #[test]
    fn a_card_that_does_not_work_is_left_alone() {
        let dir = tools::TempDir::new().unwrap();
        let path = dir.path().join("n.mp4");
        let ok = tools::command("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", "testsrc2=s=320x180:r=30:d=3", "-pix_fmt", "yuv420p"])
            .arg(&path)
            .status()
            .unwrap();
        assert!(ok.success());
        let info = probe(&path).unwrap();
        assert!(!info.heavy() && VideoInfo { width: 3840, height: 2160, fps: 60.0, ..info.clone() }.heavy());
        let mut p = Player::start(&info, 0.5, 1.0, 0.0, true).unwrap();
        assert!(!p.reel.card, "a small video does not need it");
        p.reel = Reel::open(&info, 0.5, Effort::All, Some("no such card")).unwrap();
        let begun = Instant::now();
        let mut first = None;
        while first.is_none() && begun.elapsed().as_secs() < 20 {
            let t = p.time();
            first = p.frame(t).map(|f| (f.t, t));
            std::thread::sleep(Duration::from_millis(2));
        }
        let (f, t) = first.expect("a picture from the processor");
        assert!((f - t).abs() < 0.12 && !p.reel.card && LET_DOWN.load(Ordering::Relaxed) >= 2);
        LET_DOWN.store(0, Ordering::Relaxed);
    }
}
