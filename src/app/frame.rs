use super::*;

impl App {
    // ---- every frame -----------------------------------------------------------

    pub(super) fn background(&mut self) {
        self.go_on_opening();
        let mut later = Vec::new();
        while let Ok((video, p)) = self.picks.1.try_recv() {
            let here = self.info.as_ref().map(|i| &i.path) == video.as_ref();
            match p {
                Picked::Video(p) => self.open_path(&p),
                // It is for the video that is being opened.
                Picked::Transcript(_) if self.opening.is_some() => later.push((video, p)),
                Picked::Transcript(p) => self.open_transcript(&p),
                _ if self.locked() => {}
                _ if !here => self.say("Another video is open now, so nothing was done. Try again."),
                Picked::Font(p) => self.use_font(Some(p)),
                Picked::Export(k, p) => self.start_export(k, &p),
                Picked::Words(f, p) => self.export_words(f, &p),
            }
        }
        later.into_iter().for_each(|c| drop(self.picks.0.send(c)));
        let dropped: Vec<PathBuf> = self.ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if !self.locked() {
            // Video first, so what is dropped with it is for that one.
            let with = |p: &PathBuf| TEXTS.contains(&ending(p).as_str()) || FONTS.contains(&ending(p).as_str());
            let (rest, video): (Vec<_>, Vec<_>) = dropped.into_iter().partition(with);
            for p in video.iter().chain(&rest) {
                self.open_path(p);
            }
        }
        if self.font_choice != self.doc.style.font {
            self.font_choice = self.doc.style.font.clone();
            (self.font, self.font_note) = Font::resolve(self.font_choice.as_deref());
            self.masks.clear();
            self.placed = Default::default();
            self.wraps = Default::default();
        }
        // Taken also while the video plays, or an old one would flash up when it stops.
        let still = self.scrubber.as_ref().and_then(|s| s.frames.try_iter().last());
        if let Some(at) = self.again {
            match at.saturating_duration_since(Instant::now()) {
                Duration::ZERO => self.play(),
                left => self.ctx.request_repaint_after(left),
            }
        }
        if let Some(mut p) = self.player.take_if(|_| self.again.is_none()) {
            self.t = p.time();
            let end = self.looping.and_then(|id| self.caption(id)?.span());
            let once = self.once.map(|id| self.caption(id).and_then(|c| c.span()).unwrap_or_default());
            // The picture after the end of the caption would only flash up.
            let frame = p.frame(end.or(once).map_or(self.t, |(_, b)| self.t.min(b - 0.006)));
            if self.looping.is_some() && end.is_none_or(|(_, b)| self.t >= b || p.finished()) {
                // Once more from the start of the caption, wherever that is now.
                let id = self.looping.take();
                if let Some((a, _)) = end {
                    drop(p);
                    self.t = a;
                    self.play();
                    self.looping = id;
                }
            } else if let Some((a, b)) = once.filter(|s| self.t >= s.1 || p.finished()) {
                // Rest where the caption can still be seen.
                self.once = None;
                self.t = (b - 0.02).max(a);
                self.rest(p);
            } else if !p.finished() {
                self.player = Some(p);
                self.ctx.request_repaint();
            }
            self.follow();
            if let Some(f) = frame {
                self.show_frame(f);
            }
        } else if let Some(f) = still.filter(|_| self.player.is_none()) {
            self.show_frame(f);
        }
        let status = self.listener.as_ref().map(|l| l.status.lock().unwrap().clone());
        match status {
            Some(Status::Heard(words, language, voices)) => {
                self.listener = None;
                self.write_captions(&words, &language, voices);
            }
            Some(Status::Timed(doc, o)) => {
                self.listener = None;
                self.doc.captions = doc.captions;
                let mut text = format!("{} timed.", tools::count(o.timed, "caption"));
                if o.unsure > 0 {
                    text += &format!(" Unclear and still without a time: {}.", o.unsure);
                }
                if o.kept > 0 {
                    text += &format!(" Unclear, so the old time was kept: {}.", o.kept);
                }
                self.say(text);
                self.dialog = (o.unsure > 0).then_some(Dialog::Timing);
            }
            Some(Status::Failed(e)) => {
                self.listener = None;
                self.after_writing_stopped();
                self.fail(e);
            }
            Some(Status::Cancelled) => {
                self.listener = None;
                self.after_writing_stopped();
            }
            _ => {}
        }
        // Then there is nothing left to ask about.
        if self.ask == Some(Ask::Busy) && !self.locked() {
            self.ask = None;
        }
        // The window that shows a job cannot be replaced while it runs.
        if self.listener.is_some() {
            self.dialog = Some(Dialog::Timing);
        }
    }

