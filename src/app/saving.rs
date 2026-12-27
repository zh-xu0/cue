use super::*;

impl App {
    // ---- history and saving --------------------------------------------------

    pub(super) fn finish_edit(&mut self) {
        if self.tap.is_none() && self.doc != *self.history.current() {
            // Up and Down go through the captions as they are spoken.
            let order = |d: &Doc| d.captions.iter().map(|c| c.id).collect::<Vec<_>>();
            let before = order(&self.doc);
            self.doc.sort_by_time();
            self.reveal |= order(&self.doc) != before;
        }
        let (look, censor) = (self.history.current().style.clone(), self.history.current().censor.clone());
        let people = self.history.current().speakers.clone();
        if !self.history.commit(&self.doc) {
            return;
        }
        // Names that were typed or given a colour here. Those from a new
        // transcript count only once the window about them is closed.
        if self.dialog.is_none() && people.len() == self.doc.speakers.len() {
            for (s, _) in self.doc.speakers.iter().zip(&people).filter(|(a, b)| (&a.name, a.color) != (&b.name, b.color)) {
                self.settings.remember_friend(&s.name, s.color);
            }
        }
        self.remember_look(&look, &censor);
        self.keep_settings();
        self.save(!model::busy());
    }

    /// The next video of this shape starts with the same look, if it changed.
    /// Only the place of the captions is not used again. And the next one of any
    /// shape hides the same words.
    pub(super) fn remember_look(&mut self, before: &Style, censor: &Censor) {
        if self.doc.censor != *censor {
            self.settings.censor = self.doc.censor.clone();
        }
        if let (true, Some(i)) = (self.doc.style != *before, &self.info) {
            *self.settings.style(i.width, i.height) = Some(self.doc.style.clone());
        }
    }

    /// Remembers everyone in this video for the next one.
    pub fn remember_people(&mut self) {
        for s in &self.doc.speakers {
            self.settings.remember_friend(&s.name, s.color);
        }
        self.keep_settings();
    }

    /// Whether another CUE window saved something else for this video. Fails
    /// if that cannot be known, because the file cannot be read.
    pub(super) fn changed_elsewhere(&mut self, beside: &Path) -> Result<bool, String> {
        let there = model::stamp(beside);
        let (path, seen) = match self.disk.clone() {
            // This window saves elsewhere, and another one beside the video again.
            Some((p, _)) if p != beside && there.is_some() && there != self.beside => (beside.to_path_buf(), self.beside),
            Some((p, seen)) => (p, Some(seen)),
            None => (beside.to_path_buf(), None),
        };
        let now = model::stamp(&path);
        if now.is_none() || seen == now {
            return Ok(false);
        }
        // The date alone may change, for example when a folder is synchronised.
        std::fs::File::open(&path).map_err(|e| e.to_string())?;
        let Ok(there) = model::load(&path) else {
            // Damaged, or from a newer CUE. This window has all the captions, so
            // it goes on, but nothing is thrown away.
            let copy = model::keep_copy(&path).map_err(|e| e.to_string())?;
            let copy = copy.file_name().unwrap_or_default().to_string_lossy();
            self.say(format!("Something else changed the saved captions. A copy was kept: {copy}"));
            return Ok(false);
        };
        let mut mine = self.saved.clone();
        mine.tidy();
        let same = there == mine;
        // The question is about the file that is different.
        self.saw(path, if same { now } else { seen });
        Ok(!same)
    }

    /// Remembers which project file this window uses, and how it saw it last.
    pub(super) fn saw(&mut self, path: PathBuf, stamp: Option<model::Stamp>) {
        if self.info.as_ref().is_some_and(|i| model::project_path(&i.path) == path) {
            self.beside = stamp;
        }
        self.disk = stamp.map(|s| (path, s));
    }

    /// Saves at once, because somebody asked for it.
    pub fn save_now(&mut self) {
        self.save_all();
        if self.unsaved.is_none() {
            self.say("Saved. CUE also saves by itself.");
        }
    }

    /// Saves everything, also a time that is still being typed, and waits until
    /// it is on the drive.
    pub(super) fn save_all(&mut self) {
        self.finish_typed_time();
        self.finish_edit();
        self.save(true);
        self.secure();
    }

    /// Waits until what was saved is really on the drive.
    pub(super) fn secure(&self) {
        if let Some((path, _)) = &self.disk {
            model::flush(path);
        }
    }

