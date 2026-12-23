//! Times a transcript with Whisper: `autotime VIDEO TRANSCRIPT`
//! Without a transcript, writes one from the sound instead.
//! Uses CUE's own copy of the speech model, and downloads it if needed.
use cue::timing::{self, Status, Task};
use cue::{media, model, transcript};
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let info = media::probe(Path::new(a.first().expect("usage: autotime VIDEO [TRANSCRIPT]"))).unwrap();
    let task = match a.get(1) {
        None => Task::Write,
        Some(script) => {
            let mut doc = model::Doc::default();
            transcript::apply(&transcript::parse(&std::fs::read_to_string(script).unwrap()), &mut doc);
            Task::Time { doc, all: true }
        }
    };
    let l = timing::listen(&info, timing::Model::Small, "auto", task, || ());
    loop {
        std::thread::sleep(std::time::Duration::from_millis(200));
        let status = l.status.lock().unwrap().clone();
        match status {
            Status::Working(_) | Status::Downloading(_) => {}
            Status::Heard(words, language) => {
                println!("language: {language}");
                for (text, a, b) in timing::phrases(&words) {
                    println!("[{a:.2} - {b:.2}] {text}");
                }
                return;
            }
            Status::Timed(doc, o) => {
                println!("{o:?}");
                for c in &doc.captions {
                    println!("{:?} {}", c.span(), c.text);
                }
                return;
            }
            other => panic!("{other:?}"),
        }
    }
}
