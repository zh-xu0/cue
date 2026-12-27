//! Finding out when lines are spoken: tapping along, or listening.
mod align;
mod hear;
mod model;
mod phrases;
mod tap;

pub use align::{align, Outcome};
pub use model::Model;
pub use phrases::phrases;
pub use tap::{Tap, REACTION};

use crate::download::Download;
use crate::media::VideoInfo;
use crate::model::{Caption, Doc};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    /// Written straight after the previous word, as in Chinese or Thai.
    pub joined: bool,
    pub start: f64,
    pub end: f64,
}

#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)] // there is only ever one of these
pub enum Status {
    Working(String),
    Downloading(Download),
    /// The words, and the language they are in.
    Heard(Vec<Word>, String),
    /// The project with its captions timed.
    Timed(Doc, Outcome),
    Cancelled,
    Failed(String),
}

pub struct Listener {
    pub status: Arc<Mutex<Status>>,
    pub cancel: Arc<AtomicBool>,
}

impl Listener {
    pub fn working(&self) -> bool {
        matches!(*self.status.lock().unwrap(), Status::Working(_) | Status::Downloading(_))
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// What to do with the words once they are heard.
#[allow(clippy::large_enum_variant)] // there is only ever one of these
pub enum Task {
    /// Write new captions from them.
    Write,
    /// Time these captions; every one of them, or only those without a time.
    Time { doc: Doc, all: bool },
}

pub fn listen(info: &VideoInfo, model: Model, language: &'static str, task: Task, wake: impl Fn() + Send + Sync + 'static) -> Listener {
    let status = Arc::new(Mutex::new(Status::Working("Starting".into())));
    let cancel = Arc::new(AtomicBool::new(false));
    let l = Listener { status: status.clone(), cancel: cancel.clone() };
    let info = info.clone();
    std::thread::spawn(move || {
        let set = |s: Status| {
            *status.lock().unwrap() = s;
            wake();
        };
        let say = |s: &str| set(Status::Working(s.into()));
        let work = || {
            // Better to find out now than after a long download.
            hear::check(model.program(), &cancel)?;
            if !model.ready() {
                say("Connecting to download the speech model");
                model.fetch(&cancel, |d| set(Status::Downloading(d)))?;
            }
            let (words, language) = hear::transcribe(&info.path, info.sound, model, language, info.duration, &cancel, say)?;
            Ok(match task {
                Task::Write => Status::Heard(words, language),
                Task::Time { mut doc, all } => {
                    say("Matching the words to your captions");
                    let outcome = align(&mut doc, &words, all);
                    Status::Timed(doc, outcome)
                }
            })
        };
        // Whatever happens, the window must hear about it.
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or_else(|_| Err("CUE made a mistake while listening.".into()));
        set(match r {
            _ if cancel.load(Ordering::Relaxed) => Status::Cancelled,
            Ok(s) => s,
            Err(e) => Status::Failed(e),
        });
    });
    l
}

/// Languages offered in the app, with Whisper's codes.
pub const LANGUAGES: &[(&str, &str)] = &[
    ("auto", "Detect language"),
    ("en", "English"),
    ("ar", "Arabic"),
    ("zh", "Chinese"),
    ("nl", "Dutch"),
    ("tl", "Filipino"),
    ("fr", "French"),
    ("de", "German"),
    ("hi", "Hindi"),
    ("id", "Indonesian"),
    ("it", "Italian"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("ms", "Malay"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("ru", "Russian"),
    ("es", "Spanish"),
    ("th", "Thai"),
    ("tr", "Turkish"),
    ("uk", "Ukrainian"),
    ("vi", "Vietnamese"),
];

/// Letters from scripts that do not put spaces between words.
pub fn spaceless(c: char) -> bool {
    matches!(c as u32, 0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0x3040..=0x30FF | 0x3400..=0x9FFF | 0x20000..=0x3FFFF)
}
/// Vowel signs and tone marks that belong to the letter before them.
pub fn attached(c: char) -> bool {
    matches!(c as u32, 0x0E31 | 0x0E33..=0x0E3A | 0x0E47..=0x0E4E | 0x0EB1 | 0x0EB3..=0x0EBC | 0x0EC8..=0x0ECE | 0x102B..=0x103E | 0x17B4..=0x17D3)
}

/// Overlaps shorter than this come from reaction times, not from people who
/// talk over themselves.
const SLIP: f64 = 0.3;

/// Ends the same person's caption before this one where this one begins, if
/// they overlap a little. Otherwise this one would jump up a line. Returns the
/// other one and the end it had.
fn make_room(doc: &mut Doc, i: usize) -> Option<(u64, f64)> {
    let (who, start) = (doc.captions[i].speaker, doc.captions[i].span()?.0);
    let others = doc.captions.iter_mut().enumerate().filter(|(k, c)| *k != i && c.speaker == who).map(|x| x.1);
    let late = |c: &&mut Caption| c.span().is_some_and(|(a, b)| a + 0.05 < start && start < b && b - start < SLIP);
    let c = others.filter(late).max_by(|a, b| a.start.partial_cmp(&b.start).unwrap())?;
    Some((c.id, c.end.replace(start)?))
}

#[cfg(test)]
mod testing {
    use super::*;
    use crate::transcript;

    pub fn doc(s: &str) -> Doc {
        let mut d = Doc::default();
        transcript::apply(&transcript::parse(s), &mut d);
        d
    }
    pub fn heard(s: &str) -> Vec<Word> {
        s.split_whitespace().enumerate().map(|(i, w)| Word { text: w.into(), joined: false, start: i as f64 * 0.5, end: i as f64 * 0.5 + 0.4 }).collect()
    }
}
