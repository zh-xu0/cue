use super::*;

impl App {
    // ---- captions ----------------------------------------------------------

    pub fn caption(&self, id: u64) -> Option<&Caption> {
        self.doc.captions.iter().find(|c| c.id == id)
    }
    pub fn caption_mut(&mut self, id: u64) -> Option<&mut Caption> {
        self.doc.captions.iter_mut().find(|c| c.id == id)
    }

    /// Where every caption goes. Worked out again only when something changed.
    pub fn layout(&mut self) -> Arc<Vec<crate::layout::Placed>> {
        let typed = self.typing.as_ref().map(|t| t.id);
        if let Some(i) = self.info.as_ref().filter(|_| self.placed.0 != self.doc || self.placed.1 != typed) {
            let placed = crate::layout::place_with(&self.doc, &self.font, i.width, i.height, typed, &mut self.wraps);
            self.placed = (self.doc.clone(), typed, Arc::new(placed));
        }
        self.placed.2.clone()
    }

    /// Finds the words that get stars. Made again only when others were chosen,
    /// as somebody may have a list of thousands.
    pub fn filter(&mut self) -> Arc<Filter> {
        if self.filter.censor != self.doc.censor {
            self.filter = Arc::new(self.doc.censor.filter());
        }
        self.filter.clone()
    }

    /// Which words get stars, and how often. Counted again only when something
    /// changed.
    pub fn censored(&mut self) -> Arc<Vec<Found>> {
        if self.censored.0 != self.doc {
            let found = self.filter().found(self.doc.captions.iter().map(|c| c.text.as_str()));
            self.censored = (self.doc.clone(), Arc::new(found));
        }
        self.censored.1.clone()
    }

    /// The selected caption. Says so if there is none, because a key was
    /// pressed that needs one.
    pub(super) fn needed(&mut self) -> Option<u64> {
        let one = self.selected.filter(|id| self.caption(*id).is_some());
        if one.is_none() {
            self.say(if self.doc.captions.is_empty() { "There are no captions yet. Press N to add one here." } else { "Choose a caption first." });
        }
        one
    }

    /// If the playhead was moved away from the selected caption, to where only
    /// one other shows, that one is selected: a key changes what can be seen.
    pub(super) fn aim(&mut self) {
        let Some(id) = self.selected.filter(|id| self.aimed == (Some(*id), self.aimed.1) && self.aimed.1 != self.t) else { return };
        let there = |c: &&Caption| c.span().is_some_and(|(a, b)| a <= self.t && self.t < b);
        let away = self.caption(id).is_some_and(|c| c.span().is_some() && !there(&c));
        if self.player.is_some() || self.group.len() > 1 || !away {
            return;
        }
        let mut now = self.doc.captions.iter().filter(there).map(|c| c.id);
        if let (Some(one), None) = (now.next(), now.next()) {
            self.select_only(Some(one));
            self.reveal = true;
        }
    }

    /// Whom moving or resizing this caption is for. One that was given a place
    /// or a size of its own keeps it for itself.
    pub fn scope_of(&self, id: u64) -> Scope {
        let Some(c) = self.caption(id) else { return self.wanted_scope };
        let s = &self.doc.speakers[c.speaker];
        match self.wanted_scope {
            _ if c.pos.is_some() || c.scale.is_some() => Scope::Caption,
            Scope::All if s.pos.is_some() || s.scale.is_some() => Scope::Speaker,
            wanted => wanted,
        }
    }

    /// Says who was moved or resized along with a caption.
    pub fn say_scope(&mut self, id: u64, scope: Scope, moved: bool) {
        let Some(k) = self.caption(id).map(|c| c.speaker) else { return };
        let what = if moved { "Moved" } else { "Resized" };
        if self.doc.captions.iter().any(|c| c.id != id && (scope == Scope::All || c.speaker == k)) {
            match scope {
                Scope::All => self.say(format!("{what} every caption. To change only one, choose \"This one\" at the right.")),
                Scope::Speaker => self.say(format!("{what} all captions of {}.", self.doc.speakers[k].name)),
                Scope::Caption => {}
            }
        }
    }

    /// The selected caption is meant, wherever the playhead is now.
    pub fn aim_here(&mut self) {
        self.aimed.1 = self.t;
    }

    /// Selects this caption and no other, or nothing at all.
    pub fn select_only(&mut self, id: Option<u64>) {
        self.selected = id;
        self.group.clear();
        self.head = None;
    }

