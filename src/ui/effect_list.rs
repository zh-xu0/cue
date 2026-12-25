//! The effects of the captions, each with its own sliders, and the list to
//! choose one from. Like the fonts, each name shows what it does.
use super::icons::Icon;
use super::widgets::*;
use super::*;
use crate::app::Tab;
use crate::effect::{Effect, Kind, Look, MOST, PIVOT};
use eframe::egui::{epaint::TextShape, Shape};

/// Whose effects are changed.
#[derive(Clone, Copy, Debug, Hash, PartialEq)]
pub enum Of {
    All,
    /// Only the chosen captions, on top of those of all.
    Chosen,
}

/// An effect is being chosen from the list.
pub struct Picking {
    of: Of,
    /// The one that is replaced. None adds one.
    slot: Option<usize>,
    ids: Vec<u64>,
    /// When the list was opened: the first beat.
    since: f64,
}

const ROW: f32 = 47.0;
/// All names move to the same beat, this many seconds long, or the list would
/// look restless.
const BEAT: f64 = 1.2;
const ADDED: &str = "effect added";

impl Picking {
    /// Whether the list still belongs to what is on the panel.
    pub fn fits(&self, app: &App) -> bool {
        match self.of {
            Of::All => app.tab == Tab::Style,
            Of::Chosen => app.tab == Tab::Caption && app.chosen() == self.ids,
        }
    }
}

/// The effects, and a button to add one.
pub fn cards(app: &mut App, ui: &mut egui::Ui, of: Of) {
    let all = match of {
        Of::All => Some(app.doc.style.effects.clone()),
        Of::Chosen => app.own_effects(),
    };
    let mut pick = None;
    if all.is_none() {
        note(ui, "These captions have different effects. One that you add goes to all of them.");
    }
    let all = all.unwrap_or_default();
    for (i, e) in all.iter().enumerate() {
        ui.push_id((of, i), |ui| {
            if i > 0 {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 7.0), Sense::hover());
                ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0, line()));
            }
            let name = e.kind.name();
            ui.horizontal(|ui| {
                let b = egui::Button::new(name).truncate().min_size(vec2(ui.available_width() - 40.0, 26.0));
                if ui.add(b).on_hover_text("Choose another effect").clicked() {
                    pick = Some(Some(i));
                }
                if icon_button(ui, Icon::Close, &format!("Remove {name}")).clicked() {
                    app.change_effects(of, true, |all| {
                        all.remove(i);
                    });
                }
            });
            let mut new = *e;
            let (amount, pace) = e.kind.settings();
            for (s, v) in amount.iter().zip([&mut new.amount]).chain([(&pace, &mut new.pace)]) {
                labelled(ui, s.name, |ui| {
                    if let Some(x) = whole(ui, &format!("{name}: {}", s.name), *v, s.from, s.to, s.unit) {
                        *v = x;
                    }
                });
            }
            if new != *e {
                app.change_effects(of, false, |all| all[i] = new);
            }
        });
    }
    if all.len() < MOST {
        let tip = match of {
            Of::All => "One more, on top of the others",
            Of::Chosen => "Only for what is chosen here, on top of the effects of all captions (Style)",
        };
        let b = ui.add(plain("+ Add effect")).on_hover_text(tip);
        if named(b, "Add effect").clicked() {
            pick = Some(None);
        }
    }
    // What was just chosen is the last one, and has to be seen with its sliders.
    if ui.data_mut(|d| d.remove_temp::<bool>(Id::unique(ADDED))).is_some() {
        ui.scroll_to_rect(ui.min_rect().with_min_y(ui.min_rect().bottom() - 150.0), None);
    }
    if let Some(slot) = pick {
        app.effect_list = Some(Picking { of, slot, ids: app.chosen(), since: ui.input(|i| i.time) });
    }
}

