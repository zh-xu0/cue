use super::*;

impl App {
    // ---- playback ----------------------------------------------------------

    pub fn duration(&self) -> f64 {
        self.info.as_ref().map_or(0.0, |i| i.duration)
    }

    pub fn seek(&mut self, t: f64) {
        self.t = t.clamp(0.0, self.duration());
        if self.player.is_some() {
            self.play();
        } else if let Some(s) = &self.scrubber {
            s.request(self.t);
        }
    }

    /// The same while the mouse moves the playhead.
    pub fn scrub(&mut self, t: f64) {
        self.stop();
        self.t = t.clamp(0.0, self.duration());
        if let Some(s) = &self.scrubber {
            s.drag(self.t);
        }
    }

    pub fn play(&mut self) {
        let Some(info) = &self.info else { return };
        if self.t >= info.duration - 0.05 {
            if self.tap.is_some() {
                return; // the lines that are left are not at the start
            }
            self.t = 0.0;
        }
        self.heard = None;
        if let Some(s) = &self.scrubber {
            s.rest();
        }
        self.ctx.request_repaint();
        let (start, was_due) = (self.start_at(self.t), self.again.take().is_some_and(|at| at <= Instant::now()));
        let mut old = self.player.take();
        let near = old.take_if(|p| p.near(start.t, start.speed));
        if let Some(mut p) = near.or_else(|| self.standby.as_ref()?.take(&start)) {
            p.go(start.t, self.volume);
            self.player = Some(p);
            return;
        }
        let held = std::mem::replace(&mut self.asked, Instant::now()).elapsed() < Duration::from_millis(250);
        if let Some(p) = old.as_mut().filter(|_| held && !was_due) {
            p.rest();
            (self.player, self.again) = (old, Some(Instant::now() + Duration::from_millis(120)));
            return;
        }
        drop(old); // its sound ends before the new one begins
        match Player::start(info, start.t, start.speed, self.volume, start.card) {
            Ok(p) => self.player = Some(p),
            Err(e) => self.fail(e),
        }
    }

    pub(super) fn start_at(&self, t: f64) -> Start {
        Start { t, speed: self.speed, card: !self.settings.no_card_playback }
    }

    /// Keeps players ready for where the video may have to play next: from the
    /// playhead, and from the start of the caption that somebody listens to.
    /// Not for a window that nobody uses. They need memory, and on Windows a
    /// video cannot be renamed or replaced as long as one has it open.
    pub(super) fn prepare(&mut self) {
        const IDLE: Duration = Duration::from_secs(120);
        self.follow_sound();
        let (Some(standby), Some(info)) = (&self.standby, &self.info) else { return };
        let (in_front, used) = self.ctx.input(|i| (i.focused, !i.events.is_empty()));
        let left = IDLE.saturating_sub(self.touched.elapsed());
        if used || self.player.is_some() {
            self.touched = Instant::now();
        }
        let mut places = Vec::new();
        if in_front && !left.is_zero() && !self.hidden_away() && !self.locked() {
            let moment = Duration::from_millis(120);
            let selected = self.selected.and_then(|id| self.caption(id)?.span());
            if let Some((a, _)) = selected.filter(|_| self.looping.is_some()) {
                places.push((self.start_at(a), moment));
            } else if self.player.is_none() {
                let t = if self.t >= self.duration() - 0.05 { 0.0 } else { self.t };
                let here = self.start_at(t);
                places.push((here, moment));
                // For a 4K video each of them needs half a gigabyte. But a new
                // one can do for both if the caption has only just begun.
                let second = self.hears && info.width * info.height <= 2560 * 1440;
                let both = |a: f64| t - a < LEAP && !standby.waits(&here);
                if let Some((a, _)) = selected.filter(|(a, b)| *a < t && t < *b && (second || both(*a))) {
                    places.push((self.start_at(a), Duration::from_secs(1)));
                }
            }
            self.ctx.request_repaint_after(left);
        }
        standby.want(places);
        if let Some(s) = &self.scrubber {
            let used = in_front && !self.hidden_away();
            s.expect(if used { self.next_places() } else { Vec::new() }, self.player.is_some() || self.locked());
        }
    }

    /// Where the playhead goes when another caption is chosen: the one that the
    /// mouse points at, or one of those around the selected one.
    pub fn next_places(&self) -> Vec<f64> {
        let all = &self.doc.captions;
        let at = self.selected.and_then(|id| all.iter().position(|c| c.id == id));
        let near = match at {
            Some(k) => [Some(k + 1), k.checked_sub(1), Some(k + 2)],
            None => [Some(0), None, None],
        };
        let pointed = self.pointed.filter(|id| Some(*id) != self.selected).and_then(|id| self.caption(id));
        let next = pointed.into_iter().chain(near.into_iter().flatten().filter_map(|k| all.get(k)));
        let mut places = Vec::new();
        for t in next.filter(|c| c.start.is_some()).map(|c| self.landing(c).clamp(0.0, self.duration())) {
            if !places.contains(&t) {
                places.push(t);
            }
        }
        places
    }

    /// Heard at once, also while the video plays.
    pub fn set_volume(&mut self, v: f32) {
        self.volume = v;
        if let Some(p) = &self.player {
            p.set_volume(v);
        }
    }

    /// Switches the sound off, or on again as loud as it was.
    pub fn mute(&mut self) {
        let was = std::mem::replace(&mut self.muted, self.volume);
        self.set_volume(if self.volume > 0.0 {
            0.0
        } else if was > 0.0 {
            was
        } else {
            1.0
        });
    }

