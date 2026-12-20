//! Cuts tab: the active scene's cuts (switch to an anchor, add, duplicate, remove, edit, save the camera into an anchor) and the
//! selected cut's beats on a frame timeline. Beats are edited as JSON, so every kind (even unknown ones) is editable.

use crate::viewport::LiveScene;
use bevy::prelude::*;
use bevy_egui::egui;
use ragatta_core::{CutAnchor, CutAnchorMode, CutBeat, CutDef, Diff};

#[derive(Resource, Default)]
pub struct CutsPanel {
    selected: Option<String>,
    /// Name/order/duration/seed edits of the selected cut; beats and cameras always come from the state.
    draft: Option<CutDef>,
    origin: Option<CutDef>,
    beat_origin: String,
    revision: u64,
    loads: u64,
    scene_id: Option<String>,
    stale: bool,
    /// The beat JSON being edited, and which beat id it was loaded from (`None`: a new beat).
    beat_text: String,
    beat_from: Option<String>,
    status: String,
}

/// A light beat on `light_id` (the scene's first light, so the template does something as written).
fn beat_template(light_id: &str) -> String {
    serde_json::to_string_pretty(&serde_json::json!({
        "kind": "light", "id": "beat1", "startFrame": 0, "endFrame": 24, "lightId": light_id, "intensity": [1.0, 2.0]
    }))
    .expect("static json")
}

impl CutsPanel {
    fn run(&mut self, live: &mut LiveScene, ok: &str, diff: Diff) -> bool {
        let r = live.dispatch(diff);
        self.status = r.as_ref().map_or_else(|e| format!("Error: {e}"), |()| ok.to_owned());
        r.is_ok()
    }

    fn select(&mut self, live: &LiveScene, id: Option<String>) {
        self.draft = id.as_ref().and_then(|id| live.state.active_scene()?.cuts.iter().find(|c| &c.id == id)).cloned();
        self.origin = self.draft.clone();
        self.loads = live.loads;
        self.scene_id = live.state.active_scene_id.clone();
        self.stale = false;
        self.beat_origin.clear();
        self.selected = self.draft.as_ref().map(|c| c.id.clone());
        (self.beat_text, self.beat_from) = (String::new(), None);
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, live: &mut LiveScene) {
        let revision = live.events.drain();
        if self.revision != revision {
            self.revision = revision;
            if self.loads != live.loads || self.scene_id != live.state.active_scene_id {
                self.select(live, None);
            } else if let Some(id) = self.selected.clone() {
                let current = live.state.active_scene().and_then(|s| s.cuts.iter().find(|c| c.id == id));
                let dirty = self.origin != self.draft || self.beat_text != self.beat_origin;
                self.stale = dirty && self.origin.as_ref() != current;
                if !dirty && self.origin.as_ref() != current {
                    self.select(live, Some(id));
                }
            }
        }
        let Some(scene) = live.state.active_scene().cloned() else {
            ui.weak("Open a scene to edit its cuts.");
            return;
        };
        if self.stale {
            ui.strong("Stale cut — live cut changed or was removed. Review before reapplying.");
            if ui.button("Revert cut and beat").clicked() {
                self.select(live, self.selected.clone());
            }
        }
        ui.add_enabled_ui(live.can_edit(), |ui| {
            ui.horizontal(|ui| {
                if ui.button("Add cut").clicked() {
                    let n = (1..).find(|n| !scene.cuts.iter().any(|c| c.id == format!("CUT-{n:02}"))).expect("unbounded");
                    let anchor = CutAnchor { camera: live.state.active_camera.clone(), placements: Default::default(), lights: Default::default() };
                    let order = scene.cuts.iter().map(|c| c.order).max().unwrap_or(0) + 1;
                    let cut = CutDef {
                        id: format!("CUT-{n:02}"),
                        order,
                        name: format!("Cut {n}"),
                        duration_frames: 120,
                        deterministic_seed: 1000 + n,
                        start: anchor.clone(),
                        end: anchor,
                        beats: vec![],
                    };
                    let id = cut.id.clone();
                    if self.run(live, "Cut added", Diff::UpsertCut { cut }) {
                        self.select(live, Some(id));
                    }
                }
                if let Some(cut) = self.selected.as_deref().and_then(|id| scene.cut_copy(id, None))
                    && ui.button("Duplicate cut").on_hover_text("copy anchors, beats and clip samples; ordered last").clicked()
                {
                    let id = cut.id.clone();
                    if self.run(live, "Cut duplicated", Diff::UpsertCut { cut }) {
                        self.select(live, Some(id));
                    }
                }
                if let Some(id) = self.selected.clone()
                    && ui.button("Remove cut").clicked()
                    && self.run(live, "Cut removed", Diff::RemoveCut { cut_id: id })
                {
                    self.select(live, None);
                }
                ui.colored_label(if self.status.starts_with("Error") { egui::Color32::LIGHT_RED } else { ui.visuals().weak_text_color() }, &self.status);
            });
            ui.separator();
            ui.columns(2, |cols| {
                self.list_ui(&mut cols[0], live, &scene.cuts);
                self.cut_ui(&mut cols[1], live);
            });
        });
    }