/// The list to choose from, in place of the panel.
pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let Some(p) = &app.effect_list else { return };
    let (of, slot, since) = (p.of, p.slot, p.since);
    let now = match of {
        Of::All => Some(app.doc.style.effects.clone()),
        Of::Chosen => app.own_effects(),
    };
    let now = slot.and_then(|i| now?.get(i).map(|e| e.kind));
    let (mut close, mut pick) = (false, None);
    ui.horizontal(|ui| {
        ui.allocate_ui(vec2(ui.available_width() - 40.0, 32.0), |ui| {
            ui.set_width(ui.available_width());
            small_heading(ui, if now.is_some() { "Choose another effect" } else { "Choose an effect to add" });
        });
        close = icon_button(ui, Icon::Close, "Close the list of effects (Esc)").clicked();
    });
    ui.spacing_mut().item_spacing.y = 0.0;
    let at = ui.input(|i| i.time) - since;
    egui::ScrollArea::vertical().id_salt("effects").auto_shrink([false, false]).show(ui, |ui| {
        for (title, kinds) in Kind::ALL {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 31.0), Sense::hover());
            ui.painter().text(r.left_bottom() + vec2(4.0, -7.0), egui::Align2::LEFT_BOTTOM, title, FontId::new(12.5, bold_family()), accent_text());
            for kind in kinds {
                let on = now == Some(*kind);
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, kind.name()));
                let area = r.shrink2(vec2(2.0, 1.0));
                if on || resp.hovered() || resp.has_focus() {
                    ui.painter().rect_filled(area, 10.0, if on { picked() } else { card_fill() });
                }
                focus_ring(ui, &resp, area.shrink(1.0), 9.0);
                let p = ui.painter_at(area);
                sample(&p, r.left_top() + vec2(12.0, 16.0), *kind, at);
                short_line(&p, r.left_top() + vec2(12.0, 34.0), kind.about(), FontId::proportional(12.5), muted(), r.width() - 24.0);
                if resp.clicked() {
                    pick = Some(*kind);
                }
            }
        }
        follow_focus(ui);
    });
    ui.ctx().request_repaint();
    if let Some(kind) = pick {
        app.change_effects(of, true, |all| match slot.filter(|i| *i < all.len()) {
            // Its sliders stay if it is the same one again.
            Some(i) if all[i].kind == kind => {}
            Some(i) => all[i] = Effect::new(kind),
            None => all.push(Effect::new(kind)),
        });
        if slot.is_none() {
            ui.data_mut(|d| d.insert_temp(Id::unique(ADDED), true));
        }
    }
    if close || pick.is_some() {
        app.effect_list = None;
    }
}

/// What an effect looks like in the list. Those that come in begin together and
/// arrive together, and what goes is gone when they begin again.
fn on_the_beat(kind: Kind, width: f32, fs: f32, at: f64) -> Look {
    let (usual, at) = (Effect::new(kind), at.max(0.0) % BEAT);
    let beat = BEAT as f32;
    let (pace, secs, at) = match kind {
        // Leans to both sides once.
        Kind::Sway => (100.0 / beat, 2.0 * BEAT, at),
        // Beats twice, the first time with the others.
        Kind::Pulse => (130.0 / beat, 3.0 * BEAT, at + 0.138),
        // A short shiver, and then a rest.
        Kind::Shake => (usual.pace, BEAT / 2.0, at),
        _ => (300.0, BEAT, at),
    };
    crate::effect::motion(&[Effect { pace, ..usual }], width, fs, secs).at(at)
}

/// The name of an effect, which moves like a caption that has it.
fn sample(p: &egui::Painter, left: egui::Pos2, kind: Kind, at: f64) {
    let galley = p.layout_no_wrap(kind.name().into(), FontId::new(15.0, bold_family()), text());
    let (size, fs) = (galley.size(), galley.size().y);
    let look = on_the_beat(kind, size.x, fs, at);
    let middle = left + vec2(size.x / 2.0, look.below);
    let mut name = TextShape::new(egui::Pos2::ZERO, galley, text());
    name.transform(egui::emath::TSTransform::from_scaling(look.scale));
    // Around the same point as a caption.
    let turn = egui::emath::Rot2::from_angle(look.turn.to_radians());
    let pivot = left + vec2(size.x / 2.0, PIVOT * fs);
    name.pos = pivot + turn * (middle - size * look.scale / 2.0 - pivot);
    p.add(Shape::Text(name.with_angle(turn.angle()).with_opacity_factor(look.opacity)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_names_in_the_list_move_together() {
        let look = |kind: Kind, at: f64| on_the_beat(kind, 60.0, 20.0, at);
        for beat in [0.0, BEAT, 7.0 * BEAT] {
            for kind in Kind::ALL.iter().flat_map(|g| g.1).copied() {
                // Those that come in are all on their way, and then all there.
                let (early, there, last) = (look(kind, beat + 0.05), look(kind, beat + 0.31), look(kind, beat + BEAT - 0.01));
                assert!(!kind.comes_in() || early != Look::STILL && there == Look::STILL && last == Look::STILL, "{kind:?}");
            }
            assert!(look(Kind::FadeOut, beat + 0.8) == Look::STILL && look(Kind::FadeOut, beat + BEAT - 0.01).opacity < 0.05);
            // The heart beats at the start and in the middle.
            assert!([0.11, 0.71].iter().all(|t| look(Kind::Pulse, beat + t).scale > 1.12) && look(Kind::Pulse, beat + 0.5).scale < 1.01);
            assert!(look(Kind::Shake, beat + 0.1).turn != 0.0 && look(Kind::Shake, beat + 0.9) == Look::STILL);
            // Swaying goes on evenly from one beat to the next.
            let (before, after) = (look(Kind::Sway, beat + BEAT - 0.01).turn, look(Kind::Sway, beat + BEAT + 0.01).turn);
            assert!((before - after).abs() < 1.0 && look(Kind::Sway, beat + 0.3).turn > 3.0 && look(Kind::Sway, beat + 0.9).turn < -3.0);
        }
    }
}
