use super::*;

impl App {
    /// Gives the chosen captions to a person.
    pub fn give(&mut self, speaker: usize) {
        let all = self.chosen();
        for c in self.doc.captions.iter_mut().filter(|c| all.contains(&c.id)) {
            c.speaker = speaker;
        }
    }

    /// Gives the selected caption to a person and moves on to the next one.
    pub fn assign(&mut self, speaker: usize) {
        let Some(id) = self.needed() else { return };
        let Some(i) = self.doc.captions.iter().position(|c| c.id == id) else { return };
        if speaker >= self.doc.speakers.len() {
            return self.say(format!("There is no person number {} yet. You can add people in the tab \"People\".", speaker + 1));
        }
        // While the video plays, the selection moves on by itself.
        let playing = self.player.is_some() && self.once.is_none() && self.looping.is_none();
        self.give(speaker);
        if self.chosen().len() > 1 || playing {
            return;
        }
        if let Some(next) = self.doc.captions.get(i + 1).map(|c| c.id) {
            let again = self.looping.is_some();
            self.select(next, true);
            self.reveal = true;
            if !again && self.info.as_ref().is_some_and(|i| i.audio_codec.is_some()) {
                self.play_once(next);
            }
        } else {
            if self.once.is_some() {
                self.stop();
            }
            self.say("That was the last caption.");
        }
    }

    /// The window about people is done: on to the times, or to the captions.
    pub fn people_done(&mut self) {
        let wrote = std::mem::take(&mut self.writing);
        self.remember_people();
        self.dialog = None;
        if self.info.is_none() {
            return;
        }
        if self.doc.untimed() > 0 {
            self.dialog = Some(Dialog::Timing);
            return;
        }
        let Some(id) = self.doc.captions.iter().find(|c| c.span().is_some()).map(|c| c.id) else { return };
        self.select_only(Some(id));
        self.select(id, true);
        self.reveal = true;
        if wrote && self.doc.speakers.len() > 1 {
            // This is how all of them get their person in one go.
            self.say("Who says this? Press their number. Faster: Space, then numbers while they talk.");
            if self.info.as_ref().is_some_and(|i| i.audio_codec.is_some()) {
                self.play_once(id);
            }
        }
    }

    /// Finishes the name that was being typed, once its box is left.
    pub fn finish_naming(&mut self) {
        let left = |n: &Naming| !self.ctx.memory(|m| m.has_focus(ui::panels::name_box(n.who, n.wide)));
        // While the mouse is down no row may move, or it would let go over another.
        if self.ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        if self.naming.as_ref().is_some_and(left) {
            let n = self.naming.take().unwrap();
            self.finish_name(n);
        }
    }

    pub fn finish_name(&mut self, n: Naming) {
        let i = n.who;
        if i >= self.doc.speakers.len() {
            return;
        }
        if self.doc.speakers[i].name.trim().is_empty() {
            self.doc.speakers[i].name = n.old.clone();
        }
        if self.doc.speakers[i].name != n.old && !self.renamed(i) {
            // A friend from an earlier video gets their colour back, unless
            // somebody here has it.
            let c = self.settings.colour_of(&self.doc.speakers[i].name);
            if let Some(c) = c.filter(|c| self.doc.speakers.iter().all(|s| s.color != *c)) {
                self.doc.speakers[i].color = c;
            }
        }
    }

    /// Gives a person their new name. If somebody already has it, the two
    /// become one. Returns true if they did.
    pub fn renamed(&mut self, k: usize) -> bool {
        let key = |s: &str| s.trim().to_lowercase();
        let name = key(&self.doc.speakers[k].name);
        let other = self.doc.speakers.iter().enumerate().position(|(i, s)| i != k && key(&s.name) == name);
        let Some(other) = other.filter(|_| !name.is_empty()) else { return false };
        for c in self.doc.captions.iter_mut().filter(|c| c.speaker == k) {
            c.speaker = other;
        }
        let name = self.doc.speakers[other].name.clone();
        self.remove_speaker(k);
        self.say(format!("Both are now one person: {name}."));
        true
    }

    /// Adds a person under a name that is not taken yet, and returns where.
    pub fn add_person(&mut self) -> usize {
        let taken = |n: &String| self.doc.speakers.iter().any(|s| s.name.trim().to_lowercase() == n.to_lowercase());
        let name = (1..).map(|n| format!("Person {n}")).find(|n| !taken(n)).unwrap();
        self.doc.speaker_index(&name)
    }

    /// Friends from earlier videos who are not in this one.
    pub fn absent_friends(&self) -> Vec<settings::Friend> {
        let here = |f: &settings::Friend| self.doc.speakers.iter().any(|s| s.name.trim().to_lowercase() == f.name.to_lowercase());
        self.settings.friends.iter().filter(|f| !here(f)).take(6).cloned().collect()
    }

    /// Adds a friend, in place of the first person who has no real name yet.
    pub fn add_friend(&mut self, f: &settings::Friend) {
        let i = match self.doc.speakers.iter().position(|s| settings::made_up(&s.name)) {
            Some(i) => i,
            None => self.doc.speaker_index(&f.name),
        };
        self.doc.speakers[i].name = f.name.clone();
        // Two people never get the same colour.
        if self.doc.speakers.iter().all(|s| s.color != f.color) {
            self.doc.speakers[i].color = f.color;
        }
    }

    /// Deletes the name and colour of a friend from an earlier video.
    pub fn forget_friend(&mut self, name: &str) {
        self.settings.friends.retain(|f| f.name != name);
        self.keep_settings();
        self.say(format!("CUE forgot {name}."));
    }

    /// Removes a person who has no captions.
    pub fn remove_speaker(&mut self, k: usize) {
        if k >= self.doc.speakers.len() || self.doc.captions.iter().any(|c| c.speaker == k) {
            return;
        }
        self.doc.speakers.remove(k);
        self.tap_who = None;
        // The rows below move up, and the keyboard has to go along with its row.
        self.naming = self.naming.take().filter(|n| n.who != k).map(|n| {
            let new = Naming { who: n.who - (n.who > k) as usize, ..n.clone() };
            let (from, to) = (ui::panels::name_box(n.who, n.wide), ui::panels::name_box(new.who, n.wide));
            if from != to && self.ctx.memory(|m| m.has_focus(from)) {
                if let Some(cursor) = egui::text_edit::TextEditState::load(&self.ctx, from) {
                    cursor.store(&self.ctx, to);
                }
                self.ctx.memory_mut(|m| m.request_focus(to));
            }
            new
        });
        for c in &mut self.doc.captions {
            c.speaker -= (c.speaker > k) as usize;
        }
    }
}