    fn list_ui(&mut self, ui: &mut egui::Ui, live: &mut LiveScene, cuts: &[CutDef]) {
        egui::ScrollArea::vertical().id_salt("cuts_list").show(ui, |ui| {
            for c in cuts {
                ui.horizontal(|ui| {
                    let active = live.state.active_cut_id.as_deref() == Some(c.id.as_str());
                    let label = format!("{}{}  ·  {}  ·  {} f", if active { "▶ " } else { "" }, c.id, c.name, c.duration_frames);
                    if ui.selectable_label(self.selected.as_deref() == Some(c.id.as_str()), label).clicked() {
                        self.select(live, Some(c.id.clone()));
                    }
                    for (anchor, name) in [(CutAnchorMode::Start, "Start"), (CutAnchorMode::End, "End")] {
                        if ui.small_button(name).on_hover_text("view this anchor").clicked() {
                            self.run(live, "Switched", Diff::SwitchCut { cut_id: c.id.clone(), anchor, hard_cut: true });
                        }
                    }
                });
            }
        });
    }

    fn cut_ui(&mut self, ui: &mut egui::Ui, live: &mut LiveScene) {
        let Some(id) = self.selected.clone() else {
            ui.weak("Select a cut.");
            return;
        };
        let Some(current) = live.state.active_scene().and_then(|s| s.cuts.iter().find(|c| c.id == id)).cloned() else { return };
        let Some(draft) = self.draft.as_mut() else { return };
        ui.horizontal(|ui| {
            ui.text_edit_singleline(&mut draft.name);
            ui.label("order");
            ui.add(egui::DragValue::new(&mut draft.order));
        });
        ui.horizontal(|ui| {
            ui.label("frames");
            ui.add(egui::DragValue::new(&mut draft.duration_frames).range(1..=100_000));
            ui.label("seed");
            ui.add(egui::DragValue::new(&mut draft.deterministic_seed));
        });
        let edited = (&draft.name, draft.order, draft.duration_frames, draft.deterministic_seed)
            != (&current.name, current.order, current.duration_frames, current.deterministic_seed);
        ui.horizontal(|ui| {
            if ui.add_enabled(edited, egui::Button::new(if self.stale { "Reapply" } else { "Apply" })).clicked() {
                let d = self.draft.clone().expect("checked");
                // Cameras and beats from the state: they change through their own buttons.
                let cut = CutDef { start: current.start.clone(), end: current.end.clone(), beats: current.beats.clone(), ..d };
                if self.run(live, "Cut applied", Diff::UpsertCut { cut: cut.clone() }) {
                    self.origin = Some(cut.clone());
                    self.draft = Some(cut);
                }
            }
            if ui.add_enabled(edited, egui::Button::new("Revert")).clicked() {
                self.select(live, Some(id.clone()));
            }
            for (anchor, name) in [(CutAnchorMode::Start, "camera → Start"), (CutAnchorMode::End, "camera → End")] {
                if ui.button(name).on_hover_text("save the current view into this anchor").clicked()
                    && self.run(live, "Camera saved", Diff::SaveCameraToCut { cut_id: id.clone(), anchor })
                {
                    for cut in self.origin.iter_mut().chain(&mut self.draft) {
                        let target = match anchor {
                            CutAnchorMode::Start => &mut cut.start,
                            CutAnchorMode::End => &mut cut.end,
                        };
                        target.camera.clone_from(&live.state.active_camera);
                    }
                }
            }
        });
        ui.separator();
        if let Some(beat) = timeline(ui, &current) {
            self.beat_text = serde_json::to_string_pretty(&current.beats[beat]).unwrap_or_default();
            self.beat_origin = self.beat_text.clone();
            self.beat_from = current.beats[beat].id().map(str::to_owned);
        }
        self.beat_ui(ui, live, &id);
    }