    /// Finishes one caption, and starts typing in the next while it is heard.
    pub fn edit_next(&mut self, id: u64) {
        self.finish_edit();
        let at = self.doc.captions.iter().position(|c| c.id == id).map_or(0, |i| i + 1);
        let Some(next) = self.doc.captions.get(at).map(|c| c.id) else {
            return self.say("That was the last caption.");
        };
        self.select_only(None);
        self.edit(next);
        self.reveal = true;
        if self.info.as_ref().is_some_and(|i| i.audio_codec.is_some()) {
            self.play_once(next);
        }
    }

    /// Selects a caption and starts typing in it.
    pub fn edit(&mut self, id: u64) {
        self.stop();
        self.group.clear();
        let showing = self.caption(id).and_then(|c| c.span()).is_some_and(|(a, b)| a <= self.t && self.t < b);
        self.select(id, !showing);
        self.edit_text = true;
        self.tab = Tab::Caption;
    }

    /// The same, but on the video. `at` is where it was clicked.
    pub fn edit_on_video(&mut self, id: u64, at: Option<egui::Pos2>) {
        self.edit(id);
        self.type_on_video(at);
    }

    /// Moves typing that is about to begin from the text box to the video.
    pub fn type_on_video(&mut self, at: Option<egui::Pos2>) {
        let shown = self.selected.filter(|id| self.caption(*id).is_some_and(|c| c.span().is_some()));
        if let (true, Some(id)) = (self.edit_text, shown) {
            self.edit_text = false;
            self.typing = Some(ui::typing::Typing::new(id, at));
        }
    }

    /// Where the playhead goes for a caption: after it has come in, where it is
    /// fully visible, but not after a short one.
    pub(super) fn landing(&self, c: &Caption) -> f64 {
        let settle = effect::entrance(&self.doc.style.effects).max(effect::entrance(&c.effects)) as f64 / 1000.0 + 0.01;
        c.start.unwrap_or(0.0) + settle.min(c.span().map_or(f64::MAX, |(a, b)| b - a) / 2.0)
    }

    pub fn select(&mut self, id: u64, go: bool) {
        self.selected = Some(id);
        if go {
            if let Some((t, seen)) = self.caption(id).and_then(|c| c.start.map(|t| (t, self.landing(c)))) {
                self.seek(if self.player.is_some() { t } else { seen });
                if self.looping.is_some() {
                    self.looping = Some(id); // what is repeated is what is selected
                }
            } else if self.looping.is_some() {
                self.stop();
            }
        }
        self.aim_here();
    }

    /// The last moment at which a new caption can begin and still be seen.
    pub(super) fn latest(&self) -> f64 {
        (self.duration() - 0.3).max(0.0)
    }

    pub fn add_caption(&mut self) {
        if self.doc.speakers.is_empty() {
            self.doc.speaker_index("Person 1");
        }
        self.stop(); // it begins with the picture on the screen
        let speaker = self.selected.and_then(|id| self.caption(id)).map_or(0, |c| c.speaker);
        let id = self.doc.next_id();
        let start = self.t.min(self.latest());
        // Keep the list in time order where the neighbours have times.
        let at = self.doc.captions.iter().rposition(|c| c.start.is_some_and(|s| s <= start)).map_or(0, |i| i + 1);
        self.doc.captions.insert(
            at,
            Caption {
                id,
                speaker,
                text: String::new(),
                start: Some(start),
                end: Some((start + 1.0).min(self.duration().max(start + 0.2))),
                pos: None,
                scale: None,
                check: false,
                unsure: false,
                effects: Vec::new(),
            },
        );
        self.select_only(Some(id));
        self.reveal = true;
        self.edit_text = true;
        self.tab = Tab::Caption;
    }

    /// Selects every caption of one person.
    pub fn choose_person(&mut self, speaker: usize) {
        self.aim_here();
        self.group = self.doc.captions.iter().filter(|c| c.speaker == speaker).map(|c| c.id).collect();
        self.selected = self.selected.filter(|s| self.group.contains(s)).or(self.group.first().copied());
        self.tab = Tab::Caption;
        self.reveal = true;
    }

