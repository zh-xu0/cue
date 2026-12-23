//! Times a transcript with Whisper: `autotime VIDEO ggml-small.bin TRANSCRIPT`
//! With `-` as the transcript, writes one from the sound instead.
use cue::{media, model, timing, transcript};
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let [_, video, model, script] = &a[..] else { panic!("usage: autotime VIDEO MODEL TRANSCRIPT") };
    let info = media::probe(Path::new(video)).unwrap();
    let (words, language) =
        timing::transcribe(&info.path, Path::new(model), timing::Model::Small, "auto", info.duration, &Default::default(), |s, _| eprintln!("{s}"))
            .unwrap();
    println!("language: {language}");
    if script == "-" {
        for (text, a, b) in timing::phrases(&words) {
            println!("[{a:.2} - {b:.2}] {text}");
        }
        return;
    }
    println!("heard: {}", words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" "));
    let mut doc = model::Doc::default();
    transcript::apply(&transcript::parse(&std::fs::read_to_string(script).unwrap()), &mut doc);
    let o = timing::align(&mut doc, &words, true);
    println!("{o:?}");
    for c in &doc.captions {
        println!("{:?} {}", c.span(), c.text);
    }
}