    fn sync_beats(&mut self, live: &LiveScene, cut_id: &str) {
        if let Some(current) = live.state.active_scene().and_then(|s| s.cuts.iter().find(|c| c.id == cut_id)) {
            for cut in self.origin.iter_mut().chain(&mut self.draft) {
                cut.beats.clone_from(&current.beats);
            }
        }
    }

    fn beat_ui(&mut self, ui: &mut egui::Ui, live: &mut LiveScene, cut_id: &str) {
        ui.horizontal(|ui| {
            if ui.button("New beat").clicked() {
                let light = live.state.active_scene().and_then(|s| s.lights.keys().next().cloned()).unwrap_or_else(|| "light".into());
                (self.beat_text, self.beat_from) = (beat_template(&light), None);
            }
            let parsed: Result<CutBeat, _> = serde_json::from_str(&self.beat_text);
            let removed = self.stale
                && self.beat_from.as_ref().is_some_and(|id| {
                    !live
                        .state
                        .active_scene()
                        .and_then(|s| s.cuts.iter().find(|c| c.id == cut_id))
                        .is_some_and(|c| c.beats.iter().any(|b| b.id() == Some(id.as_str())))
                });
            if ui.add_enabled(parsed.is_ok() && !removed, egui::Button::new(if self.stale { "Reapply beat" } else { "Save beat" })).clicked() {
                let beat = parsed.expect("checked");
                let new_id = beat.id().map(str::to_owned);
                let renamed = self.beat_from.clone().filter(|old| Some(old) != new_id.as_ref());
                let cut = live.state.active_scene().and_then(|s| s.cuts.iter().find(|c| c.id == cut_id)).cloned();
                let diff = match (renamed, cut) {
                    // A rename replaces the beat in place in one UpsertCut, so one Undo reverts it.
                    (Some(old), Some(mut cut)) => {
                        let at = cut.beats.iter().position(|b| b.id() == Some(old.as_str()));
                        match at {
                            Some(i) => cut.beats[i] = beat,
                            None => cut.beats.push(beat),
                        }
                        Diff::UpsertCut { cut }
                    }
                    _ => Diff::UpsertBeat { cut_id: cut_id.into(), beat },
                };
                if self.run(live, "Beat saved", diff) {
                    self.beat_from = new_id;
                    self.beat_origin = self.beat_text.clone();
                    self.sync_beats(live, cut_id);
                }
            }
            if let Some(old) = self.beat_from.clone()
                && ui.button("Remove beat").clicked()
                && self.run(live, "Beat removed", Diff::RemoveBeat { cut_id: cut_id.into(), beat_id: old })
            {
                self.sync_beats(live, cut_id);
                if self.beat_origin == self.beat_text {
                    self.beat_text.clear();
                }
                self.beat_from = None;
                self.beat_origin.clear();
            }
            if let Err(e) = serde_json::from_str::<CutBeat>(&self.beat_text).map(|_| ())
                && !self.beat_text.is_empty()
            {
                ui.colored_label(egui::Color32::LIGHT_RED, e.to_string());
            }
        });
        if !self.beat_text.is_empty() || self.beat_from.is_some() {
            ui.add(egui::TextEdit::multiline(&mut self.beat_text).code_editor().desired_rows(8).desired_width(f32::INFINITY));
        }
    }
}