    /// Selects one caption more, or one less, up or down the list.
    pub(super) fn extend(&mut self, down: bool) {
        let Some(anchor) = self.selected else { return };
        let head = self.head.filter(|h| h.0 == anchor && self.group.contains(&h.1)).map_or(anchor, |h| h.1);
        let Some(i) = self.doc.captions.iter().position(|c| c.id == head) else { return };
        let i = if down { i + 1 } else { i.wrapping_sub(1) };
        let Some(id) = self.doc.captions.get(i).map(|c| c.id) else { return };
        self.choose(id, Modifiers::SHIFT);
        self.head = Some((anchor, id));
        self.reveal = true;
    }

    /// The caption that the list should keep in view.
    pub fn in_view(&self) -> Option<u64> {
        self.head.filter(|h| Some(h.0) == self.selected && self.group.contains(&h.1)).map(|h| h.1).or(self.selected)
    }

    /// Every chosen caption, in the order of the list.
    pub fn chosen(&self) -> Vec<u64> {
        let Some(one) = self.selected else { return Vec::new() };
        if !self.group.contains(&one) {
            return vec![one];
        }
        self.doc.captions.iter().map(|c| c.id).filter(|id| self.group.contains(id)).collect()
    }

    /// A click on a caption: Shift chooses everything up to it, Ctrl adds or
    /// removes it. Returns false for an ordinary click, which is left to do.
    pub fn choose(&mut self, id: u64, keys: Modifiers) -> bool {
        self.aim_here();
        let old = self.selected.filter(|s| self.caption(*s).is_some());
        let (Some(old), true) = (old, keys.shift || keys.command) else {
            self.group.clear();
            return false;
        };
        self.group = self.chosen().into_iter().collect();
        if keys.shift {
            let at = |id| self.doc.captions.iter().position(|c| c.id == id).unwrap_or(0);
            let (a, b) = (at(old).min(at(id)), at(old).max(at(id)));
            self.group = self.doc.captions[a..=b].iter().map(|c| c.id).collect();
        } else if !self.group.insert(id) {
            self.group.remove(&id);
            if id == old {
                self.selected = self.group.first().copied();
            }
        } else {
            self.selected = Some(id);
        }
        true
    }

    pub fn choose_all(&mut self) {
        self.group = self.doc.captions.iter().map(|c| c.id).collect();
        self.selected = self.selected.or(self.group.first().copied());
    }

    pub fn delete_selected(&mut self) {
        let (gone, filter) = (self.chosen(), self.filter());
        let Some(i) = self.doc.captions.iter().position(|c| gone.contains(&c.id)) else { return };
        let (what, it) = these(&self.doc.captions.iter().filter(|c| gone.contains(&c.id)).collect::<Vec<_>>(), &filter);
        self.say(format!("Deleted {what}. Ctrl+Z brings {it} back."));
        self.doc.captions.retain(|c| !gone.contains(&c.id));
        self.select_only(self.doc.captions.get(i).or(self.doc.captions.last()).map(|c| c.id));
    }

    /// Copies the chosen captions, and takes them away if they are `cut`. Other
    /// programs get their words.
    pub fn copy(&mut self, cut: bool) {
        let filter = self.filter();
        let (Some(_), Some(info)) = (self.needed(), &self.info) else { return };
        let chosen = self.chosen();
        let all: Vec<&Caption> = self.doc.captions.iter().filter(|c| chosen.contains(&c.id)).collect();
        let words = all.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join("\n");
        // CUE only hears of Ctrl+V if there is something on the clipboard.
        self.ctx.copy_text(if words.is_empty() { " ".into() } else { words });
        let (what, it) = these(&all, &filter);
        let all = all.into_iter().map(|c| (c.clone(), self.doc.speakers[c.speaker].clone())).collect();
        self.copies = Some(Copies { video: info.path.clone(), all });
        if cut {
            self.delete_selected();
        }
        let done = if cut { "Cut" } else { "Copied" };
        self.say(format!("{done} {what}. Ctrl+V puts {it} at the playhead."));
    }