    pub fn stop(&mut self) {
        self.looping = None;
        self.once = None;
        let elsewhere = self.again.take().is_some();
        match self.player.take() {
            Some(p) if !elsewhere => self.rest(p),
            Some(_) => self.seek(self.t),
            None => {}
        }
    }

    /// The video stands still, and can go on at once. The playhead goes to where
    /// the picture on the screen belongs, so that this one can stay. Otherwise
    /// the right one has to be looked for.
    pub(super) fn rest(&mut self, mut p: Player) {
        let shown = |t: f64| self.doc.captions.iter().filter(move |c| c.span().is_some_and(|(a, b)| a <= t && t < b)).map(|c| c.id);
        let seen = p.rest().filter(|t| shown(*t).eq(shown(self.t)));
        self.t = seen.unwrap_or(self.t);
        match &self.scrubber {
            Some(s) if seen.is_some() => s.settle(self.t),
            Some(s) => s.request(self.t),
            None => {}
        }
        if let Some(s) = &self.standby {
            s.keep(self.start_at(self.t), p);
        }
    }

    pub fn toggle_play(&mut self) {
        if self.player.is_some() {
            self.stop();
        } else {
            self.play();
        }
    }

    /// Plays the selected caption over and over, or stops doing so.
    pub fn toggle_loop(&mut self) {
        if self.looping.is_some() {
            return self.stop();
        }
        let Some(id) = self.needed() else { return };
        let Some((start, _)) = self.caption(id).and_then(|c| c.span()) else { return self.say("This caption has no time yet.") };
        if self.too_late(start) {
            return;
        }
        self.stop();
        self.t = start;
        self.play();
        self.looping = Some(id);
        self.hears = true;
    }

    /// Plays a caption to its end, to hear who says it.
    pub fn play_once(&mut self, id: u64) {
        let Some((start, _)) = self.caption(id).and_then(|c| c.span()) else { return };
        if self.too_late(start) {
            return;
        }
        self.stop();
        self.t = start;
        self.play();
        self.once = Some(id);
        self.hears = true;
    }

    /// The same for the selected caption, also while it is being typed in.
    pub fn hear(&mut self) {
        let Some(id) = self.needed() else { return };
        if self.caption(id).is_some_and(|c| c.span().is_none()) {
            return self.say("This caption has no time yet.");
        }
        self.play_once(id);
    }

    /// There is nothing to play there. Playing would begin at the start.
    pub(super) fn too_late(&mut self, start: f64) -> bool {
        let late = start >= self.duration() - 0.05;
        if late {
            self.stop();
            self.say("This caption is after the end of the video.");
        }
        late
    }

    /// The caption at this moment. Of several, the one that began last.
    pub(super) fn spoken(&self, t: f64) -> Option<u64> {
        let spans = self.doc.captions.iter().filter_map(|c| c.span().map(|s| (c.id, s)));
        let now = spans.filter(|(_, (a, b))| *a <= t && t < *b);
        now.max_by(|a, b| a.1 .0.total_cmp(&b.1 .0)).map(|n| n.0)
    }

    /// One without a time waits for it, and a group is there to be changed
    /// together. Moving through the video does not take them away.
    pub(super) fn keeps_selection(&self) -> bool {
        self.selected.and_then(|id| self.caption(id)).is_some_and(|c| c.span().is_none()) || self.chosen().len() > 1
    }

    /// The mouse moved the playhead here from another moment. As while it
    /// plays, the caption that is reached is selected. One that was chosen by
    /// hand stays until the next one begins, also where they overlap.
    pub fn follow_scrub(&mut self, from: f64) {
        if self.tap.is_some() || self.keeps_selection() {
            return;
        }
        let here = self.selected.and_then(|id| self.caption(id)?.span()).is_some_and(|(a, b)| a <= self.t && self.t < b);
        let Some(id) = self.spoken(self.t).filter(|id| !here || self.spoken(from) != Some(*id)) else { return };
        if self.selected != Some(id) {
            self.select_only(Some(id));
            self.reveal = true;
        }
    }

    /// While the video plays, the caption that is being spoken is the selected
    /// one, so that every key changes what is on the screen.
    pub(super) fn follow(&mut self) {
        let busy = self.tap.is_some() || self.looping.is_some() || self.once.is_some() || self.dialog.is_some();
        if self.player.is_none() || busy || self.keeps_selection() {
            return;
        }
        // What an open menu does is for the caption that it was opened on.
        if self.ctx.text_edit_focused() || self.ctx.input(|i| i.pointer.any_down()) || egui::Popup::is_any_open(&self.ctx) {
            return;
        }
        self.begun = self.begun.take().filter(|b| Some(b.0) == self.selected && b.1.contains(&self.t));
        if self.begun.is_some() {
            return;
        }
        if let Some(id) = self.spoken(self.t).filter(|id| Some(*id) != self.heard) {
            self.heard = Some(id);
            if self.selected != Some(id) {
                self.select_only(Some(id));
                self.reveal = true;
            }
        }
    }

    pub(super) fn show_frame(&mut self, f: Frame) {
        let img = egui::ColorImage::from_rgba_premultiplied([f.w, f.h], &f.rgba);
        match &mut self.picture {
            Some(t) if t.resolution() == [f.w, f.h] => t.set(img, egui::TextureOptions::LINEAR),
            p => *p = Some(self.ctx.load_texture("picture", img, egui::TextureOptions::LINEAR)),
        }
    }
}
