use super::*;

impl App {
    // ---- files -------------------------------------------------------------

    pub fn open_path(&mut self, p: &Path) {
        if self.locked() {
            return;
        }
        // The files that were dropped together wait for the same answer.
        match &mut self.ask {
            Some(Ask::Script(Then::Open(more))) => return more.push(p.into()),
            Some(Ask::Renamed(_) | Ask::Moved(..) | Ask::Newer(..)) => return self.waiting.push(p.into()),
            Some(_) => return,
            None => {}
        }
        let ext = ending(p);
        let (text, font) = (TEXTS.contains(&ext.as_str()), FONTS.contains(&ext.as_str()));
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let copy = is_copy(p);
        if self.opening.is_some() && (text || font || copy) {
            return self.waiting.push(p.into());
        }
        // A transcript may also be typed before its video is there.
        if self.typed() && !font && (text || copy || self.info.is_some()) {
            self.ask = Some(Ask::Script(Then::Open(vec![p.into()])));
            return;
        }
        if text {
            self.open_transcript(p);
        } else if font {
            self.use_font(Some(tools::absolute(p)));
        } else if copy {
            self.open_copy(p);
        } else if ext == "json" {
            let Some(video) = name.strip_suffix(".cue.json").map(|v| p.with_file_name(v)) else {
                return self.fail("That is not a CUE project. Choose a video, a transcript, or a file ending in .cue.json.");
            };
            if !video.exists() {
                return self.fail(format!(
                    "These captions belong to {}, which is not beside them any more. If you renamed the video, \
                     open the video itself. CUE then offers you these captions.\n\n{}",
                    video.file_name().unwrap_or_default().to_string_lossy(),
                    p.display()
                ));
            }
            self.open_video(&video);
        } else {
            self.open_video(p);
        }
    }

    /// Chooses a font, unless its place could not be written down in a project.
    pub fn use_font(&mut self, font: Option<PathBuf>) {
        if let Some(p) = font.as_ref().filter(|p| p.to_str().is_none()) {
            return self.fail(format!(
                "CUE cannot use this font, because its name or its folder has letters that cannot be read. Rename it, then open it again.\n\n{}",
                p.display()
            ));
        }
        self.doc.style.font = font;
    }

    /// Opens a copy that CUE kept of a video's captions. The captions the
    /// video has now can be brought back with undo, and are kept as a copy too.
    pub(super) fn open_copy(&mut self, p: &Path) {
        let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let video = p.with_file_name(name.split(".cue.json.bak").next().unwrap_or_default());
        let (doc, newer) = match model::load_known(p) {
            Ok(d) => d,
            Err(e) => return self.fail(format!("The captions in this copy cannot be read.\n\n{}: {e}", p.display())),
        };
        if !self.shows(&video) {
            self.open_video(&video);
            if self.opening.is_some() {
                return self.waiting.push(p.into());
            }
            if !self.shows(&video) {
                return; // the reason is on the screen
            }
        }
        self.stop();
        self.end_tap();
        self.finish_edit();
        self.save(true);
        let project = model::project_path(&video);
        if project.is_file() && model::keep_copy(&project).is_err() {
            return self.fail("The captions of this video could not be copied, so nothing was changed. Is the drive full?");
        }
        self.let_go();
        self.doc = doc;
        self.dialog = None;
        self.ask = None;
        self.select_only(None);
        self.finish_edit();
        self.say(match newer {
            Some(v) => format!("These captions are from {name}. What only CUE {v} knows is left out."),
            None => format!("These captions are from {name}. Undo brings back the others."),
        });
    }

    /// Whether this is the video that is open.
    pub(super) fn shows(&self, video: &Path) -> bool {
        self.info.as_ref().is_some_and(|i| tools::absolute(&i.path) == tools::absolute(video))
    }

    pub fn open_video(&mut self, p: &Path) {
        self.look_at(p, false);
    }