    /// Puts what was copied at the playhead, as long as it was, and with the same
    /// look. The first one begins there, and others follow as far behind it as
    /// they did before.
    pub fn paste(&mut self) {
        let Some(Copies { video, all }) = self.copies.clone() else {
            return self.say("Nothing is copied yet. Choose a caption and press Ctrl+C.");
        };
        let same = self.info.as_ref().is_some_and(|i| i.path == video);
        let first = all.iter().filter_map(|c| c.0.span()).map(|s| s.0).fold(f64::MAX, f64::min);
        let mut end = 0.0;
        let spans = all.iter().map(|(c, _)| {
            // One that had no time yet comes right after the one before it.
            let guess = (end, end + transcript::guess_duration(&c.text));
            let s = c.span().map_or(guess, |(a, b)| (a - first, b - first));
            end = s.1;
            s
        });
        let spans: Vec<(f64, f64)> = spans.collect();
        // All of them have to begin before the video is over.
        let (latest, last) = (self.latest(), spans.iter().fold(0.0, |m, s| s.0.max(m)));
        let at = self.t.min((latest - last).max(0.0));
        if last > 0.0 && at < self.t {
            self.say("They begin before the playhead, or they would not fit in the video.");
        }
        let mut new = BTreeSet::new();
        for ((c, s), (a, b)) in all.into_iter().zip(spans) {
            let speaker = self.who_said(s, same);
            let (id, start) = (self.doc.next_id(), (at + a).min(latest));
            let end = (at + b).min(self.duration().max(start + 0.2));
            self.doc.captions.push(Caption { id, speaker, start: Some(start), end: Some(end), check: false, unsure: false, ..c });
            new.insert(id);
        }
        self.doc.sort_by_time();
        self.select_only(new.first().copied());
        self.group = new;
        self.aim_here();
        self.reveal = true;
    }

    /// The number of a person who said a copied caption. Somebody who is not in
    /// this video comes along, with their look.
    pub(super) fn who_said(&mut self, s: Speaker, same_video: bool) -> usize {
        let key = |s: &Speaker| s.name.trim().to_lowercase();
        let known = self.doc.speakers.iter().position(|o| key(o) == key(&s));
        // They may have been given another name since. Their colour tells.
        let renamed = || self.doc.speakers.iter().position(|o| same_video && o.color == s.color);
        if let Some(k) = known.or_else(renamed) {
            return k;
        }
        let k = self.doc.speaker_index(&s.name);
        // Two people never get the same colour.
        let taken = self.doc.speakers.iter().any(|o| o.color == s.color);
        let color = if taken { self.doc.speakers[k].color } else { s.color };
        self.doc.speakers[k] = Speaker { color, ..s };
        k
    }

    /// The caption that the playhead is well inside of: the selected one, or
    /// else the one that is showing.
    pub(super) fn at_playhead(&self) -> Option<usize> {
        let there = |c: &Caption| c.span().is_some_and(|(a, b)| self.t > a + 0.05 && self.t < b - 0.05);
        let all = &self.doc.captions;
        all.iter().position(|c| Some(c.id) == self.selected && there(c)).or(all.iter().rposition(there))
    }

    /// Where a caption can be cut in two at the playhead: its place in the
    /// list, and how much of its text stays in the first half.
    pub fn split_point(&self) -> Option<(usize, usize)> {
        let i = self.at_playhead()?;
        let c = &self.doc.captions[i];
        let (a, b) = c.span().filter(|_| self.put(c))?;
        Some((i, cut(&c.text, (self.t - a) / (b - a))?))
    }

    /// Whether somebody put the playhead there. Choosing a caption also puts it
    /// inside, and that does not mean anything.
    fn put(&self, c: &Caption) -> bool {
        (self.landing(c) - self.t).abs() > 0.02
    }

