//! Outliner: groups as a tree, placements and lights; multi-select (Ctrl toggles, Shift ranges), Group / Ungroup / Delete,
//! each of them one `Diff::Batch`, so one undo step however many items are selected.
// shortcut: groups are always expanded (no collapse arrows); add them if scenes get many big groups.

use crate::scene::{ScenePanel, Sel, fresh_id};
use crate::viewport::LiveScene;
use bevy_egui::egui;
use ragatta_core::{Diff, GroupDef, LightDef, Placement, SceneDoc, Transform3D};

/// The modifiers held when the button went down (what the click means). A real click spans frames, so they are
/// remembered while the button is held on a row; a press and release in one frame is read from its events.
fn press_modifiers(ui: &egui::Ui) -> egui::Modifiers {
    let held = egui::Id::new("outliner_press_modifiers");
    let (press, now) = ui.input(|i| {
        let press = i.events.iter().rev().find_map(|e| match e {
            egui::Event::PointerButton { pressed: true, modifiers, .. } => Some(*modifiers),
            _ => None,
        });
        (press, i.modifiers)
    });
    press.or_else(|| ui.data(|d| d.get_temp(held))).unwrap_or(now)
}

/// Called per row: while the pointer is down on it, remember the modifiers of that press.
fn remember_press(ui: &egui::Ui, row: &egui::Response) {
    if row.is_pointer_button_down_on() {
        let mods = ui.input(|i| i.modifiers);
        ui.data_mut(|d| d.insert_temp(egui::Id::new("outliner_press_modifiers"), mods));
    }
}

/// The rows as shown, top to bottom: each group followed by its members, then ungrouped placements, then lights.
fn row_order(scene: &SceneDoc) -> Vec<Sel> {
    let mut rows = vec![];
    for g in scene.groups.values() {
        rows.push(Sel::Group(g.id.clone()));
        rows.extend(scene.placements.values().filter(|p| p.group.as_ref() == Some(&g.id)).map(|p| Sel::Placement(p.id.clone())));
    }
    rows.extend(scene.placements.values().filter(|p| p.group.as_ref().is_none_or(|g| !scene.groups.contains_key(g))).map(|p| Sel::Placement(p.id.clone())));
    rows.extend(scene.lights.keys().map(|id| Sel::Light(id.clone())));
    rows
}

fn placements_of<'a>(scene: &'a SceneDoc, sel: &'a [Sel]) -> impl Iterator<Item = &'a Placement> {
    sel.iter().filter_map(|s| match s {
        Sel::Placement(id) => scene.placements.get(id),
        _ => None,
    })
}

/// Delete: placements and lights first, then groups (with their members left, or ungrouped), so no diff names something already gone.
fn delete_diffs(scene: &SceneDoc, sel: &[Sel], with_contents: bool) -> Vec<Diff> {
    let sid = scene.id.clone();
    let mut diffs = vec![];
    for s in sel {
        match s {
            Sel::Placement(id) => diffs.push(Diff::RemovePlacement { scene_id: sid.clone(), placement_id: id.clone() }),
            Sel::Light(id) => diffs.push(Diff::RemoveLight { scene_id: sid.clone(), light_id: id.clone() }),
            Sel::Group(_) => {}
        }
    }
    for s in sel {
        if let Sel::Group(id) = s {
            diffs.push(Diff::RemoveGroup { scene_id: sid.clone(), group_id: id.clone(), delete_members: with_contents });
        }
    }
    diffs
}

/// Ungroup: selected placements leave their group, selected groups dissolve; everything keeps its world transform.
fn ungroup_diffs(scene: &SceneDoc, sel: &[Sel]) -> Vec<Diff> {
    let sid = scene.id.clone();
    let dissolving = |g: &String| sel.contains(&Sel::Group(g.clone()));
    let mut diffs: Vec<Diff> = placements_of(scene, sel)
        .filter(|p| p.group.as_ref().is_some_and(|g| !dissolving(g)))
        .map(|p| Diff::SetPlacementGroup { scene_id: sid.clone(), placement_id: p.id.clone(), group_id: None })
        .collect();
    diffs.extend(sel.iter().filter_map(|s| match s {
        Sel::Group(id) => Some(Diff::RemoveGroup { scene_id: sid.clone(), group_id: id.clone(), delete_members: false }),
        _ => None,
    }));
    diffs
}