    /// Finds out about a video on another thread. The window waits a moment for
    /// it, which is enough unless the drive is asleep or far away.
    pub(super) fn look_at(&mut self, p: &Path, sure: bool) {
        let (tx, info) = channel();
        let (path, ctx) = (p.to_path_buf(), self.ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(media::probe(&path));
            ctx.request_repaint();
        });
        if self.opening.take().is_some() {
            // What waits is for the video that nobody wants any more.
            self.waiting.clear();
        }
        match info.recv_timeout(self.patience) {
            Ok(r) => self.looked_at(p, r, sure),
            Err(_) => self.opening = Some(Opening { path: p.into(), info, sure }),
        }
    }

    pub(super) fn looked_at(&mut self, p: &Path, info: Result<VideoInfo, String>, sure: bool) {
        let info = match info {
            Ok(i) => i,
            Err(e) => return self.fail(e),
        };
        // Typed while the video took long to open.
        if self.typed() && self.info.is_some() {
            self.ask.get_or_insert(Ask::Script(Then::Open(vec![p.into()])));
            return;
        }
        if !sure {
            self.save_all();
            if self.unsaved.is_some() {
                self.ask.get_or_insert(Ask::Open(p.into()));
                return;
            }
        }
        self.show_video(info);
    }

    /// Goes on with a video that took long to open.
    pub(super) fn go_on_opening(&mut self) {
        if self.locked() || self.ask.is_some() {
            return;
        }
        let Some(o) = &self.opening else { return };
        let info = match o.info.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Ok(r) => r,
            Err(_) => Err(media::cannot_open(&o.path, "CUE made a mistake while opening it.")),
        };
        let o = self.opening.take().unwrap();
        self.looked_at(&o.path, info, o.sure);
        if !self.shows(&o.path) && !matches!(self.ask, Some(Ask::Script(_))) {
            // A copy would have CUE look for this video again, for ever.
            self.waiting.retain(|p| !is_copy(p));
        }
        self.open_waiting();
    }

    pub(super) fn open_waiting(&mut self) {
        for p in std::mem::take(&mut self.waiting) {
            self.open_path(&p);
        }
    }

    /// Ends what the mouse and the keys were doing. The captions that come now
    /// are not the ones that it was for.
    fn let_go(&mut self) {
        (self.drag, self.resize, self.typing, self.demo) = (None, None, None, None);
        self.ctx.stop_dragging();
        self.ctx.memory_mut(|m| m.focused().into_iter().for_each(|id| m.surrender_focus(id)));
    }

    pub(super) fn show_video(&mut self, mut info: VideoInfo) {
        // The look used last, but in the usual place: where the captions went
        // in another video depends on what was in that one.
        let usual = Style::for_frame(info.width, info.height);
        let style = match self.settings.style(info.width, info.height).clone() {
            Some(s) => Style { pos: usual.pos, ..s },
            None => usual,
        };
        let (censor, sound) = (self.settings.censor.clone(), self.settings.sound);
        // The newer of the two places it may have been saved in.
        let beside = model::project_path(&info.path);
        let mut both: Vec<_> = [beside.clone(), model::spare_path(&info.path)].into_iter().filter(|p| p.is_file()).collect();
        both.sort_by_key(|p| model::stamp(p).map(|s| s.0));
        let project = both.pop();
        let mut found = None;
        let mut damaged = None;
        let known_only = self.known_only.take().is_some_and(|v| v == info.path);
        let mut kept = None;
        if let Some(p) = &project {
            match model::load_known(p) {
                Ok((d, None)) => found = Some(d),
                // The next save would be the end of what this CUE leaves out.
                Ok((d, Some(_))) if known_only => match model::keep_copy(p) {
                    Ok(copy) => (found, kept) = (Some(d), Some(copy)),
                    Err(e) => {
                        return self.fail(format!("The captions could not be copied, so they were not opened. Is the drive full?\n\n{}: {e}", p.display()));
                    }
                },
                Ok((_, Some(v))) => {
                    self.ask.get_or_insert(Ask::Newer(info.path, v));
                    return;
                }
                Err(e) if e == model::NEWER => {
                    return self.fail(format!(
                        "The captions of this video were made with a newer version of CUE. Update CUE to open them. Nothing was changed.\n\n{}",
                        p.display()
                    ));
                }
                Err(e) => {
                    // Without a copy, the next save would be the end of it.
                    let Ok(backup) = model::keep_copy(p) else {
                        return self.fail(format!(
                            "This video has saved captions, but they cannot be read at the moment. Another program may be using the file. \
                             Wait a little, then open the video again.\n\n{}: {e}",
                            p.display()
                        ));
                    };
                    damaged = Some(format!(
                        "The saved captions of this video are damaged, so CUE starts without them. A copy of the file was kept.\n\n{}\n{e}",
                        backup.display()
                    ));
                }
            }
        }
        // By a wrong clock the other one may be the newer one, and the next save
        // is the end of it.
        let other = both.pop().filter(|p| model::load(p).ok() != found).and_then(|p| model::keep_copy_of(&p, &beside).ok());
        self.stop();
        self.keep_place();
        self.tap = None;
        self.tap_who = None;
        self.listener = None;
        self.select_only(None);
        self.job = None;
        self.naming = None;
        self.typed_time = None;
        self.menu = None;
        self.find = None;
        self.picture = None;
        self.t = 0.0;
        // Captions already loaded before any video belong to this one.
        let first = self.info.is_none();
        let carry = first && !self.doc.captions.is_empty();
        if !first {
            self.let_go();
            // Windows about the video before are not about this one.
            self.dialog = None;
            self.draft.clear();
            self.script.clear();
            self.parsed = Parsed::default();
        }
        // Unless it has some of its own. Then the new ones are only offered.
        let offer = first && found.is_some() && !self.parsed.lines.is_empty();
        self.writing = false;
        self.voices = Voices::Off;
        self.unsaved = None;
        self.beside = model::stamp(&beside);
        self.disk = project.and_then(|p| model::stamp(&p).map(|s| (p, s)));
        self.saved = found.clone().unwrap_or_default();
        let none = found.is_none() && damaged.is_none() && !carry && (self.parsed.lines.is_empty() || !first);
        self.doc = match found {
            Some(d) => d,
            None if carry => Doc { style, censor, sound, ..std::mem::take(&mut self.doc) },
            None => Doc { style, censor, sound, ..Default::default() },
        };
        if let Some(e) = damaged {
            // The damaged file stays as it is until there is something to save.
            if !carry {
                self.saved = self.doc.clone();
            }
            self.fail(e);
        }
        self.history.reset(&self.doc);
        self.settings.remember_video(&info.path);
        self.keep_settings();
        let ctx = self.ctx.clone();
        self.scrubber = Some(Scrubber::new(&info, move || ctx.request_repaint()));
        info.choose_sound(self.doc.sound);
        self.ready_sound(&info);
        // Long before somebody exports, or the window for that would grow under the mouse.
        self.find_cards();
        let place = self.settings.place(&info.path, info.duration);
        self.timeline = Default::default();
        let title = format!("{}  {}×{}  {}", info.path.file_name().unwrap_or_default().to_string_lossy(), info.width, info.height, ui::clock(info.duration));
        self.say(title);
        if let Some(copy) = other {
            let copy = copy.file_name().unwrap_or_default().to_string_lossy();
            self.say(format!("There were two versions of these captions. A copy of the other one was kept: {copy}"));
        }
        if let Some(copy) = kept {
            let copy = copy.file_name().unwrap_or_default().to_string_lossy();
            self.say(format!("A copy with everything from the newer CUE was kept: {copy}"));
        }
        self.info = Some(info);
        self.placed = Default::default();
        self.seek(place);
        if self.doc.captions.is_empty() || offer {
            self.dialog = Some(Dialog::Transcript);
        }
        let Some(i) = &self.info else { return };
        let only_beside = self.disk.as_ref().is_some_and(|d| d.0 == beside);
        if let Some(p) = none.then(|| model::left_behind(&i.path, i.duration)).flatten() {
            self.ask.get_or_insert(Ask::Renamed(p));
        } else if let Some((p, name)) = (none || only_beside).then(|| model::moved(&i.path, i.duration)).flatten() {
            self.ask.get_or_insert(Ask::Moved(p, name));
        }
        let files = [beside, model::spare_path(&i.path)];
        std::thread::spawn(move || files.iter().filter_map(|p| p.parent()).for_each(model::sweep));
    }

    /// Gets the sound of this video ready to be played and drawn.
    pub(super) fn ready_sound(&mut self, info: &VideoInfo) {
        self.standby = Some(Standby::new(info));
        let ctx = self.ctx.clone();
        self.wave = media::Wave::start(info, move || ctx.request_repaint());
    }

    /// Plays, shows and listens to another sound track of the video.
    pub fn choose_sound(&mut self, n: usize) {
        let Some(info) = &self.info else { return };
        let first = info.sounds().next().map(|t| t.0);
        let name = info.sound_name(n);
        self.doc.sound = Some(n).filter(|n| Some(*n) != first);
        // Whoever records the voices on a track of their own does it every time.
        self.settings.sound = self.doc.sound;
        self.keep_settings();
        self.say(format!("You hear {name}. The exported video keeps every track."));
    }

    /// The next sound track, and after the last one the first again.
    pub fn next_sound(&mut self) {
        let Some(info) = &self.info else { return };
        let all: Vec<usize> = info.sounds().map(|t| t.0).collect();
        if let Some(n) = all.iter().find(|n| **n > info.sound).or(all.first()).copied() {
            self.choose_sound(n);
        }
    }

    /// Another sound track was chosen, or that was undone.
    pub(super) fn follow_sound(&mut self) {
        let wanted = self.doc.sound;
        if !self.info.as_mut().is_some_and(|i| i.choose_sound(wanted)) {
            return;
        }
        let on = self.player.is_some() && self.tap.is_none();
        self.stop();
        if let Some(info) = self.info.clone() {
            self.ready_sound(&info);
        }
        if on {
            self.play();
        }
    }

    /// Uses the captions of a video that is gone: this is that video, under a
    /// new name.
    pub(super) fn take_over(&mut self, old: &Path) {
        let project = self.info.as_ref().map(|i| model::project_path(&i.path)).filter(|p| p.is_file());
        if project.is_some_and(|p| model::keep_copy(&p).is_err()) {
            return self.fail("The captions of this video could not be copied, so nothing was changed. Is the drive full?");
        }
        let newer = match model::load_known(old) {
            Ok((d, v)) => {
                self.doc = d;
                v
            }
            Err(e) => return self.fail(format!("These captions cannot be read.\n\n{}: {e}", old.display())),
        };
        self.let_go();
        self.history.reset(&self.doc);
        self.dialog = None;
        self.save(true);
        if self.unsaved.is_none() && self.ask.is_none() {
            // They are beside the video now, under its new name. The old file
            // is not offered again, but stays, in case it was another video.
            let _ = std::fs::rename(old, model::backup_path(old));
        }
        self.select_only(self.doc.captions.first().map(|c| c.id));
        self.reveal = true;
        self.say(match newer {
            Some(v) => format!("The captions belong to this video again. What only CUE {v} knows was left out."),
            None => "The captions belong to this video again.".into(),
        });
    }

    /// Does what was asked about, or leaves things as they are.
    pub fn answer(&mut self, yes: bool) {
        let Some(ask) = self.ask.take() else { return };
        // Another question leaves the window open, and by the time it is closed
        // nobody expects an update.
        self.restarting &= yes && matches!(ask, Ask::Close | Ask::Busy | Ask::Script(Then::Close));
        match ask {
            Ask::Open(p) if yes => self.look_at(&p, true),
            Ask::Script(then) if yes => {
                self.draft = self.script.clone();
                self.drafts += 1;
                self.parsed = Parsed::default();
                self.dialog = None;
                match then {
                    Then::Nothing => {}
                    Then::Open(files) => files.iter().for_each(|p| self.open_path(p)),
                    Then::Read(p) => self.open_transcript(&p),
                    Then::Listen => self.start_listening(true),
                    Then::Close => {
                        self.closing = true;
                        self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }
            Ask::Renamed(p) | Ask::Moved(p, _) => {
                if yes {
                    self.take_over(&p);
                }
                self.open_waiting();
            }
            Ask::Close | Ask::Busy if yes => {
                self.closing = true;
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Ask::Newer(p, _) => {
                if yes {
                    self.known_only = Some(p.clone());
                    // The other video can still be worked on until it is there.
                    self.look_at(&p, false);
                } else {
                    // What came with this video has nowhere to go.
                    self.waiting.clear();
                }
                if self.opening.is_none() {
                    self.open_waiting();
                }
            }
            Ask::Changed => self.settle(yes),
            Ask::Reset if yes => self.reset_settings(),
            _ => {}
        }
    }

    /// Two windows have different captions for this video. Goes on with one of
    /// them and keeps a copy of the other.
    pub(super) fn settle(&mut self, mine: bool) {
        let Some(info) = &self.info else { return };
        let project = self.disk.as_ref().map_or(model::project_path(&info.path), |d| d.0.clone());
        let backup = model::backup_path(&project);
        let kept =
            if mine { std::fs::copy(&project, &backup).map(|_| ()).map_err(|e| e.to_string()) } else { model::save(&self.doc, Some(info.duration), &backup) };
        let theirs = if mine { Ok(None) } else { model::load(&project).map(Some) };
        let theirs = match kept.and(theirs) {
            Ok(t) => t,
            Err(e) => {
                return self.fail(format!("The two versions could not be sorted out, so nothing was changed. CUE will ask again.\n\n{e}"));
            }
        };
        if mine {
            // Mine may be the same as when it was saved, but the file is not.
            self.saved = model::load(&project).unwrap_or_default();
        }
        let now = model::stamp(&project);
        self.saw(project, now);
        self.unsaved = None;
        if let Some(d) = theirs {
            // Its lines are not the ones that were being tapped or repeated.
            self.stop();
            self.let_go();
            self.tap = None;
            self.saved = d.clone();
            self.doc = d;
            self.select_only(None);
        }
        self.finish_edit();
        self.save(true);
        self.say(format!("A copy of the other version was kept: {}", backup.file_name().unwrap_or_default().to_string_lossy()));
    }

    /// Opens the transcript window with the captions as they are now.
    pub fn open_script(&mut self) {
        self.stop();
        self.copied = false;
        if !self.doc.captions.is_empty() {
            self.draft = transcript::write(&self.doc, transcript::Form::Text, true);
            self.drafts += 1;
            self.parsed = Parsed::default();
            self.script = self.draft.clone();
        }
        self.dialog = Some(Dialog::Transcript);
    }

    /// Closes the transcript window, but asks first if something was typed.
    pub fn close_script(&mut self) {
        if self.typed() {
            self.ask.get_or_insert(Ask::Script(Then::Nothing));
        } else {
            self.dialog = None;
        }
    }

    /// The transcript window has changes in it that were not used yet.
    pub(super) fn typed(&self) -> bool {
        self.dialog == Some(Dialog::Transcript) && self.draft.trim() != self.script.trim()
    }

    /// Writes captions from the video, but asks first if a transcript was typed.
    pub fn write_from_video(&mut self) {
        if self.typed() {
            self.ask.get_or_insert(Ask::Script(Then::Listen));
        } else {
            self.start_listening(true);
        }
    }

    /// Reads the transcript again after it was changed.
    pub fn read_draft(&mut self) {
        let friends = &self.settings;
        let people: Vec<&str> = self.doc.speakers.iter().map(|s| s.name.trim()).collect();
        self.parsed = transcript::parse_with(&self.draft, &people, &|n| friends.colour_of(n).is_some());
    }

    pub fn open_transcript(&mut self, p: &Path) {
        if self.locked() {
            return;
        }
        if self.typed() {
            self.ask.get_or_insert(Ask::Script(Then::Read(p.into())));
            return;
        }
        match std::fs::read(p) {
            Ok(b) => {
                self.stop();
                self.end_tap();
                self.copied = false;
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                if b.trim_ascii().is_empty() {
                    return self.fail(format!("There is nothing in {name}."));
                }
                self.draft = decode(&b);
                self.drafts += 1;
                self.script = self.draft.clone();
                self.read_draft();
                self.dialog = Some(Dialog::Transcript);
            }
            Err(e) => self.fail(media::cannot_open(p, &e.to_string())),
        }
    }

    pub fn use_draft(&mut self) {
        self.stop();
        self.tap = None;
        self.tap_who = None;
        self.group.clear();
        let old = std::mem::take(&mut self.doc.captions);
        let before: BTreeSet<usize> = old.iter().map(|c| c.speaker).collect();
        let people = self.doc.speakers.len();
        transcript::apply(&self.parsed, &mut self.doc);
        let same = transcript::keep_old(old, &self.parsed.lines, &mut self.doc.captions);
        self.script = self.draft.clone();
        // Drop people left over from a previous transcript, but not those who
        // were just added to this one.
        let mut keep = Vec::new();
        let speaks: BTreeSet<usize> = self.doc.captions.iter().map(|c| c.speaker).collect();
        for i in 0..self.doc.speakers.len() {
            let new = same && i < people && !before.contains(&i);
            if new || speaks.contains(&i) {
                keep.push(i);
            }
        }
        for c in &mut self.doc.captions {
            c.speaker = keep.iter().position(|&k| k == c.speaker).unwrap();
        }
        self.doc.speakers = keep.iter().map(|&k| self.doc.speakers[k].clone()).collect();
        // People who were here keep their colour. Then come the remembered
        // colours, and fresh ones for everybody else. No two are the same.
        let mut used: Vec<[u8; 3]> = Vec::new();
        let mut done = vec![false; self.doc.speakers.len()];
        for (i, s) in self.doc.speakers.iter().enumerate() {
            if before.contains(&keep[i]) || !speaks.contains(&keep[i]) {
                used.push(s.color);
                done[i] = true;
            }
        }
        for (i, s) in self.doc.speakers.iter_mut().enumerate().filter(|(i, _)| !done[*i]).collect::<Vec<_>>() {
            if let Some(c) = self.settings.colour_of(&s.name).filter(|c| !used.contains(c)) {
                s.color = c;
                used.push(c);
                done[i] = true;
            }
        }
        for (i, s) in self.doc.speakers.iter_mut().enumerate() {
            if !done[i] {
                s.color = model::free_colour(&used);
                used.push(s.color);
            }
        }
        self.selected = self.doc.captions.first().map(|c| c.id);
        self.voices = Voices::Off;
        self.dialog = Some(Dialog::Colours);
    }

    /// Opens a file window without freezing the app.
    pub fn pick(&mut self, what: impl FnOnce(rfd::FileDialog) -> Option<Picked> + Send + 'static) {
        use std::sync::atomic::Ordering;
        if self.picking.swap(true, Ordering::Relaxed) {
            return self.say("A window for choosing a file is open already. It may be behind this one.");
        }
        let mut d = self.files.clone();
        if let Some(dir) = self.info.as_ref().and_then(|i| i.path.parent()) {
            d = d.set_directory(dir);
        }
        let (tx, ctx, busy) = (self.picks.0.clone(), self.ctx.clone(), self.picking.clone());
        let video = self.info.as_ref().map(|i| i.path.clone());
        std::thread::spawn(move || {
            if let Some(p) = what(d) {
                let _ = tx.send((video, p));
            }
            busy.store(false, Ordering::Relaxed);
            ctx.request_repaint();
        });
    }

    pub fn pick_video(&mut self) {
        self.pick(|d| {
            d.add_filter("Video", &["mp4", "mov", "mkv", "avi", "webm", "m4v", "mts", "wmv"]).add_filter("All files", &["*"]).pick_file().map(Picked::Video)
        });
    }
    pub fn pick_transcript(&mut self) {
        self.pick(|d| d.add_filter("Transcript", &TEXTS).add_filter("All files", &["*"]).pick_file().map(Picked::Transcript));
    }
    pub fn pick_font(&mut self) {
        self.pick(|d| d.add_filter("Font", &["ttf", "otf", "ttc", "otc"]).pick_file().map(Picked::Font));
    }
    /// Remembers the font for next time, unless it came with CUE.
    pub fn close_fonts(&mut self) {
        self.fonts.open = false;
        if let Some(font) = self.doc.style.font.clone().filter(|_| self.font_note.is_none()) {
            if !crate::font::INCLUDED.iter().any(|i| Path::new(i.1) == font) {
                let title = |f: &crate::fonts::Family| f.faces.iter().position(|x| x.font == font).map(|i| f.title(i));
                let name = self.fonts.family(&font).and_then(title).unwrap_or(self.font.family.clone());
                self.settings.remember_font(name, font);
                self.keep_settings();
            }
        }
    }

    pub fn pick_words(&mut self, form: transcript::Form) {
        let Some(info) = &self.info else { return };
        let stem = info.path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let ext = form.extension();
        let name = if ext == "txt" { format!("{stem} transcript.txt") } else { format!("{stem}.{ext}") };
        self.pick(move |d| {
            let p = d.add_filter("Transcript", &[ext]).set_file_name(name).save_file()?;
            Some(Picked::Words(form, chosen_path(p, ext)))
        });
    }

    pub fn export_words(&mut self, form: transcript::Form, path: &Path) {
        self.finish_edit();
        let text = transcript::write(&self.doc.shown(), form, !self.settings.hide_names);
        match model::write_whole(path, text.as_bytes()) {
            Ok(()) => {
                self.dialog = None;
                self.say(format!("Saved {}.", path.file_name().unwrap_or_default().to_string_lossy()));
            }
            Err(e) => self.fail(format!(
                "The transcript could not be saved there. Choose another folder, or check that the drive is not full.\n\n{}: {e}",
                path.display()
            )),
        }
    }

    pub fn pick_export(&mut self, kind: export::Kind) {
        let Some(info) = &self.info else { return };
        let suggested = kind.suggested_path(&info.path);
        self.pick(move |d| {
            let name = suggested.file_name()?.to_string_lossy().into_owned();
            let p = d.add_filter("Video", &[kind.extension()]).set_file_name(name).save_file()?;
            Some(Picked::Export(kind, chosen_path(p, kind.extension())))
        });
    }

    /// Opens the export window.
    pub fn open_export(&mut self) {
        if !self.doc.captions.iter().any(|c| c.span().is_some()) {
            return self.say("There is no caption with a time yet.");
        }
        self.stop();
        self.finish_edit();
        self.job = None;
        self.find_cards();
        self.dialog = Some(Dialog::Export);
    }

    /// Captions that the finished video will not show, and why.
    pub fn hidden(&self) -> Vec<(u64, &'static str)> {
        let end = self.duration();
        let why = |c: &Caption| match (c.span(), c.text.trim().is_empty()) {
            (None, _) => Some("no time"),
            (_, true) => Some("no words"),
            (Some((a, _)), _) if a >= end => Some("after the end"),
            _ => None,
        };
        self.doc.captions.iter().filter_map(|c| Some((c.id, why(c)?))).collect()
    }

    pub fn start_export(&mut self, kind: export::Kind, path: &Path) {
        self.stop();
        self.finish_edit();
        if let Some(info) = &self.info {
            let ctx = self.ctx.clone();
            self.job = Some(export::start(&self.doc, &self.font, info, kind, path, move || ctx.request_repaint()));
            self.dialog = Some(Dialog::Export);
        }
    }

    pub fn exporting(&self) -> bool {
        self.job.as_ref().is_some_and(|j| matches!(j.state(), State::Running(_)))
    }

    /// Finds out once, in the background, which graphics card can export.
    pub fn find_cards(&self) {
        static ONCE: std::sync::Once = std::sync::Once::new();
        let (cell, ctx) = (self.cards.clone(), self.ctx.clone());
        ONCE.call_once(|| {
            std::thread::spawn(move || {
                let _ = cell.set([export::Format::H264, export::Format::H265].map(export::Card::find));
                ctx.request_repaint();
            });
        });
    }
}