    /// Why there is nothing to split.
    pub fn why_no_split(&self) -> &'static str {
        let there = self.at_playhead().map(|i| &self.doc.captions[i]);
        match there {
            Some(c) if cut(&c.text, 0.5).is_some() => "Put the playhead where the second part starts",
            Some(_) => "A single word cannot be split",
            None => "Put the playhead inside this caption to split it",
        }
    }

    pub fn split(&mut self) {
        let Some((i, n)) = self.split_point() else { return self.say(self.why_no_split()) };
        let (id, t) = (self.doc.next_id(), self.t);
        let c = &mut self.doc.captions[i];
        let (first, second) = (c.text[..n].trim().to_string(), c.text[n..].trim().to_string());
        let new = Caption { id, text: second, start: Some(t), ..c.clone() };
        (c.text, c.end) = (first, Some(t));
        let first = c.id;
        self.doc.captions.insert(i + 1, new);
        self.select_only(Some(first));
        self.aim_here();
    }

    /// The caption that is being typed in, and how many characters are before
    /// the cursor.
    pub(super) fn cursor(&self) -> Option<(u64, usize)> {
        let on = self.ctx.memory(|m| m.focused())?;
        let on_video = self.typing.as_ref().map(|t| (ui::typing::field(t.id), t.id));
        let (_, id) = on_video.into_iter().chain(self.text_box).find(|b| b.0 == on)?;
        let range = egui::text_edit::TextEditState::load(&self.ctx, on)?.cursor.char_range()?;
        Some((id, range.primary.index.0))
    }

    /// Cuts the caption that is being typed in at the cursor. The time is that
    /// of the playhead if somebody put it inside the caption, or else a guess
    /// from how much is said before the cut. Typing goes on in the second part.
    pub(super) fn split_at_cursor(&mut self) {
        let Some((id, n)) = self.cursor() else { return };
        let (new, t) = (self.doc.next_id(), self.t);
        let Some(i) = self.doc.captions.iter().position(|c| c.id == id) else { return };
        // Hearing a caption leaves it near the end, which means nothing either.
        let put = self.put(&self.doc.captions[i]);
        let c = &mut self.doc.captions[i];
        let at = c.text.char_indices().nth(n).map_or(c.text.len(), |x| x.0);
        let (first, second) = (c.text[..at].trim().to_string(), c.text[at..].trim().to_string());
        if first.is_empty() || second.is_empty() {
            return self.say("Put the cursor between two words to split there.");
        }
        if c.span().is_some_and(|(a, b)| b - a < 0.11) {
            return self.say("This caption is too short to split.");
        }
        let c = c.clone();
        // What was typed before and after this are steps of their own to undo.
        self.finish_edit();
        let Some(i) = self.doc.captions.iter().position(|c| c.id == id) else { return };
        let cut = c.span().map(|(a, b)| {
            let share = first.chars().count() as f64 / (first.chars().count() + second.chars().count()) as f64;
            let cut = if put && t > a + 0.1 && t < b - 0.1 { t } else { a + (b - a) * share };
            cut.clamp(a + 0.05, b - 0.05) // neither part may be too short to be seen
        });
        let end = c.end;
        let second = Caption { id: new, text: second, start: cut.or(c.start), end, ..c.clone() };
        self.doc.captions[i] = Caption { text: first, end: cut.or(end), ..c };
        self.doc.captions.insert(i + 1, second);
        self.finish_edit();
        let on_video = self.typing.take().is_some();
        self.edit(new);
        if on_video {
            self.type_on_video(None);
        }
        self.reveal = true;
    }

    /// Makes the chosen captions bigger, for shouting, or normal again if they
    /// all are.
    pub fn shout(&mut self) {
        if self.needed().is_none() {
            return;
        }
        let (all, back) = (self.chosen(), self.shouted());
        let (speakers, most) = (&self.doc.speakers, 0.3 / self.doc.style.size);
        for c in self.doc.captions.iter_mut().filter(|c| all.contains(&c.id)) {
            let usual = speakers[c.speaker].scale.unwrap_or(1.0);
            c.scale = (!back).then_some((usual * SHOUT).min(most.max(usual)));
        }
        if let Some(id) = self.selected {
            self.scope = self.scope_of(id);
        }
        self.say(if back { "Back to the usual size." } else { "Bigger. Press H again for the usual size." });
    }

    /// Whether all the chosen captions are bigger than their person's others.
    pub fn shouted(&self) -> bool {
        let usual = |c: &Caption| self.doc.speakers[c.speaker].scale.unwrap_or(1.0);
        let big = |c: &Caption| c.scale.is_some_and(|s| s > usual(c) * 1.1);
        let all = self.chosen();
        !all.is_empty() && all.iter().filter_map(|id| self.caption(*id)).all(big)
    }

    /// The effects that the chosen captions have for themselves. None if they differ.
    pub fn own_effects(&self) -> Option<Vec<Effect>> {
        let mut all = self.chosen().into_iter().filter_map(|id| self.caption(id).map(|c| &c.effects));
        let first = all.next()?;
        all.all(|e| e == first).then(|| first.clone())
    }

    /// Changes effects and shows on the video what they do now, `anew` from the
    /// beginning. While a slider moves, that goes on instead.
    pub fn change_effects(&mut self, of: ui::effect_list::Of, anew: bool, change: impl Fn(&mut Vec<Effect>)) {
        let ids = match of {
            ui::effect_list::Of::All => {
                change(&mut self.doc.style.effects);
                self.doc.captions.iter().map(|c| c.id).collect()
            }
            ui::effect_list::Of::Chosen => {
                let ids = self.chosen();
                self.doc.captions.iter_mut().filter(|c| ids.contains(&c.id)).for_each(|c| change(&mut c.effects));
                ids
            }
        };
        self.doc.captions.iter_mut().for_each(|c| c.effects.truncate(effect::MOST));
        if anew || self.demo.is_none() {
            self.demo = Some((ids, Instant::now()));
        }
    }

    /// Whether all the chosen captions shake by themselves.
    pub fn shaking(&self) -> bool {
        let all = self.chosen();
        let shakes = |c: &Caption| c.effects.iter().any(|e| e.kind == Kind::Shake);
        !all.is_empty() && all.iter().filter_map(|id| self.caption(*id)).all(shakes)
    }

    /// Lets the chosen captions shake, or stops it.
    pub fn shake(&mut self) {
        if self.needed().is_none() {
            return;
        }
        let stop = self.shaking();
        self.change_effects(ui::effect_list::Of::Chosen, true, |all| {
            all.retain(|e| e.kind != Kind::Shake);
            if !stop {
                all.push(Effect::new(Kind::Shake));
            }
        });
        self.say(if stop { "It does not shake any more." } else { "Shaking. Press E again to stop it." });
    }

    /// Shows what phone apps cover, or hides it again.
    pub(super) fn guide(&mut self) {
        if !self.info.as_ref().is_some_and(|i| i.height > i.width) {
            return self.say("G shows what phone apps cover, on tall videos only.");
        }
        self.settings.guide ^= true;
        self.say(if self.settings.guide { "This is what phone apps cover. It is not in the export." } else { "The phone guide is off." });
    }

    /// The selected caption and the next one of the same person, if that one
    /// follows soon enough to be the same sentence.
    pub fn merge_pair(&self) -> Option<(usize, usize)> {
        let all = &self.doc.captions;
        let i = all.iter().position(|c| Some(c.id) == self.selected)?;
        let mine = |k: &usize| *k != i && all[*k].speaker == all[i].speaker;
        let untimed = || (i + 1..all.len()).find(mine).filter(|&k| all[i].span().is_none() || all[k].span().is_none());
        let next = all[i].span().and_then(|(a, b)| {
            let later = (0..all.len()).filter(mine).filter_map(|k| all[k].span().map(|s| (k, s.0)));
            let later = later.filter(|&(k, s)| s > a || s == a && k > i);
            later.min_by(|x, y| x.1.total_cmp(&y.1)).filter(|n| n.1 <= b + JOIN).map(|n| n.0)
        });
        next.or_else(untimed).map(|k| (i, k))
    }

    /// Whether all the chosen captions are said by the same person.
    pub fn one_person(&self) -> bool {
        let mut who = self.chosen().into_iter().filter_map(|id| self.caption(id)).map(|c| c.speaker);
        who.next().is_some_and(|k| who.all(|o| o == k))
    }

    /// Joins the selected caption and the same person's next one, or all the
    /// chosen ones.
    pub fn merge(&mut self) {
        let mut chosen = self.chosen();
        if chosen.len() > 1 {
            if !self.one_person() {
                return self.say("Only captions of the same person can be joined.");
            }
            // In the order of the list, and not as they were clicked. That is also
            // the order in time, and one without a time has its place there too.
            let order: Vec<u64> = self.doc.captions.iter().map(|c| c.id).filter(|id| chosen.contains(id)).collect();
            chosen = order;
            let place = |s: &Self, id: u64| s.doc.captions.iter().position(|c| c.id == id);
            for id in &chosen[1..] {
                if let (Some(i), Some(k)) = (place(self, chosen[0]), place(self, *id)) {
                    self.join(i, k);
                }
            }
            self.select_only(Some(chosen[0]));
            return self.say(format!("{} joined.", tools::count(chosen.len(), "caption")));
        }
        let Some((i, k)) = self.merge_pair() else {
            if self.needed().is_some() {
                self.say("This person says nothing soon after this caption.");
            }
            return;
        };
        self.join(i, k);
        self.group.clear();
    }

    /// Puts the words of caption `k` behind those of `i`.
    pub(super) fn join(&mut self, i: usize, k: usize) {
        let next = self.doc.captions.remove(k);
        let i = i - (k < i) as usize;
        let c = &mut self.doc.captions[i];
        let (a, b) = (c.text.trim(), next.text.trim());
        // Chinese, Japanese and Thai have no space there.
        let close = a.chars().last().is_some_and(tight) && b.chars().next().is_some_and(tight);
        c.text = format!("{a}{}{b}", if close { "" } else { " " }).trim().to_string();
        c.end = match (c.end, next.end) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        c.start = c.start.or(next.start);
        c.check |= next.check;
        c.unsure |= next.unsure;
    }

    /// Goes to the nearest caption after or before the selected one for which
    /// something is true, all the way round. Returns false if there is none.
    pub(super) fn go_to(&mut self, back: bool, wanted: impl Fn(&Caption) -> bool) -> bool {
        let n = self.doc.captions.len();
        let at = self.doc.captions.iter().position(|c| Some(c.id) == self.selected);
        let first = at.map_or(if back { n } else { 0 }, |i| if back { i } else { i + 1 });
        let place = |k: usize| if back { (first + 2 * n - 1 - k) % n } else { (first + k) % n };
        let Some(id) = (0..n).map(|k| &self.doc.captions[place(k)]).find(|c| wanted(c)).map(|c| c.id) else { return false };
        self.select_only(None);
        self.select(id, true);
        self.reveal = true;
        true
    }

    /// Goes to the next caption that has these words, or the one before.
    pub fn find_next(&mut self, back: bool) {
        let what = self.find.as_ref().map_or(String::new(), |f| f.what.clone());
        if self.doc.captions.is_empty() {
            self.say("There are no captions yet.");
        } else if what.is_empty() {
            self.find.get_or_insert_default().focus = true;
        } else if !self.go_to(back, |c| replace(&c.text, &what, "").1 > 0) {
            self.say("Not found.");
        }
    }

    /// How many captions have no time, have no words, or were timed without
    /// being sure.
    pub fn to_fix(&self) -> usize {
        self.doc.captions.iter().filter(|c| unfinished(c)).count()
    }

    pub fn fix_next(&mut self, back: bool) {
        self.once = None;
        if self.go_to(back, unfinished) {
            self.tab = Tab::Caption;
        } else {
            self.say(if self.doc.captions.is_empty() { "There are no captions yet." } else { "Every caption has words and a time." });
        }
    }

    /// If a caption is being typed in, typing goes on in the one it goes to.
    pub(super) fn fix_next_typed(&mut self, back: bool) {
        let (typing, old) = (self.cursor().is_some(), self.selected);
        self.finish_edit();
        self.fix_next(back);
        if let Some(id) = self.selected.filter(|_| typing && self.selected != old) {
            let on_video = self.typing.take().is_some();
            self.edit(id);
            if on_video {
                self.type_on_video(None);
            }
        }
    }

    /// How many times the words are there.
    pub fn found(&self) -> usize {
        self.find.as_ref().map_or(0, |f| self.doc.captions.iter().map(|c| replace(&c.text, &f.what, "").1).sum())
    }

    pub fn replace_all(&mut self) {
        let Some(f) = &mut self.find else { return };
        let mut n = 0;
        for c in &mut self.doc.captions {
            let (text, k) = replace(&c.text, &f.what, &f.with);
            if k > 0 {
                c.text = text;
                n += k;
            }
        }
        f.changed = Some(n);
    }

    /// Moves the chosen captions by a number of frames.
    pub fn nudge(&mut self, frames: f64) {
        if self.needed().is_none() {
            return;
        }
        let (all, total) = (self.chosen(), self.duration());
        let by = frames * self.info.as_ref().map_or(1.0 / 30.0, |i| 1.0 / i.pictures());
        let mut moved: Vec<&mut Caption> = self.doc.captions.iter_mut().filter(|c| c.span().is_some() && all.contains(&c.id)).collect();
        if moved.is_empty() {
            return self.say("This caption has no time yet.");
        }
        let (first, last) = moved.iter().filter_map(|c| c.span()).fold((f64::MAX, 0.0f64), |m, s| (m.0.min(s.0), m.1.max(s.1)));
        let by = by.clamp(-first, (total - last).max(0.0));
        for c in &mut moved {
            (c.start, c.end) = (c.start.map(|t| t + by), c.end.map(|t| t + by));
            c.check &= all.len() > 1;
        }
        (self.nudged, self.reveal) = (true, true);
    }

    /// The caption of the same person that ends where this one starts, or that
    /// starts where this one ends, and its times.
    pub fn touching(&self, id: u64, start: bool) -> Option<(u64, f64, f64)> {
        let one = self.caption(id)?;
        let (from, to) = one.span()?;
        let others = self.doc.captions.iter().filter(|c| c.id != id && c.speaker == one.speaker);
        let others = others.filter_map(|c| c.span().map(|(a, b)| (c.id, a, b)));
        let gap = |o: &(u64, f64, f64)| if start { (from - o.2).abs() } else { (o.1 - to).abs() };
        others.filter(|o| gap(o) < TOUCH).min_by(|x, y| gap(x).total_cmp(&gap(y)))
    }

    /// Moves the start or the end of a caption as far as the mouse pulls it. The
    /// one `beside` it touches it there, and gets shorter or longer in return.
    pub fn pull(&mut self, id: u64, start: bool, t: f64, beside: Option<(u64, f64, f64)>) {
        let Some((a, b)) = self.caption(id).and_then(|c| c.start.zip(c.end)) else { return };
        let total = self.duration();
        let (least, most) = if start {
            (beside.map_or(0.0, |o| o.1 + SHORTEST), (b - SHORTEST).max(0.0))
        } else {
            (a + SHORTEST, beside.map_or(total.max(a + SHORTEST), |o| o.2.min(total) - SHORTEST))
        };
        if least > most {
            return; // both are too short already
        }
        let t = Some(t.clamp(least, most));
        if let Some(c) = self.caption_mut(id) {
            *(if start { &mut c.start } else { &mut c.end }) = t;
            c.check = false;
        }
        if let Some(c) = beside.and_then(|o| self.caption_mut(o.0)) {
            *(if start { &mut c.end } else { &mut c.start }) = t;
            self.say("Both captions change, because they touch. Hold Alt to change only one.");
        }
    }

    /// The same when a time was set by a key or typed: the caption that touched
    /// this one makes room for it. But a pause between the two may stay, and it is
    /// left alone if nothing would remain of it.
    pub(super) fn give_way(&mut self, beside: Option<(u64, f64, f64)>, start: bool, t: f64) {
        let Some((id, a, b)) = beside else { return };
        let Some(c) = self.caption_mut(id) else { return };
        if start && a + SHORTEST < t && t < b {
            c.end = Some(t);
        } else if !start && a < t && t < b - SHORTEST {
            c.start = Some(t);
        }
    }

    pub fn set_edge(&mut self, start: bool) {
        let (mut t, max, latest) = (self.t, self.duration(), self.latest());
        let Some(id) = self.needed() else { return };
        let playing = self.player.is_some();
        self.begun = None;
        let beside = self.touching(id, start);
        let Some(c) = self.caption_mut(id) else { return };
        c.check = false;
        let guess = transcript::guess_duration(&c.text);
        if start {
            let guessed = c.end.is_none_or(|e| e <= t + 0.05);
            if guessed && t > max - 0.04 {
                // At the very end there is no time left to see it.
                t = t.min(latest);
            }
            c.start = Some(t);
            if guessed {
                c.end = Some((t + guess).min(max.max(t + 0.1)));
            }
            // Until it is over. The guess may be too short.
            let until = c.end.unwrap_or(t) + if guessed { 2.0 } else { 0.0 };
            self.begun = playing.then_some((id, t..until));
        } else {
            c.end = Some(t.max(0.1));
            if c.start.is_none_or(|s| s >= t - 0.05) {
                c.start = Some((t - guess).max(0.0));
            }
        }
        self.give_way(beside, start, t);
    }

    /// Uses a time that was typed, once its box is left.
    pub fn finish_typed_time(&mut self) {
        let Some(t) = self.typed_time.take().filter(|t| t.good) else { return };
        self.set_time(t.id, t.start, t.value);
    }

    /// Changes the start or the end of a caption to a time that was typed. One
    /// that looks the same changes nothing: the real time is finer than what
    /// the box shows, and the next caption may begin right there.
    pub fn set_time(&mut self, id: u64, start: bool, t: f64) {
        let max = self.duration();
        let beside = self.touching(id, start);
        let Some(c) = self.caption_mut(id) else { return };
        let (Some(a), Some(b)) = (c.start, c.end) else { return };
        if ui::clock(t) == ui::clock(if start { a } else { b }) {
            return;
        }
        let long = b - a;
        // A start after the end moves the whole caption, and so does an end
        // before the start.
        let (a, b) = match start {
            true if t > b - SHORTEST => {
                let a = t.min((max - long).max(0.0));
                (a, a + long)
            }
            true => (t, b),
            false if t < a + SHORTEST => {
                let a = (t - long).max(0.0);
                (a, t.max(a + SHORTEST))
            }
            false => (a, t),
        };
        (c.start, c.end, c.check) = (Some(a), Some(b), false);
        self.give_way(beside, start, t);
    }
}