/// A new group at the centre of the selected placements, with them as members (their world transforms are kept).
fn group_diffs(scene: &SceneDoc, sel: &[Sel], id: &str) -> Vec<Diff> {
    let members: Vec<&Placement> = placements_of(scene, sel).collect();
    let n = members.len().max(1) as f32;
    let mut pos = [0.0; 3];
    for p in &members {
        let w = scene.world_transform(&p.id).unwrap_or_default().pos;
        (0..3).for_each(|i| pos[i] += w[i] / n);
    }
    let group = GroupDef { id: id.into(), name: id.into(), transform: Transform3D { pos, ..Default::default() }, visible: true, pose_variation: None };
    let mut diffs = vec![Diff::UpsertGroup { scene_id: scene.id.clone(), group }];
    diffs.extend(members.iter().map(|p| Diff::SetPlacementGroup { scene_id: scene.id.clone(), placement_id: p.id.clone(), group_id: Some(id.into()) }));
    diffs
}

impl ScenePanel {
    pub fn outliner_ui(&mut self, ui: &mut egui::Ui, live: &mut LiveScene) {
        let Some(scene) = live.state.active_scene().cloned() else {
            ui.weak("Open a scene to compose it.");
            return;
        };
        self.prune_selection(live);
        // The delete question belongs to the selection it was asked for, and not to a scene that is loading.
        if self.confirm_delete.as_ref().is_some_and(|t| *t != self.selection) || !live.can_edit() {
            self.confirm_delete = None;
        }
        let sid = scene.id.clone();
        let order = row_order(&scene);
        let sel = self.selection.clone();
        let editable = live.can_edit();
        ui.add_enabled_ui(editable, |ui| {
            self.add_row(ui, live, &scene);
            ui.horizontal(|ui| {
                if ui.button("Add light").clicked() {
                    let id = fresh_id("light_", |id| scene.lights.contains_key(id));
                    let c = &live.state.active_camera;
                    let light = LightDef {
                        id: id.clone(),
                        kind: "point".into(),
                        color_hex: "#FFFFFF".into(),
                        intensity: 1.0,
                        pos: c.pos,
                        target: c.target,
                        cast_shadow: false,
                    };
                    if self.run(live, "Light added", Diff::UpsertLight { scene_id: sid.clone(), light }) {
                        self.select(live, Sel::Light(id));
                    }
                }
                let has_placements = placements_of(&scene, &sel).next().is_some();
                if ui.add_enabled(has_placements, egui::Button::new("Group")).on_hover_text("Group the selected placements").clicked() {
                    let id = fresh_id("grp_", |id| scene.groups.contains_key(id));
                    let diffs = group_diffs(&scene, &sel, &id);
                    if self.run(live, "Grouped", Diff::Batch { diffs }) {
                        self.select(live, Sel::Group(id));
                    }
                }
                let ungroupable = sel.iter().any(|s| matches!(s, Sel::Group(_))) || placements_of(&scene, &sel).any(|p| p.group.is_some());
                if ui.add_enabled(ungroupable, egui::Button::new("Ungroup")).clicked() {
                    let diffs = ungroup_diffs(&scene, &sel);
                    let kept: Vec<Sel> = sel.iter().filter(|s| !matches!(s, Sel::Group(_))).cloned().collect();
                    if self.run(live, "Ungrouped", Diff::Batch { diffs }) {
                        self.set_selection(live, kept);
                    }
                }
                let key = editable && ui.ctx().memory(|m| m.focused().is_none()) && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Delete));
                if (ui.add_enabled(!sel.is_empty(), egui::Button::new("Delete")).clicked() || key) && !sel.is_empty() {
                    if sel.iter().any(|s| matches!(s, Sel::Group(_))) {
                        self.confirm_delete = Some(sel.clone()); // a group: ask what happens to its contents
                    } else {
                        self.delete(live, &scene, &sel, false);
                    }
                }
            });
        });
        if let Some(target) = self.confirm_delete.clone() {
            self.confirm_delete_ui(ui.ctx(), live, &scene, &target);
        }
        if !self.status.is_empty() {
            let color = if self.status.starts_with("Error") { egui::Color32::LIGHT_RED } else { ui.visuals().weak_text_color() };
            ui.colored_label(color, &self.status);
        }
        ui.separator();
        let mut clicked = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.strong(format!("Placements ({})", scene.placements.len()));
            let mut row = |ui: &mut egui::Ui, panel: &mut Self, s: Sel, label: String, visible: Option<bool>| {
                ui.horizontal(|ui| {
                    if let Some(mut v) = visible
                        && ui.add_enabled(editable, egui::Checkbox::without_text(&mut v)).on_hover_text("visible").changed()
                    {
                        let diff = match &s {
                            Sel::Placement(id) => Diff::SetVisible { scene_id: sid.clone(), placement_id: id.clone(), visible: v },
                            Sel::Group(id) => Diff::UpsertGroup { scene_id: sid.clone(), group: GroupDef { visible: v, ..scene.groups[id].clone() } },
                            Sel::Light(_) => return,
                        };
                        if panel.run(live, "Visibility", diff) {
                            panel.sync_draft_visible(&s, v);
                        }
                    }
                    let r = ui.selectable_label(sel.contains(&s), label);
                    remember_press(ui, &r);
                    if r.clicked() {
                        clicked = Some((s, press_modifiers(ui)));
                    }
                });
            };
            let name = |name: &str, id: &str| if name.is_empty() { id.to_owned() } else { format!("{name}  ·  {id}") };
            for g in scene.groups.values() {
                row(ui, self, Sel::Group(g.id.clone()), format!("▣ {}", name(&g.name, &g.id)), Some(g.visible));
                ui.indent(("group", &g.id), |ui| {
                    for p in scene.placements.values().filter(|p| p.group.as_ref() == Some(&g.id)) {
                        row(ui, self, Sel::Placement(p.id.clone()), name(&p.name, &p.id), Some(p.visible));
                    }
                });
            }
            for p in scene.placements.values().filter(|p| p.group.as_ref().is_none_or(|g| !scene.groups.contains_key(g))) {
                row(ui, self, Sel::Placement(p.id.clone()), name(&p.name, &p.id), Some(p.visible));
            }
            ui.add_space(6.0);
            ui.strong(format!("Lights ({})", scene.lights.len()));
            for l in scene.lights.values() {
                row(ui, self, Sel::Light(l.id.clone()), format!("{}  ·  {}", l.id, l.kind), None);
            }
        });
        if let Some((s, mods)) = clicked {
            self.click(live, s, mods, &order);
        }
    }

    /// Asset picker, Add and Clone.
    fn add_row(&mut self, ui: &mut egui::Ui, live: &mut LiveScene, scene: &SceneDoc) {
        let sid = scene.id.clone();
        ui.horizontal(|ui| {
            let label = live.state.library.get(&self.add_asset).map_or("asset…", |a| a.name.as_str());
            egui::ComboBox::from_id_salt("add_asset").selected_text(label).width(130.0).show_ui(ui, |ui| {
                for (id, a) in &live.state.library {
                    ui.selectable_value(&mut self.add_asset, id.clone(), &a.name);
                }
            });
            if let Some(asset) = live.state.library.get(&self.add_asset) {
                let id = fresh_id("pl_", |id| scene.placements.contains_key(id));
                let target = live.state.active_camera.target;
                // Serde defaults (visible, no overrides) for everything not set here.
                let mut placement: Placement = serde_json::from_value(serde_json::json!({ "id": id, "assetId": self.add_asset })).expect("minimal placement");
                placement.name = asset.name.clone();
                // On the ground under the camera's target, so it lands in view.
                placement.transform.pos = [target[0], 0.0, target[2]];
                let diff = Diff::AddPlacement { scene_id: sid, placement };
                if crate::pressure::button(ui, "Add", live.gate(&diff)).clicked() && self.run(live, "Added", diff) {
                    self.select(live, Sel::Placement(id));
                }
            } else {
                ui.add_enabled(false, egui::Button::new("Add"));
            }
            if placements_of(scene, &self.selection).next().is_some()
                && crate::pressure::button(ui, "Clone", self.clone_preflight(live, scene)).on_hover_text("Ctrl+D").clicked()
            {
                self.clone_selected(live);
            }
        });
    }

    /// Clones the selected placements as one batch (one undo step) and selects the copies. Shared by the Clone button and Ctrl+D.
    pub fn clone_selected(&mut self, live: &mut LiveScene) {
        // A scene change (e.g. Undo of an Open) in the same frame as Ctrl+D must not clone through the old scene's selection.
        self.prune_selection(live);
        let Some((taken, diff)) = live.state.active_scene().and_then(|s| self.clones(s)) else { return };
        if live.gate(&diff).is_ok() && self.run(live, "Cloned", diff) {
            self.set_selection(live, taken.into_iter().map(Sel::Placement).collect());
        }
    }

    // Batch estimation reconciles each member. Only repeat it on selection, revision or telemetry changes.
    fn clone_preflight(&mut self, live: &LiveScene, scene: &SceneDoc) -> Result<(), String> {
        ragatta_core::can_edit(&live.state, &live.statuses)?;
        if let Some((snapshot, result)) = &self.clone_gate
            && snapshot == &live.resources
        {
            return result.clone();
        }
        let (_, diff) = self.clones(scene).ok_or("No placements selected")?;
        let result = live.gate(&diff);
        self.clone_gate = Some((live.resources.clone(), result.clone()));
        result
    }

    fn clones(&self, scene: &SceneDoc) -> Option<(Vec<String>, Diff)> {
        // Each clone keeps its group and sits 0.5 m aside; ids are unique across the whole batch.
        let mut taken: Vec<String> = vec![];
        let mut diffs = vec![];
        for p in placements_of(scene, &self.selection) {
            let id = fresh_id(&format!("{}_", p.id), |id| scene.placements.contains_key(id) || taken.iter().any(|t| t == id));
            let placement = scene.placement_copy(p, id);
            taken.push(placement.id.clone());
            diffs.push(Diff::AddPlacement { scene_id: scene.id.clone(), placement });
        }
        (!taken.is_empty()).then_some((taken, Diff::Batch { diffs }))
    }

    /// Ctrl+D clones the selection, unless a text field has the keyboard.
    pub fn shortcuts(&mut self, ctx: &egui::Context, live: &mut LiveScene) {
        if !live.can_edit() || ctx.egui_wants_keyboard_input() {
            return;
        }
        if ctx.input_mut(|i| i.consume_shortcut(&egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::D))) {
            self.clone_selected(live);
        }
    }

    fn delete(&mut self, live: &mut LiveScene, scene: &SceneDoc, targets: &[Sel], with_contents: bool) {
        let diffs = delete_diffs(scene, targets, with_contents);
        if self.run(live, "Deleted", Diff::Batch { diffs }) {
            self.deselect();
        }
    }

    /// Deleting a group: its members go with it, or stay (ungrouped, same place in the world).
    fn confirm_delete_ui(&mut self, ctx: &egui::Context, live: &mut LiveScene, scene: &SceneDoc, target: &[Sel]) {
        let mut choice = None;
        egui::Window::new("Delete group").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO).show(ctx, |ui| {
            ui.label("What should happen to the placements in the group?");
            ui.horizontal(|ui| {
                if ui.button("Delete with contents").clicked() {
                    choice = Some(Some(true));
                }
                if ui.button("Ungroup, keep contents").clicked() {
                    choice = Some(Some(false));
                }
                if ui.button("Cancel").clicked() {
                    choice = Some(None);
                }
            });
        });
        match choice {
            Some(Some(with_contents)) => {
                self.confirm_delete = None;
                self.delete(live, scene, target, with_contents);
            }
            Some(None) => self.confirm_delete = None,
            None => {}
        }
    }
}
