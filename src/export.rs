//! Final renders: captions burned into the video, or a transparent overlay.
use crate::font::Font;
use crate::media::VideoInfo;
use crate::model::Doc;
use crate::tools::{self, TempDir};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Default, PartialEq, Debug, Serialize, Deserialize)]
pub enum Format {
    /// MP4 that plays everywhere, in ordinary 8-bit colour.
    #[default]
    H264,
    /// MP4 that can be smaller, and keeps 10-bit and HDR colour.
    H265,
    /// Large MOV for more editing: ProRes 422 HQ.
    ProRes,
}

/// Graphics cards that can make the video instead of the processor.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub enum Card {
    Nvidia,
    Amd,
}

impl Card {
    pub fn name(self) -> &'static str {
        match self {
            Card::Nvidia => "NVIDIA",
            Card::Amd => "AMD",
        }
    }

    /// The card of this computer that can make such a video, found by trying.
    pub fn find(format: Format) -> Option<Card> {
        [Card::Nvidia, Card::Amd].into_iter().find(|&card| {
            let deep = format == Format::H265;
            tools::command("ffmpeg")
                .args(["-v", "quiet", "-nostdin", "-f", "lavfi", "-i", "color=s=640x360:d=0.2"])
                .args(["-pix_fmt", if deep { "p010le" } else { "yuv420p" }])
                .args(encoder(Video { format, small: false, card: Some(card) }, deep))
                .args(["-f", "null", "-"])
                .stdin(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        })
    }
}

/// How to make a finished video.
#[derive(Clone, Copy, Default, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Video {
    pub format: Format,
    /// Gives up a little quality for a smaller file. Not for ProRes.
    pub small: bool,
    /// The graphics card to use, or none for the processor. Not for ProRes.
    pub card: Option<Card>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// Finished video with the captions burned in.
    Burned(Video),
    /// Captions only, ProRes 4444 with transparency.
    Overlay,
}

