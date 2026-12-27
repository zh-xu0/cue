//! Final renders: captions burned into the video, or a transparent overlay.
use crate::ass::Beat;
use crate::font::Font;
use crate::media::{self, rate, VideoInfo};
use crate::model::Doc;
use crate::tools::{self, TempDir};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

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
            Kind::Burned(_) => format!("{stem} with captions.{}", self.extension()),
            Kind::Overlay => format!("{stem} captions.mov"),
        })
    }
    /// About how large the captions alone become, for every point of every
    /// picture. Measured with captions on most of them.
    pub fn overlay_bytes(info: &VideoInfo) -> u64 {
        (info.width as f64 * info.height as f64 * info.duration * info.pictures() * 0.16) as u64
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
    /// The video could not be read to its end, so the rest may be missing.
    pub cut_off: Arc<AtomicBool>,
    /// When the work began that `State::Running` tells about.
    pub since: Arc<Mutex<Instant>>,
}

impl Job {
    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }
    /// Such as "43%, about 2 minutes left", or none if it is over.
    pub fn progress(&self) -> Option<String> {
        let State::Running(f) = self.state() else { return None };
        if f >= 0.995 {
            return Some("Finishing…".into());
        }
        let left = tools::time_left(f, self.since.lock().unwrap().elapsed().as_secs_f64());
        Some(format!("{:.0}%{}", (f * 100.0).floor(), left.map_or(String::new(), |l| format!(", {l}"))))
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
    let job = Job {
        state: state.clone(),
        cancel: cancel.clone(),
        output: output.to_path_buf(),
        kind,
        without_card: Arc::default(),
        cut_off: Arc::default(),
        since: Arc::new(Mutex::new(Instant::now())),
    };
    let (without_card, cut_off, since) = (job.without_card.clone(), job.cut_off.clone(), job.since.clone());
    let (doc, font, info, output) = (doc.clone(), font.clone(), info.clone(), output.to_path_buf());
    std::thread::spawn(move || {
        let progress = |f: f32| {
            *state.lock().unwrap() = State::Running(f);
            wake();
        };
        let run = |kind, progress: &dyn Fn(f32)| {
            let work = || run_and_tell(&doc, &font, &info, kind, &output, &cancel, progress, &cut_off);
            // Whatever happens, the window must hear about it.
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or_else(|_| Err("CUE made a mistake while exporting.".into()))
        };
        let mut result = run(kind, &progress);
        // A full disk is not the fault of the graphics card.
        let hopeless = |e: &String| e.starts_with(FULL) || e.starts_with(DENIED) || e.starts_with(ORIGINAL);
        let again = result.as_ref().is_err_and(|e| !hopeless(e));
        if let (true, Kind::Burned(v @ Video { card: Some(_), .. })) = (again, kind) {
            without_card.store(true, Ordering::Relaxed);
            *since.lock().unwrap() = Instant::now();
            progress(0.0);
            result = run(Kind::Burned(Video { card: None, ..v }), &progress);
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

const FULL: &str = "The drive is full.";
const DENIED: &str = "CUE is not allowed to save in that folder.";
const ORIGINAL: &str = "Choose a different file name: that is the original video.";

/// Says in plain words why ffmpeg stopped. The details come after an empty line.
fn explain(log: &str) -> String {
    let log = tools::tail(log);
    let low = log.to_lowercase();
    let has = |all: &[&str]| all.iter().any(|w| low.contains(w));
    let what = if has(&["no space left", "not enough space", "disk full"]) {
        format!("{FULL} Free some space, or save the video on another drive.")
    } else if has(&["permission denied", "access is denied", "read-only file system"]) {
        format!("{DENIED} Choose another one, such as your Videos folder.")
    } else if has(&["file name too long"]) {
        "That file name is too long. Choose a shorter one.".into()
    } else if has(&["no such file"]) {
        "The video, or the folder to save in, is not there any more.".into()
    } else {
        "The video could not be made. Try another format.".into()
    };
    format!("{what}\n\n{log}")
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
    doc: &Doc,
    font: &Font,
    info: &VideoInfo,
    kind: Kind,
    output: &Path,
    cancel: &AtomicBool,
    progress: impl Fn(f32),
) -> Result<Option<PathBuf>, String> {
    run_and_tell(doc, font, info, kind, output, cancel, progress, &AtomicBool::default())
}

/// The same. Also tells if the video could not be read to its end.
#[allow(clippy::too_many_arguments)]
fn run_and_tell(
    doc: &Doc,
    font: &Font,
    info: &VideoInfo,
    kind: Kind,
    output: &Path,
    cancel: &AtomicBool,
    progress: impl Fn(f32),
    cut_off: &AtomicBool,
) -> Result<Option<PathBuf>, String> {
    let output = tools::absolute(output);
    if same_file(&info.path, &output) {
        return Err(ORIGINAL.into());
    }
    // ffmpeg runs inside this folder, so no path needs filter escaping.
    let tmp = TempDir::new().map_err(|e| tools::no_temp(&e))?;
    let fonts = tmp.path().join("fonts");
    std::fs::create_dir(&fonts).map_err(|e| e.to_string())?;
    std::fs::write(fonts.join("caption.ttf"), font.renamed(crate::ass::FONT)).map_err(|e| e.to_string())?;
    // Some recordings have no pictures while nothing moves. A caption is only
    // seen on a picture, so there the last one has to be repeated.
    // A long one may have a single pause, which hardly changes its rate.
    let nearly = rate(&info.steady).is_some_and(|r| (r - info.fps).abs() > 1e-6);
    let look = if kind == Kind::Overlay { info.uneven } else { info.gappy || nearly };
    let pace = if look { media::pace(info, kind != Kind::Overlay, cancel) } else { None };
    if cancel.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let even = pace.as_ref().map_or(&info.steady, |p| &p.rate);
    let steps = rate(even).unwrap_or(30.0);
    // So long that a caption would come too late.
    let fill = kind != Kind::Overlay && pace.as_ref().is_some_and(|p| p.still > (2.5 / steps).max(0.09));
    let beat = match &pace {
        _ if fill || kind == Kind::Overlay => Beat::Even(steps),
        Some(p) if info.uneven || nearly => Beat::At(&p.times),
        _ if info.uneven => Beat::Unknown,
        _ => Beat::Even(info.fps),
    };
    let mut doc = doc.clone();
    if kind == Kind::Overlay && !knows_alpha_mode() {
        // Those versions count twice how much can be seen through something. The
        // box and the shadow begin stronger, so that they come out right.
        let s = &mut doc.style;
        (s.back_opacity, s.shadow_opacity) = (s.back_opacity.sqrt(), s.shadow_opacity.sqrt());
        s.back_color = s.back_color.map(|c| (c as f32 * s.back_opacity).round() as u8);
    }
    let script = crate::ass::script(&doc, font, info.width, info.height, kept_hdr(info, kind), beat);
    std::fs::write(tmp.path().join("captions.ass"), script).map_err(|e| e.to_string())?;

    let part = Part::new(&output, kind);
    let ffmpeg = || {
        let mut c = tools::command("ffmpeg");
        c.current_dir(tmp.path()).args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"]);
        c
    };
    // One ffmpeg uses only half of the processor for clear pictures, so two of
    // them make one half of a longer video each.
    let pictures = (info.duration * steps) as u64;
    if kind == Kind::Overlay && pictures > 600 && std::thread::available_parallelism().is_ok_and(|n| n.get() >= 4) {
        let half = pictures / 2;
        let halves = [Part::new(&output, kind), Part::new(&output, kind)];
        let make = |(p, from, to): (&Part, u64, Option<u64>)| {
            let mut c = ffmpeg();
            args(&mut c, info, kind, even, Pictures::Only(from, to));
            c.arg(&p.path);
            (c, info.duration / 2.0)
        };
        let work = [(&halves[0], 0, Some(half)), (&halves[1], half, None)].map(make);
        let mut done = supervise(work.into(), cancel, |f| progress(f * 0.99));
        if matches!(done, Ok(Some(_))) {
            // Put one behind the other, just as they are.
            let quoted = |p: &Part| p.path.to_string_lossy().replace('\'', "'\\''");
            let list = format!("ffconcat version 1.0\nfile '{}'\nduration {:.6}\nfile '{}'\n", quoted(&halves[0]), half as f64 / steps, quoted(&halves[1]));
            std::fs::write(tmp.path().join("halves.txt"), list).map_err(|e| e.to_string())?;
            let mut c = ffmpeg();
            c.args(["-f", "concat", "-safe", "0", "-i", "halves.txt", "-c", "copy"]).arg(&part.path);
            done = supervise(vec![(c, info.duration)], cancel, |_| progress(0.999));
        }
        match done {
            Ok(Some(_)) => return finish(&part.path, &output).map(Some),
            Ok(None) => return Ok(None),
            // Perhaps there is not enough room for the halves as well.
            Err(_) => progress(0.0),
        }
    }
    let mut c = ffmpeg();
    args(&mut c, info, kind, even, if fill { Pictures::Filled } else { Pictures::AsTheyAre });
    c.arg(&part.path);
    let Some(end) = supervise(vec![(c, info.duration)], cancel, progress)? else { return Ok(None) };
    if kind != Kind::Overlay {
        // Repeated pictures fill up what is missing.
        let seen = pace.as_ref().and_then(|p| p.times.last()).copied();
        cut_off.store(end.cut_off(info.duration, seen), Ordering::Relaxed);
    }
    finish(&part.path, &output).map(Some)
}

/// How ffmpeg ended when all went well.
#[derive(Debug, PartialEq)]
struct End {
    /// How many seconds it made.
    made: f64,
    log: String,
}

impl End {
    /// Whether the video broke off before its end. That is no error for ffmpeg:
    /// a copy that was not finished, or a drive that went away. `seen` is when
    /// the last picture of the file comes, if somebody looked.
    fn cut_off(&self, secs: f64, seen: Option<f64>) -> bool {
        let short = |t: f64| secs - t > (secs * 0.02).max(1.0);
        let said = |all: &[&str]| all.iter().any(|w| self.log.to_lowercase().contains(w));
        // A recorder that crashed also ends too early, but nothing is missing then.
        short(self.made) || said(&["partial file", "error during demuxing", "input/output error"]) || said(&["ended prematurely"]) && seen.is_some_and(short)
    }
}

/// A file that is not finished yet, beside the one it will be. It goes away
/// with this, unless it got its final name.
struct Part {
    path: PathBuf,
    _note: tools::Unfinished,
}

impl Part {
    fn new(output: &Path, kind: Kind) -> Part {
        let mut name = output.as_os_str().to_os_string();
        name.push(format!(".part.{}.{}", tools::unique(), kind.extension()));
        let path = PathBuf::from(name);
        Part { _note: tools::Unfinished::new(&path), path }
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Names like this one that are not taken: "name (2)", "name (3)".
pub fn others(output: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    let stem = output.file_stem().unwrap_or_default().to_string_lossy();
    let ext = output.extension().unwrap_or_default().to_string_lossy();
    (2..100).map(move |n| output.with_file_name(format!("{stem} ({n}).{ext}"))).filter(|p| !p.exists())
}

/// Gives the finished file its name. Windows refuses while a player has the
/// old file open, and then the new one is called "name (2)".
fn finish(part: &Path, output: &Path) -> Result<PathBuf, String> {
    let Err(e) = std::fs::rename(part, output) else { return Ok(output.to_path_buf()) };
    others(output)
        .find(|p| std::fs::rename(part, p).is_ok())
        .ok_or_else(|| format!("The video could not be saved under that name. Try another name or folder.\n\n{}: {e}", output.display()))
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
        // About three times as fast as `prores_ks`. 3 is HQ.
        (Format::ProRes, _) => return vec!["-c:v", "prores_aw", "-profile:v", "3", "-vendor", "apl0"],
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

/// Whether ffmpeg can be told that colours are multiplied already. Older ones
/// than 8.1 cannot, and need not be told.
fn knows_alpha_mode() -> bool {
    static KNOWS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *KNOWS.get_or_init(|| {
        let help = tools::command("ffmpeg").args(["-hide_banner", "-h", "filter=setparams"]).stdin(Stdio::null()).output();
        help.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains("alpha_mode"))
    })
}

/// Which pictures the finished video has.
#[derive(Clone, Copy, PartialEq)]
enum Pictures {
    AsTheyAre,
    /// Repeated, so that it has a steady rate from beginning to end.
    Filled,
    /// From one of them up to another, counted from 0. Only for the captions
    /// alone.
    Only(u64, Option<u64>),
}

/// `even` is a steady rate for this video.
fn args(c: &mut Command, info: &VideoInfo, kind: Kind, even: &str, pictures: Pictures) {
    let fill = pictures == Pictures::Filled;
    const ASS: &str = "ass=filename=captions.ass:fontsdir=fonts";
    // The labels must be on the pictures themselves. The options for them are not enough.
    const USUAL: &str = "setparams=colorspace=bt709:color_primaries=bt709:color_trc=bt709:range=tv";
    match kind {
        Kind::Burned(v) => {
            c.arg("-i").arg(&info.path).args(["-map", "0:V:0"]);
            // A track that ffmpeg cannot read would stop the whole export.
            for (n, _) in info.sounds() {
                c.args(["-map", &format!("0:a:{n}")]);
            }
            // These need an even width and height.
            let whole = "crop=trunc(iw/2)*2:trunc(ih/2)*2:0:0";
            let filled = format!("fps={even}:start_time=0,tpad=stop=-1:stop_mode=clone,trim=end={:.6}{}", info.duration, media::one_by_one(even));
            let filled = if fill { filled } else { String::new() };
            // The kind of pixels, before the captions are drawn and after.
            let (before, after) = match v.format {
                // Players need 8 bits.
                Format::H264 => (info.flatten(), "yuv420p"),
                Format::H265 if info.deep() => ("format=yuv420p10le,".into(), if v.card.is_some() { "p010le" } else { "yuv420p10le" }),
                Format::H265 => (String::new(), "yuv420p"),
                // It has no number for these colours, which are the same.
                Format::ProRes if info.old_pal => ("format=yuv422p10le,setparams=colorspace=smpte170m:color_trc=bt709,".into(), "yuv422p10le"),
                Format::ProRes if info.hdr.is_some() => ("format=yuv422p10le,".into(), "yuv422p10le"),
                // Nor for most brightness curves. Nobody can read the file then.
                Format::ProRes => ("format=yuv422p10le,setparams=color_trc=bt709,".into(), "yuv422p10le"),
            };
            // Recordings of a screen may be stored as red, green and blue.
            let before = if info.is_rgb() {
                format!(
                    "scale=out_color_matrix=bt709:out_range=tv,format={},{USUAL},",
                    if v.format == Format::ProRes || info.deep() && v.format == Format::H265 { "yuv422p10le" } else { "yuv420p" }
                )
            } else {
                before
            };
            c.arg("-vf").arg(format!("{filled}{}{before}{ASS},{whole},format={after}", info.prepare()));
            c.args(encoder(v, info.deep()));
            if v.format == Format::ProRes {
                c.args(["-c:a", "pcm_s24le"]);
            } else if info.sounds().all(|(_, t)| matches!(t, "aac" | "mp3" | "ac3" | "alac")) {
                c.args(["-c:a", "copy"]);
            } else {
                c.args(["-c:a", "aac", "-b:a", "320k"]);
            }
            c.args(["-fps_mode", "passthrough"]);
            if v.format != Format::ProRes {
                // Begins at once on the web. It takes a while for large files,
                // and an editor does not need it.
                c.args(["-movflags", "+faststart"]);
            }
            // Where a phone filmed it is nobody's business.
            for place in ["location", "location-eng", "com.apple.quicktime.location.ISO6709"] {
                c.args(["-metadata", &format!("{place}=")]);
            }
            if info.uneven && !fill {
                // Otherwise ffmpeg moves every picture to an even pace, and
                // some get the same time.
                c.args(["-enc_time_base", "1/90000"]);
            }
        }
        Kind::Overlay => {
            let src = format!("color=c=black@0:s={}x{}:r={}:d={:.6},format=gbrap", info.width, info.height, even, info.duration);
            // Not in `src`: ffmpeg would make its times begin at 0 again.
            let part = match pictures {
                Pictures::Only(from, to) => format!("trim=start_frame={from}{},", to.map_or(String::new(), |to| format!(":end_frame={to}"))),
                _ => String::new(),
            };
            let multiplied = if knows_alpha_mode() { "setparams=alpha_mode=premultiplied," } else { "" };
            // Blending onto clear black gives premultiplied colour; editors expect
            // straight alpha in ProRes 4444, otherwise edges go dark.
            let vf = format!(
                "{part}{ASS}:alpha=1,{multiplied}unpremultiply=inplace=1,\
                 scale=out_color_matrix=bt709:out_range=tv,format=yuva444p10le,{USUAL},setpts=PTS-STARTPTS"
            );
            // With the rate again, or FFmpeg 7 forgets how long the last picture is.
            c.args(["-f", "lavfi", "-i", &src, "-vf", &vf, "-r", even]);
            // 4 is 4444, which has transparency.
            c.args(["-c:v", "prores_aw", "-profile:v", "4", "-vendor", "apl0"]);
            // Without these, editors have to guess the colours.
            c.args(["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv"]);
        }
    }
}

/// Runs these at the same time, each with how many seconds of video it makes.
/// Returns how the last one ended, or none if they were cancelled.
fn supervise(work: Vec<(Command, f64)>, cancel: &AtomicBool, progress: impl Fn(f32)) -> Result<Option<End>, String> {
    struct Helper {
        child: std::process::Child,
        errors: Option<std::thread::JoinHandle<String>>,
        reader: Option<std::thread::JoinHandle<()>>,
        /// How far it is, in millionths of a second.
        at: Arc<AtomicU64>,
    }
    impl Drop for Helper {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
    let total: f64 = work.iter().map(|w| w.1).sum::<f64>().max(0.01);
    let mut helpers = Vec::new();
    for (mut c, _) in work {
        c.args(["-progress", "pipe:1", "-nostats"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        tools::bind(&mut c);
        let mut child = c.spawn().map_err(|e| tools::no_start("ffmpeg", &e))?;
        tools::tie(&child);
        let (mut stderr, stdout) = (child.stderr.take().unwrap(), child.stdout.take().unwrap());
        let errors = std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = stderr.read_to_end(&mut b);
            String::from_utf8_lossy(&b).into_owned()
        });
        let at = Arc::new(AtomicU64::new(0));
        let now = at.clone();
        let reader = std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Some(us) = line.strip_prefix("out_time_us=").and_then(|v| v.parse::<i64>().ok()) {
                    now.fetch_max(us.max(0) as u64, Ordering::Relaxed);
                }
            }
        });
        helpers.push(Helper { child, errors: Some(errors), reader: Some(reader), at });
    }
    // ffmpeg says nothing for a while when it ends a large file. So look at it
    // now and then, and do not wait for its next line.
    let mut told = -1.0;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let mut busy = false;
        for h in &mut helpers {
            match h.child.try_wait().map_err(|e| e.to_string())? {
                None => busy = true,
                Some(s) if s.success() => {}
                Some(_) => return Err(explain(&h.errors.take().and_then(|e| e.join().ok()).unwrap_or_default())),
            }
        }
        if !busy {
            let Some(h) = helpers.last_mut() else { return Ok(None) };
            let _ = h.reader.take().map(|r| r.join());
            let log = h.errors.take().and_then(|e| e.join().ok()).unwrap_or_default();
            return Ok(Some(End { made: h.at.load(Ordering::Relaxed) as f64 / 1e6, log }));
        }
        let done: f64 = helpers.iter().map(|h| h.at.load(Ordering::Relaxed) as f64 / 1e6).sum();
        // When the sound is finished, ffmpeg goes back to where the pictures are.
        let done = ((done / total).clamp(0.0, 1.0) as f32).max(told);
        if done != told {
            told = done;
            progress(done);
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn the_percentage_never_goes_back() {
        let mut c = Command::new("sh");
        c.args(["-c", "for t in 2 5 4 6; do echo out_time_us=${t}000000; sleep 0.2; done"]);
        let seen = std::cell::RefCell::new(Vec::new());
        let end = supervise(vec![(c, 10.0)], &AtomicBool::new(false), |f| seen.borrow_mut().push(f));
        assert_eq!(end, Ok(Some(End { made: 6.0, log: String::new() })));
        let seen = seen.into_inner();
        assert!(seen.is_sorted() && seen.contains(&0.5) && seen.last() == Some(&0.6), "{seen:?}");
    }

    #[test]
    fn the_chosen_quality_reaches_ffmpeg() {
        let after = |a: &[&'static str], key: &str| a.iter().position(|x| *x == key).map(|i| a[i + 1]);
        let ask = |format, small| encoder(Video { format, small, card: None }, false);
        for (format, best, small) in [(Format::H264, "16", "22"), (Format::H265, "18", "24")] {
            assert_eq!(after(&ask(format, false), "-crf"), Some(best), "{format:?} best quality");
            assert_eq!(after(&ask(format, true), "-crf"), Some(small), "{format:?} smaller file");
        }
        // Without this tag, Apple devices do not play H.265.
        assert_eq!(after(&ask(Format::H265, false), "-tag:v"), Some("hvc1"));
    }
}