    /// Writes the project beside the video, or else in CUE's own folder.
    /// Returns where, or None if a file is in the way that cannot be read.
    pub(super) fn write(&mut self, beside: &Path, spare: &Path) -> Result<Option<PathBuf>, String> {
        let Some((video, length)) = self.info.as_ref().map(|i| (i.path.clone(), Some(i.duration))) else { return Ok(None) };
        let elsewhere = |doc: &Doc, e: String| model::save_spare(doc, length, &video).map_err(|_| e);
        match self.changed_elsewhere(beside) {
            Ok(false) => {}
            Ok(true) => {
                self.ask = Some(Ask::Changed);
                return Err("Another CUE window changed these captions too.".into());
            }
            Err(e) => return elsewhere(&self.doc, e).map(|()| None),
        }
        match model::save(&self.doc, length, beside) {
            Ok(()) => {
                // An older one must not come back one day.
                let _ = std::fs::remove_file(spare);
                Ok(Some(beside.into()))
            }
            Err(e) => elsewhere(&self.doc, e).map(|()| Some(spare.into())),
        }
    }

    /// Saves the project if it changed. Unless it is urgent, or the last try
    /// failed, this waits a little, so typing is not saved letter by letter.
    pub(super) fn save(&mut self, now: bool) {
        let Some(info) = &self.info else { return };
        if self.ask == Some(Ask::Changed) {
            return;
        }
        let since = self.save_tried.elapsed();
        if !now && (since < SAVE || model::busy()) {
            if self.doc != self.saved {
                // Also if nothing else happens until then.
                self.ctx.request_repaint_after(SAVE.saturating_sub(since).max(Duration::from_millis(100)));
            }
            return;
        }
        self.save_tried = Instant::now();
        if self.doc == self.saved && self.unsaved.is_none() {
            return;
        }
        let (beside, spare) = (model::project_path(&info.path), model::spare_path(&info.path));
        if self.doc.captions.is_empty() && !beside.is_file() && !spare.is_file() {
            return;
        }
        match self.write(&beside, &spare) {
            Ok(path) => {
                if let Some(path) = path {
                    std::thread::spawn({
                        let path = path.clone();
                        move || model::flush(&path)
                    });
                    if path == spare && self.disk.as_ref().is_none_or(|d| d.0 != spare) {
                        self.say("CUE cannot write beside this video, so the captions are kept in its own folder.");
                    }
                    let now = model::stamp(&path);
                    self.saw(path, now);
                }
                self.saved = self.doc.clone();
                self.unsaved = None;
            }
            Err(e) => {
                self.unsaved = Some(e);
                self.ctx.request_repaint_after(SAVE);
            }
        }
    }

    pub fn undo(&mut self, redo: bool) {
        self.finish_edit();
        let (old, look, censor) = (self.doc.captions.clone(), self.doc.style.clone(), self.doc.censor.clone());
        let changed = if redo { self.history.redo(&mut self.doc) } else { self.history.undo(&mut self.doc) };
        if changed {
            self.tap = None;
            self.looping = None;
            self.remember_look(&look, &censor);
            self.keep_settings();
            self.tap_who = self.tap_who.filter(|w| *w < self.doc.speakers.len());
            // Go to what changed, or to the neighbour of what is gone.
            let new = &self.doc.captions;
            let before: HashMap<u64, &Caption> = old.iter().map(|c| (c.id, c)).collect();
            let after: BTreeSet<u64> = new.iter().map(|c| c.id).collect();
            let changed: Vec<&Caption> = new.iter().filter(|c| before.get(&c.id) != Some(c)).collect();
            let gone = |c: &&Caption| !after.contains(&c.id);
            let one = changed.iter().find(|c| Some(c.id) == self.selected).or(changed.first());
            let hit = one.copied().or_else(|| new.get(old.iter().position(|c| gone(&c))?).or(new.last()));
            let here = |c: &Caption| c.span().is_some_and(|(a, b)| a <= self.t && self.t < b);
            let seen = changed.iter().copied().chain(old.iter().filter(gone)).chain(hit).any(here);
            if let Some((id, timed)) = hit.map(|c| (c.id, c.span().is_some())) {
                // Several that were chosen together stay so, to try again.
                if self.chosen().len() < 2 || !self.group.contains(&id) {
                    self.select_only(Some(id));
                }
                self.reveal = true;
                self.aim_here();
                // Nothing may change where nobody can see it.
                if timed && !seen && self.player.is_none() {
                    let one = self.selected;
                    self.select(id, true);
                    self.selected = one;
                }
            }
            self.group.retain(|id| self.doc.captions.iter().any(|c| c.id == *id));
            if self.selected.is_some_and(|id| self.caption(id).is_none()) {
                self.select_only(None);
            }
            // A size of its own may have come or gone.
            self.scope = self.selected.map_or(self.wanted_scope, |id| self.scope_of(id));
            self.save(true);
        }
    }
}