    /// The window is closed only when nothing is lost by that.
    pub(super) fn guard_close(&mut self) {
        if self.closing || !self.ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        self.save_all();
        if self.locked() {
            self.ask = Some(Ask::Busy);
        } else if self.unsaved.is_some() {
            self.ask.get_or_insert(Ask::Close);
        } else if self.typed() {
            self.ask.get_or_insert(Ask::Script(Then::Close));
        } else {
            return;
        }
        self.ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        if self.hidden_away() {
            // Closed from the taskbar. The question must be seen.
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    /// The window is minimised or completely covered, so nothing is drawn.
    pub(super) fn hidden_away(&self) -> bool {
        self.ctx.input(|i| i.viewport().visible()) == Some(false)
    }

    /// What has to go on then too.
    pub fn unseen(&mut self) {
        self.guard_close();
        self.tell_system();
        self.prepare();
        self.save(false);
    }

    /// Puts right what the system did to the window when CUE was opened.
    pub(super) fn check_window(&mut self) {
        let Some(first) = self.new_window else { return };
        let (size, screen, small) = self.ctx.input(|i| {
            let v = i.viewport();
            (v.inner_rect.map(|r| r.size()), v.monitor_size, v.minimized == Some(true))
        });
        let Some(size) = size.filter(|_| !small) else { return };
        self.new_window = None;
        let send = |c| self.ctx.send_viewport_cmd(c);
        if size.x < 0.8 * ui::LEAST[0] || size.y < 0.8 * ui::LEAST[1] {
            // Closed while it was minimised, so its size was remembered as
            // nothing at all.
            send(egui::ViewportCommand::InnerSize(ui::USUAL.into()));
            send(egui::ViewportCommand::OuterPosition(egui::pos2(40.0, 40.0)));
        }
        // The title and the taskbar need some room as well.
        let fits = |s: egui::Vec2| s.x >= ui::USUAL[0] + 20.0 && s.y >= ui::USUAL[1] + 80.0;
        if first && screen.is_some_and(|s| s.x > 1.0 && !fits(s)) {
            send(egui::ViewportCommand::Maximized(true));
        }
    }

    /// Tells the system what CUE is doing: how far an export is, for the
    /// taskbar, and that the computer must not go to sleep now.
    pub(super) fn tell_system(&mut self) {
        let export = self.job.as_ref().map(|j| j.state());
        let title = match export {
            Some(State::Running(f)) => format!("{:.0}% exported - CUE", (f * 100.0).floor()),
            Some(State::Done(_)) if self.dialog == Some(Dialog::Export) => "Export finished - CUE".into(),
            _ => "CUE".to_string(),
        };
        if title != self.title {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        let fetching = matches!(self.updates.state(), update::State::Fetching(..) | update::State::Unpacking(_));
        let listening = self.listener.as_ref().is_some_and(|l| l.working());
        tools::stay_awake(self.exporting() || listening || fetching, self.player.is_some() && !self.hidden_away());
    }

    pub fn frame(&mut self, root: &mut egui::Ui) {
        self.check_window();
        // Works everywhere, even while typing.
        if keys::take(&self.ctx, Modifiers::NONE, Key::F11, false) {
            let full = self.ctx.input(|i| i.viewport().fullscreen == Some(true));
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!full));
        }
        self.background();
        self.guard_close();
        self.offer_update();
        self.keys();
        ui::draw(self, root);
        self.finish_naming();
        let shown = self.selected.and_then(|id| self.caption(id)?.span()).is_some_and(|(a, b)| a <= self.t && self.t < b);
        if self.aimed.0 != self.selected {
            self.scope = self.selected.map_or(self.wanted_scope, |id| self.scope_of(id));
        }
        if self.aimed.0 != self.selected || shown || self.player.is_some() {
            self.aimed = (self.selected, self.t);
        }
        self.tell_system();
        self.prepare();
        // Keys held for tapping or moving captions are one step to undo.
        let busy = self.tap.is_some() || self.nudged || self.ctx.input(|i| i.pointer.any_down()) || self.ctx.text_edit_focused();
        if !busy {
            self.finish_edit();
        }
        self.save(false);
    }

    pub fn shut_down(&mut self) {
        self.player = None;
        self.end_tap();
        self.save_all();
        if let (Some(Ask::Changed), Some(info)) = (&self.ask, &self.info) {
            // Closed without an answer: keep both.
            let _ = model::save(&self.doc, Some(info.duration), &model::backup_path(&model::project_path(&info.path)));
        }
        self.keep_place();
        if self.restarting {
            self.updates.install_after_closing(self.info.as_ref().map(|i| tools::absolute(&i.path)));
        }
        // Give running helpers a moment to stop, so none is left behind.
        use std::sync::atomic::Ordering::Relaxed;
        if let Some(j) = &self.job {
            j.cancel.store(true, Relaxed);
        }
        if let Some(l) = &self.listener {
            l.cancel.store(true, Relaxed);
        }
        for _ in 0..40 {
            if !self.exporting() && !self.listener.as_ref().is_some_and(|l| l.working()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}
