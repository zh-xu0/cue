use super::*;

/// Whether exactly these keys were pressed. `again` also counts how they repeat
/// while they are held.
pub(super) fn take(ctx: &egui::Context, m: Modifiers, k: Key, again: bool) -> bool {
    ctx.input_mut(|i| {
        let mut hit = false;
        i.events.retain(|e| match e {
            egui::Event::Key { key, physical_key, pressed: true, repeat, modifiers: o }
                if (*key == k || digit(key, physical_key) == Some(k)) && (o.command, o.shift, o.alt) == (m.command, m.shift, m.alt) =>
            {
                hit |= again || !repeat;
                false
            }
            _ => true,
        });
        hit
    })
}

/// The digits by their place, as some keyboards have other signs there. But on
/// the number pad they can also mean something else.
fn digit(key: &Key, place: &Option<Key>) -> Option<Key> {
    let place = place.filter(|_| !matches!(key, Key::PageUp | Key::PageDown | Key::Insert));
    [Some(*key), place].into_iter().flatten().find(|k| DIGITS.contains(k))
}

impl App {
    /// Keys that come with the same picture are done as they were pressed, one
    /// with each picture. A key that is held does not have to catch up.
    fn one_by_one(&mut self) {
        let menu = egui::Popup::is_any_open(&self.ctx) || self.ctx.text_edit_focused();
        let all = menu || self.tap.is_some() || self.dialog.is_some() || self.error.is_some() || self.ask.is_some();
        let late = &mut self.late;
        self.ctx.input_mut(|i| {
            late.append(&mut i.events);
            std::mem::swap(late, &mut i.events);
            let mut first = None;
            let second = i.events.iter().position(|e| {
                let press = match e {
                    egui::Event::Key { pressed, repeat, .. } => *pressed && !repeat,
                    egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_) | egui::Event::PasteImage(_) => first != Some(e),
                    _ => false,
                };
                press && first.replace(e).is_some()
            });
            if let Some(n) = second.filter(|_| !all) {
                *late = i.events.split_off(n);
            }
        });
        if !self.late.is_empty() {
            self.ctx.request_repaint();
        }
    }

    /// The keys that the menu of a caption shows also work while it is open.
    fn menu_keys(&self) {
        let shown = |e: &egui::Event| match e {
            egui::Event::Key { key, physical_key, pressed: true, repeat: false, modifiers } if modifiers.is_none() => {
                [Key::R, Key::Enter, Key::S, Key::M, Key::H, Key::E, Key::Delete].contains(key) || digit(key, physical_key).is_some_and(|k| k != Key::Num0)
            }
            egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_) => true,
            _ => false,
        };
        if ui::panels::menu_open(&self.ctx) && self.ctx.input(|i| i.events.iter().any(shown)) {
            egui::Popup::close_all(&self.ctx);
        }
    }

    pub(super) fn keys(&mut self) {
        self.one_by_one();
        let (mut cut, mut copy, mut paste) = (false, false, false);
        self.ctx.input(|i| {
            self.cutting &= i.focused;
            self.pasting &= i.focused;
            for e in &i.events {
                // These come again and again while the keys are held.
                let first = |held: &mut bool| !std::mem::replace(held, true);
                match e {
                    egui::Event::Copy => copy = true,
                    egui::Event::Cut => cut |= first(&mut self.cutting),
                    egui::Event::Paste(_) | egui::Event::PasteImage(_) => paste |= first(&mut self.pasting),
                    egui::Event::Key { pressed: false, .. } => (self.cutting, self.pasting) = (false, false),
                    egui::Event::Key { key: Key::Tab, pressed: true, .. } => self.tabbed = true,
                    egui::Event::PointerButton { pressed: true, .. } => self.tabbed = false,
                    _ => {}
                }
            }
            self.nudged &= i.modifiers.alt;
        });
        // The control that was reached with Tab has these keys to itself.
        let taken = self.tabbed && self.tap.is_none() && self.ctx.memory(|m| m.focused().is_some());
        if !taken {
            self.menu_keys();
        }
        let ctx = self.ctx.clone();
        // Once however long they are held, except for those that go on.
        let take = |m: Modifiers, k: Key, again: bool| take(&ctx, m, k, again);
        let free = self.error.is_none() && self.ask.is_none() && self.tap.is_none() && self.listener.is_none() && !self.exporting();
        if free && take(Modifiers::NONE, Key::F1, false) {
            match self.dialog {
                None => {
                    self.stop();
                    egui::Popup::close_all(&ctx);
                    self.dialog = Some(Dialog::Shortcuts);
                }
                Some(Dialog::Shortcuts) => self.dialog = None,
                _ => {}
            }
        }
        let ctrl = |k| take(Modifiers::COMMAND, k, false);
        let open = free && self.dialog.is_none() && self.ask.is_none();
        if open && ctrl(Key::O) {
            egui::Popup::close_all(&ctx);
            self.pick_video();
        }
        if self.info.is_none() {
            return;
        }
        if open {
            let (find, save, export) = (ctrl(Key::F) | ctrl(Key::H), ctrl(Key::S), ctrl(Key::E));
            if find && self.doc.captions.is_empty() {
                self.say("There are no captions yet.");
            } else if find {
                self.find.get_or_insert_default().focus = true;
            }
            if save {
                self.save_now();
            }
            if export {
                self.open_export();
            }
            let (next, before) = (take(Modifiers::NONE, Key::F3, true), take(Modifiers::SHIFT, Key::F3, true));
            if next || before {
                self.find_next(before);
            }
            if find || export || next || before {
                egui::Popup::close_all(&ctx);
            }
        }
        // These also work while a caption is being typed in.
        if open && !egui::Popup::is_any_open(&self.ctx) && self.tap.is_none() {
            let (hear, split) = (ctrl(Key::Space), ctrl(Key::B));
            if hear {
                self.hear();
            }
            match (split, self.ctx.text_edit_focused()) {
                (true, true) => self.split_at_cursor(),
                (true, false) => self.split(),
                _ => {}
            }
            for (k, back) in [(Key::ArrowUp, true), (Key::ArrowDown, false)] {
                if take(Modifiers::COMMAND, k, true) {
                    self.fix_next_typed(back);
                }
            }
        }
        // Open menus use the keys themselves.
        if self.ctx.text_edit_focused() || egui::Popup::is_any_open(&self.ctx) {
            return;
        }
        // Take Space out of the input first, or it would also press a focused button.
        let mut space = Vec::new();
        self.ctx.input_mut(|i| {
            i.events.retain(|e| match e {
                egui::Event::Key { key: Key::Space, pressed, repeat, .. } if !taken => {
                    if !repeat {
                        space.push(*pressed);
                    }
                    false
                }
                _ => true,
            });
        });
        if self.dialog.is_some() || self.error.is_some() || self.ask.is_some() {
            return;
        }
        let hit = |k| take(Modifiers::NONE, k, false);
        let arrow = |m, k| !taken && take(m, k, true);
        if self.tap.is_some() {
            let (esc, back, p, skip) = (hit(Key::Escape), hit(Key::Backspace), hit(Key::P), hit(Key::ArrowDown));
            let earlier = hit(Key::ArrowLeft);
            for down in space {
                self.tap_key(down);
            }
            if back {
                self.tap_back();
            }
            if skip {
                self.tap_skip();
            }
            if earlier {
                self.tap_earlier();
            }
            if p {
                self.toggle_play();
            }
            if esc {
                self.end_tap();
            }
            return;
        }
        let (del, i, o) = (hit(Key::Delete) | hit(Key::Backspace), hit(Key::I), hit(Key::O));
        let (add, home, end) = (hit(Key::N), hit(Key::Home), hit(Key::End));
        let (split, merge, again) = (hit(Key::S), hit(Key::M), hit(Key::L));
        let (hear, shout, guide, play, shake) = (hit(Key::R), hit(Key::H), hit(Key::G), hit(Key::K), hit(Key::E));
        let esc = hit(Key::Escape);
        let enter = !taken && hit(Key::Enter);
        let shift = |k| arrow(Modifiers::SHIFT, k);
        let (back, ahead, more_up, more_down) = (shift(Key::ArrowLeft), shift(Key::ArrowRight), shift(Key::ArrowUp), shift(Key::ArrowDown));
        let plain = |k| arrow(Modifiers::NONE, k);
        let (left, right, up, down) = (plain(Key::ArrowLeft), plain(Key::ArrowRight), plain(Key::ArrowUp), plain(Key::ArrowDown));
        for (m, n) in [(Modifiers::ALT, 1.0), (Modifiers::ALT | Modifiers::SHIFT, 10.0)] {
            for (k, by) in [(Key::ArrowLeft, -n), (Key::ArrowRight, n)] {
                if take(m, k, true) {
                    self.nudge(by);
                }
            }
        }
        let (to_start, to_end) = (take(Modifiers::SHIFT, Key::I, false), take(Modifiers::SHIFT, Key::O, false));
        let cmd = |k| take(Modifiers::COMMAND, k, true);
        let cmd_shift = |k| take(Modifiers::COMMAND | Modifiers::SHIFT, k, true);
        let redo = cmd_shift(Key::Z) | cmd(Key::Y);
        let undo = cmd(Key::Z);
        let all = cmd(Key::A);
        // The plus key needs Shift on some keyboards.
        let zoom_in = cmd(Key::Plus) | cmd(Key::Equals) | cmd_shift(Key::Plus) | cmd_shift(Key::Equals);
        let (zoom_out, fit) = (cmd(Key::Minus), cmd(Key::Num0));
        let person = DIGITS.into_iter().skip(1).position(|k| hit(k) | take(Modifiers::SHIFT, k, false));
        if person.is_some() || enter || del || merge || shout || shake {
            self.aim();
        }
        if let Some(k) = person {
            self.assign(k);
        }
        if space.contains(&true) || play {
            self.toggle_play();
        }
        if hear {
            self.hear();
        }
        if shout {
            self.shout();
        }
        if shake {
            self.shake();
        }
        if guide {
            self.guide();
        }
        if let Some(id) = enter.then(|| self.needed()).flatten() {
            self.edit(id);
        }
        if del && self.needed().is_some() {
            self.delete_selected();
        }
        if let Some(id) = (to_start || to_end).then(|| self.needed()).flatten() {
            match self.caption(id).and_then(|c| c.span()) {
                Some((a, b)) => self.seek(if to_start { a } else { b }),
                None => self.say("This caption has no time yet."),
            }
        }
        if i || o {
            self.set_edge(i);
        }
        if split {
            self.split();
        }
        if merge {
            self.merge();
        }
        if again {
            self.toggle_loop();
        }
        if all {
            self.choose_all();
        }
        if copy || cut {
            self.copy(cut);
        }
        if paste {
            self.paste();
        }
        if add {
            self.add_caption();
        }
        if home || end {
            self.stop();
            self.seek(if home { 0.0 } else { self.duration() });
        }
        if zoom_in || zoom_out {
            ui::timeline::zoom(self, if zoom_in { 1.6 } else { 1.0 / 1.6 });
        }
        if fit {
            self.timeline.fit();
        }
        if more_up || more_down {
            self.extend(more_down);
        }
        if esc && (ui::timeline::cancel(self) || ui::preview::cancel(self)) {
            return;
        }
        if esc {
            // One thing at a time.
            let left = ui::dialogs::was_typing(&self.ctx);
            let video = self.typing.as_ref().map(|t| ui::typing::field(t.id));
            if left.is_some() && (left == video || left == self.text_box.map(|b| b.0)) {
                // It has left the text of a caption.
            } else if self.looping.is_some() {
                self.stop();
            } else if self.effect_list.take().is_some() {
                // Only the list of effects is closed.
            } else if self.fonts.open {
                self.close_fonts();
            } else if self.find.take().is_some() || left.is_some() {
                // Only the boxes for finding are closed, or a text box is left.
            } else if self.chosen().len() > 1 {
                self.group.clear();
            } else {
                self.select_only(None);
            }
        }
        if left || right {
            // A single frame can only be seen while the video stands still.
            self.stop();
            let step = self.info.as_ref().map_or(0.033, |i| 1.0 / i.pictures());
            self.seek(self.t + if right { step } else { -step });
        }
        if back || ahead {
            self.seek(self.t + if ahead { 1.0 } else { -1.0 });
        }
        if up || down {
            let n = self.doc.captions.len();
            let at = self.selected.and_then(|id| self.doc.captions.iter().position(|c| c.id == id));
            let to = match at {
                Some(k) if down => (k + 1).min(n.saturating_sub(1)),
                Some(k) => k.saturating_sub(1),
                None => 0,
            };
            self.group.clear();
            self.once = None;
            if let Some(id) = self.doc.captions.get(to).map(|c| c.id) {
                self.select(id, true);
                self.reveal = true;
            }
        }
        if undo || redo {
            self.undo(redo);
        }
    }

    pub fn tap_key(&mut self, down: bool) {
        // A line that is being held ends where the video stopped.
        let held = self.tap.as_ref().is_some_and(|t| t.pressed.is_some());
        if self.player.is_none() && !(held && !down) {
            if down {
                self.message_at = None;
                self.play(); // the first press only starts the video
            }
            return;
        }
        let Some(tap) = &mut self.tap else { return };
        if down {
            tap.press(self.t);
        } else {
            tap.release(self.t, self.speed, &mut self.doc);
        }
        self.selected = tap.current().or(self.selected);
        self.reveal = true;
        if tap.current().is_none() {
            self.end_tap();
        }
    }

    pub fn tap_back(&mut self) {
        if let Some(tap) = &mut self.tap {
            let t = tap.back(&mut self.doc);
            self.selected = tap.current();
            self.reveal = true;
            if let Some(t) = t {
                self.seek(t);
            }
        }
    }

    /// Hears the last two seconds again, for a line whose start was missed.
    pub fn tap_earlier(&mut self) {
        if let Some(tap) = &mut self.tap {
            tap.pressed = None;
            self.seek(self.t - 2.0);
        }
    }

    /// Leaves a line as it is and goes on to the next one.
    pub fn tap_skip(&mut self) {
        let Some(tap) = &mut self.tap else { return };
        tap.skip(&self.doc);
        self.selected = tap.current().or(self.selected);
        self.reveal = true;
        if tap.current().is_none() {
            self.end_tap();
        }
    }
}
