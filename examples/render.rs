//! Captions a video without the window: `render VIDEO TRANSCRIPT OUTPUT.mp4|.mov`
use cue::{export, font::Font, media, model, transcript};
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let [_, video, script, out] = &a[..] else { panic!("usage: render VIDEO TRANSCRIPT OUTPUT") };
    let info = media::probe(Path::new(video)).unwrap();
    let mut doc = model::Doc { style: model::Style::for_frame(info.width, info.height), ..Default::default() };
    let parsed = transcript::parse(&std::fs::read_to_string(script).unwrap());
    parsed.warnings.iter().for_each(|w| eprintln!("{w}"));
    transcript::apply(&parsed, &mut doc);
    let kind = if out.ends_with(".mov") { export::Kind::Overlay } else { export::Kind::Burned(Default::default()) };
    let (font, note) = Font::resolve(None);
    note.iter().for_each(|n| eprintln!("{n}"));
    export::run(&doc, &font, &info, kind, Path::new(out), &Default::default(), |_| {}).unwrap();
}