impl Kind {
    pub fn suggested_path(self, video: &Path) -> PathBuf {
        let stem = video.file_stem().unwrap_or_default().to_string_lossy();
        video.with_file_name(match self {
            Kind::Burned(_) => format!("{stem} subtitled.{}", self.extension()),
            Kind::Overlay => format!("{stem} captions.mov"),
        })
    }
    pub fn extension(self) -> &'static str {
        match self {
            Kind::Burned(Video { format: Format::H264 | Format::H265, .. }) => "mp4",
            _ => "mov",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Running(f32),
    /// Finished, and where the file is.
    Done(PathBuf),
    Cancelled,
    Failed(String),
}

pub struct Job {
    pub state: Arc<Mutex<State>>,
    pub cancel: Arc<AtomicBool>,
    pub output: PathBuf,
    pub kind: Kind,
    /// The graphics card could not do it, so the processor does.
    pub without_card: Arc<AtomicBool>,
}

impl Job {
    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub fn start(doc: &Doc, font: &Font, info: &VideoInfo, kind: Kind, output: &Path, wake: impl Fn() + Send + 'static) -> Job {
    let state = Arc::new(Mutex::new(State::Running(0.0)));
    let cancel = Arc::new(AtomicBool::new(false));
    let job = Job { state: state.clone(), cancel: cancel.clone(), output: output.to_path_buf(), kind, without_card: Arc::default() };
    let without_card = job.without_card.clone();
    let (doc, font, info, output) = (doc.clone(), font.clone(), info.clone(), output.to_path_buf());
    std::thread::spawn(move || {
        let progress = |f: f32| {
            *state.lock().unwrap() = State::Running(f);
            wake();
        };
        let mut result = run(&doc, &font, &info, kind, &output, &cancel, &progress);
        if let (Err(_), Kind::Burned(v @ Video { card: Some(_), .. })) = (&result, kind) {
            without_card.store(true, Ordering::Relaxed);
            progress(0.0);
            result = run(&doc, &font, &info, Kind::Burned(Video { card: None, ..v }), &output, &cancel, &progress);
        }
        let end = match result {
            Ok(Some(p)) => State::Done(p),
            Ok(None) => State::Cancelled,
            Err(e) => State::Failed(e),
        };
        *state.lock().unwrap() = end;
        wake();
    });
    job
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

/// Returns where the file is, or none if cancelled. It appears only once it is
/// complete, under another name if the chosen one is in use.
pub fn run(
    doc: &Doc, font: &Font, info: &VideoInfo, kind: Kind, output: &Path,
    cancel: &AtomicBool, progress: impl Fn(f32),
) -> Result<Option<PathBuf>, String> {
    let output = tools::absolute(output);
    if same_file(&info.path, &output) {
        return Err("Pick a different file name: that is the original video.".into());
    }
    // ffmpeg runs inside this folder, so no path needs filter escaping.
    let tmp = TempDir::new().map_err(|e| format!("Could not create a temporary folder: {e}"))?;
    let fonts = tmp.path().join("fonts");
    std::fs::create_dir(&fonts).map_err(|e| e.to_string())?;
    std::fs::write(fonts.join("caption.ttf"), &*font.data).map_err(|e| e.to_string())?;
    let script = crate::ass::script(doc, font, info.width, info.height, kept_hdr(info, kind));
    std::fs::write(tmp.path().join("captions.ass"), script).map_err(|e| e.to_string())?;

    let mut part = output.as_os_str().to_os_string();
    part.push(format!(".part.{}", kind.extension()));
    let part = PathBuf::from(part);

    let mut c = tools::command("ffmpeg");
    c.current_dir(tmp.path()).args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"]);
    args(&mut c, info, kind);
    c.args(["-progress", "pipe:1", "-nostats"]).arg(&part);
    let result = match supervise(c, info.duration, cancel, progress) {
        Ok(true) => finish(&part, &output).map(Some),
        Ok(false) => Ok(None),
        Err(e) => Err(e),
    };
    if !matches!(result, Ok(Some(_))) {
        let _ = std::fs::remove_file(&part);
    }
    result
}

/// Gives the finished file its name. Windows refuses while a player has the
/// old file open, and then the new one is called "name (2)".
fn finish(part: &Path, output: &Path) -> Result<PathBuf, String> {
    let Err(e) = std::fs::rename(part, output) else { return Ok(output.to_path_buf()) };
    let stem = output.file_stem().unwrap_or_default().to_string_lossy();
    let ext = output.extension().unwrap_or_default().to_string_lossy();
    (2..100)
        .map(|n| output.with_file_name(format!("{stem} ({n}).{ext}")))
        .filter(|p| !p.exists())
        .find(|p| std::fs::rename(part, p).is_ok())
        .ok_or_else(|| format!("Could not save {}: {e}", output.display()))
}

/// The brightness curve of the finished video, if it is still HDR.
fn kept_hdr(info: &VideoInfo, kind: Kind) -> Option<&'static str> {
    match kind {
        Kind::Burned(Video { format: Format::H265 | Format::ProRes, .. }) => info.hdr,
        _ => None,
    }
}

/// ffmpeg's options for the picture. `deep` is for 10-bit video.
fn encoder(v: Video, deep: bool) -> Vec<&'static str> {
    let level = |best: &'static str, small: &'static str| if v.small { small } else { best };
    let mut a = match (v.format, v.card) {
        (Format::ProRes, _) => return vec!["-c:v", "prores_ks", "-profile:v", "hq", "-vendor", "apl0"],
        (Format::H264, None) => vec!["-c:v", "libx264", "-preset", "medium", "-crf", level("16", "22")],
        (Format::H265, None) => {
            vec!["-c:v", "libx265", "-preset", "medium", "-x265-params", "log-level=error", "-crf", level("18", "24")]
        }
        (f, Some(Card::Nvidia)) => {
            let codec = if f == Format::H264 { "h264_nvenc" } else { "hevc_nvenc" };
            vec!["-c:v", codec, "-preset", "p5", "-rc", "vbr", "-b:v", "0", "-cq", level("21", "29")]
        }
        (f, Some(Card::Amd)) => {
            // Fixed quality is the one mode that every AMD card has.
            let codec = if f == Format::H264 { "h264_amf" } else { "hevc_amf" };
            let mut a = vec!["-c:v", codec, "-quality", "quality", "-rc", "cqp"];
            a.extend(["-qp_i", level("18", "25"), "-qp_p", level("20", "27")]);
            if f == Format::H264 {
                a.extend(["-qp_b", level("22", "29")]);
            } else if deep {
                a.extend(["-profile:v", "main10"]);
            }
            a
        }
    };
    if v.format == Format::H265 {
        // Apple devices only play it under this name.
        a.extend(["-tag:v", "hvc1"]);
    }
    a
}

fn args(c: &mut Command, info: &VideoInfo, kind: Kind) {
    const ASS: &str = "ass=filename=captions.ass:fontsdir=fonts";
    match kind {
        Kind::Burned(v) => {
            c.arg("-i").arg(&info.path).args(["-map", "0:v:0", "-map", "0:a?"]);
            // These need an even width and height.
            let even = "crop=trunc(iw/2)*2:trunc(ih/2)*2:0:0";
            // The kind of pixels, before the captions are drawn and after.
            let (before, after) = match v.format {
                // Players need 8 bits.
                Format::H264 => (info.flatten(), "yuv420p"),
                Format::H265 if info.deep() => ("format=yuv420p10le,".into(), if v.card.is_some() { "p010le" } else { "yuv420p10le" }),
                Format::H265 => (String::new(), "yuv420p"),
                Format::ProRes => ("format=yuv422p10le,".into(), "yuv422p10le"),
            };
            c.arg("-vf").arg(format!("{before}{ASS},{even},format={after}"));
            c.args(encoder(v, info.deep()));
            if v.format == Format::ProRes {
                c.args(["-c:a", "pcm_s24le"]);
            } else if matches!(info.audio_codec.as_deref(), Some("aac" | "mp3" | "ac3" | "alac")) {
                c.args(["-c:a", "copy"]);
            } else {
                c.args(["-c:a", "aac", "-b:a", "320k"]);
            }
            c.args(["-fps_mode", "passthrough", "-movflags", "+faststart"]);
        }
        Kind::Overlay => {
            let src = format!(
                "color=c=black@0:s={}x{}:r={}:d={:.6},format=gbrap",
                info.width, info.height, info.fps_text, info.duration
            );
            // Blending onto clear black gives premultiplied colour; editors expect
            // straight alpha in ProRes 4444, otherwise edges go dark.
            let vf = format!("{ASS}:alpha=1,setparams=alpha_mode=premultiplied,unpremultiply=inplace=1,format=yuva444p10le");
            c.args(["-f", "lavfi", "-i", &src, "-vf", &vf]);
            c.args(["-c:v", "prores_ks", "-profile:v", "4444", "-vendor", "apl0", "-alpha_bits", "16"]);
        }
    }
}

fn supervise(mut c: Command, duration: f64, cancel: &AtomicBool, progress: impl Fn(f32)) -> Result<bool, String> {
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = c.spawn().map_err(|e| format!("Could not start ffmpeg: {e}"))?;
    tools::tie(&child);
    let mut stderr = child.stderr.take().unwrap();
    let errors = std::thread::spawn(move || {
        let mut b = Vec::new();
        let _ = stderr.read_to_end(&mut b);
        String::from_utf8_lossy(&b).into_owned()
    });
    // ffmpeg reports about twice a second, so cancelling is prompt.
    for line in BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok) {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            break;
        }
        if let Some(us) = line.strip_prefix("out_time_us=").and_then(|v| v.parse::<f64>().ok()) {
            progress((us / 1e6 / duration.max(0.01)).clamp(0.0, 1.0) as f32);
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let log = errors.join().unwrap_or_default();
    if cancel.load(Ordering::Relaxed) {
        return Ok(false);
    }
    if status.success() {
        Ok(true)
    } else {
        Err(format!("ffmpeg could not finish the export.\n{}", tools::tail(&log)))
    }
}