/// One bar per beat across the cut's frames; returns the clicked beat's index.
fn timeline(ui: &mut egui::Ui, cut: &CutDef) -> Option<usize> {
    const ROW: f32 = 18.0;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, ROW * (cut.beats.len().max(1) as f32) + 14.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 2.0, ui.visuals().extreme_bg_color);
    let frames = cut.duration_frames.max(1) as f32;
    let x = |f: u32| rect.left() + rect.width() * (f as f32 / frames).min(1.0);
    painter.text(rect.left_bottom() + egui::vec2(2.0, -2.0), egui::Align2::LEFT_BOTTOM, "0", egui::FontId::monospace(10.0), ui.visuals().weak_text_color());
    painter.text(
        rect.right_bottom() + egui::vec2(-2.0, -2.0),
        egui::Align2::RIGHT_BOTTOM,
        format!("{}", cut.duration_frames),
        egui::FontId::monospace(10.0),
        ui.visuals().weak_text_color(),
    );
    let mut clicked = None;
    for (i, beat) in cut.beats.iter().enumerate() {
        let top = rect.top() + 2.0 + ROW * i as f32;
        let (label, (a, b)) = match beat {
            CutBeat::Known(k) => (k.id().to_owned(), k.range()),
            CutBeat::Unknown(_) => ("(unknown kind)".to_owned(), (0, cut.duration_frames)),
        };
        let bar = egui::Rect::from_min_max(egui::pos2(x(a), top), egui::pos2(x(b).max(x(a) + 3.0), top + ROW - 4.0));
        let response = ui.interact(bar, ui.id().with(("beat", i)), egui::Sense::click());
        let fill = if response.hovered() { ui.visuals().selection.bg_fill } else { ui.visuals().widgets.inactive.bg_fill };
        painter.rect_filled(bar, 3.0, fill);
        painter.text(
            bar.left_center() + egui::vec2(4.0, 0.0),
            egui::Align2::LEFT_CENTER,
            format!("{label}  {a}–{b}"),
            egui::FontId::proportional(11.0),
            ui.visuals().strong_text_color(),
        );
        if response.on_hover_text("click to edit").clicked() {
            clicked = Some(i);
        }
    }
    if cut.beats.is_empty() {
        painter.text(rect.center(), egui::Align2::CENTER_CENTER, "no beats", egui::FontId::proportional(11.0), ui.visuals().weak_text_color());
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_anchor_and_beat_changes_keep_unapplied_edits_fresh() {
        use egui_kittest::{Harness, kittest::Queryable};
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/schemas/scene-manifest.example.json");
        let mut scene = ragatta_core::load_scene_file(&path).unwrap();
        let cut = &mut scene.cuts[0];
        let id = cut.id.clone();
        let text = beat_template("sun_key");
        cut.beats = vec![serde_json::from_str(&text).unwrap()];
        let mut live = LiveScene::new(Default::default());
        live.dispatch(Diff::LoadScene { scene }).unwrap();
        live.finish_loading();
        live.state.active_camera.pos[0] += 2.;
        let mut panel = CutsPanel::default();
        panel.select(&live, Some(id));
        panel.draft.as_mut().unwrap().name = "pending".into();
        panel.beat_from = Some("beat1".into());
        panel.beat_origin = text;
        panel.beat_text = "unfinished".into();
        let mut h = Harness::builder().with_size(egui::vec2(1100., 750.)).build_ui_state(|ui, (p, l): &mut (CutsPanel, LiveScene)| p.ui(ui, l), (panel, live));
        h.run();
        for button in ["camera → Start", "Remove beat"] {
            h.get_by_label(button).click();
            h.run();
            h.run();
            let p = &h.state().0;
            assert!(!p.stale);
            assert_eq!(p.draft.as_ref().unwrap().name, "pending");
            assert_eq!(p.beat_text, "unfinished");
        }
        assert!(h.state().0.origin.as_ref().unwrap().beats.is_empty());
    }

    #[test]
    fn the_new_beat_template_parses_as_a_known_light_beat() {
        let beat: CutBeat = serde_json::from_str(&beat_template("sun_key")).unwrap();
        assert!(matches!(beat, CutBeat::Known(ragatta_core::KnownBeat::Light { .. })), "{beat:?}");
        assert!(beat.validate().is_ok());
    }
}
