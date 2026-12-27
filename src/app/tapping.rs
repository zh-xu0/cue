use super::*;

impl App {
    pub fn start_tap(&mut self, all: bool) {
        self.finish_edit();
        self.tap_who = self.tap_who.filter(|w| *w < self.doc.speakers.len());
        // Doing them all again continues from the selected caption.
        let from = self.selected.filter(|_| all);
        let tap = Tap::new(&self.doc, all, self.tap_who, from);
        let Some(first) = tap.current() else {
            self.say("Every caption already has a time.");
            return;
        };
        // Begin just before where the previous caption ends. When only one
        // person is tapped, that caption may be one they talk over.
        let i = self.doc.captions.iter().position(|c| c.id == first).unwrap_or(0);
        let before = self.doc.captions[..i].iter().rev().find_map(|c| c.span());
        let from = before.map_or(0.0, |(a, b)| if self.tap_who.is_some() { a } else { b });
        self.tap = Some(tap);
        self.select_only(Some(first));
        self.reveal = true;
        self.dialog = None;
        self.stop();
        self.t = (from - 1.0).max(0.0);
        self.seek(self.t);
        self.message_at = None;
        self.holding = false;
    }

    pub fn end_tap(&mut self) {
        if let Some(t) = self.tap.take() {
            self.stop();
            // All of it is one step to undo.
            self.finish_edit();
            self.say(format!("{} of {} timed.", t.timed(), tools::count(t.queue.len(), "caption")));
        }
    }

    /// The model that hears the chosen language best.
    pub fn speech_model(&self) -> Model {
        if Model::nano_hears(self.language) {
            Model::Nano
        } else {
            self.whisper_model
        }
    }

    pub fn start_listening(&mut self, writing: bool) {
        self.stop();
        self.writing = writing;
        let task = if writing { Task::Write } else { Task::Time { doc: self.doc.clone(), all: self.retime_all } };
        if let Some(info) = &self.info {
            let ctx = self.ctx.clone();
            self.listener = Some(timing::listen(info, self.speech_model(), self.language, task, move || ctx.request_repaint()));
            self.dialog = Some(Dialog::Timing);
        }
    }

    pub(super) fn after_writing_stopped(&mut self) {
        if std::mem::take(&mut self.writing) {
            self.dialog = Some(Dialog::Transcript);
        }
    }

    /// Makes captions from what was heard. Everything starts with the first
    /// person, because CUE cannot tell voices apart.
    pub fn write_captions(&mut self, words: &[timing::Word], language: &str) {
        let phrases = timing::phrases(words, self.settings.short_lines);
        if phrases.is_empty() {
            self.fail("No speech was heard in this video.");
            return self.after_writing_stopped();
        }
        if self.doc.speakers.is_empty() {
            self.doc.speaker_index("Person 1");
        }
        let max = self.duration();
        self.group.clear();
        self.tap_who = None;
        self.doc.captions = phrases
            .into_iter()
            .map(|(text, start, end)| (text, start.min((max - 0.1).max(0.0)), end))
            .enumerate()
            .map(|(i, (text, start, end))| Caption {
                id: i as u64 + 1,
                speaker: 0,
                text,
                start: Some(start),
                end: Some(end.min(max).max(start + 0.05)),
                pos: None,
                scale: None,
                check: false,
                effects: Vec::new(),
            })
            .collect();
        self.select_only(Some(1));
        self.reveal = true;
        let name = timing::LANGUAGES.iter().find(|l| l.0 == language).map_or(language, |l| l.1);
        self.say(format!("{} written. Language: {name}.", tools::count(self.doc.captions.len(), "caption")));
        self.dialog = Some(Dialog::Colours);
    }
}
