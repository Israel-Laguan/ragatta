//! Asset Studio: the Library tab (filter, select, import glTF) and the asset Inspector. Inspector edits go to a draft copy;
//! Apply dispatches one `ImportAsset` (an upsert), so the bus validates and records it like any other edit.

use crate::viewport::LiveScene;
use bevy::prelude::*;
use bevy_egui::egui;
use ragatta_capture::{blob::BlobStore, ingest::prepare_import};
use ragatta_core::{AssetDef, AssetKind, BoneTag, Diff};
use std::path::Path;

const KINDS: [AssetKind; 4] = [AssetKind::Character, AssetKind::Environment, AssetKind::Prop, AssetKind::Vehicle];

#[derive(Resource)]
pub struct AssetPanel {
    pub blobs: BlobStore,
    filter: String,
    thumbnails: std::collections::HashMap<String, Preview>,
    character: ragatta_core::CharacterDef,
    import_path: String,
    preview: Option<Result<Diff, String>>,
    import_kind: AssetKind,
    selected: Option<String>,
    /// Inspector edits not yet applied; `None` until an asset is selected.
    draft: Option<AssetDef>,
    origin: Option<AssetDef>,
    revision: u64,
    status: String,
    /// Set when an asset gets selected: the dock brings the Inspector tab to the front.
    pub focus_inspector: bool,
}

impl AssetPanel {
    pub fn new(blobs: BlobStore) -> Self {
        Self {
            blobs,
            filter: String::new(),
            thumbnails: default(),
            character: default(),
            import_path: String::new(),
            preview: None,
            import_kind: AssetKind::Prop,
            selected: None,
            draft: None,
            origin: None,
            revision: 0,
            status: String::new(),
            focus_inspector: false,
        }
    }

    pub fn deselect(&mut self) {
        (self.selected, self.draft) = (None, None);
    }

    fn select(&mut self, live: &LiveScene, id: Option<String>) {
        self.draft = id.as_ref().and_then(|id| live.state.library.get(id)).cloned();
        self.origin = self.draft.clone();
        self.focus_inspector |= id.is_some();
        self.selected = id;
    }

    /// Imports the file at the path field and selects the new asset.
    pub fn import(&mut self, live: &mut LiveScene) -> Result<(), String> {
        ragatta_core::can_edit(&live.state, &live.statuses)?;
        ragatta_core::ResourcePolicy::can_allocate(&live.resources).map_err(|e| e.to_string())?;
        let mut prepared = prepare_import(Path::new(self.import_path.trim()), &self.blobs, None).map_err(|e| e.to_string())?;
        prepared.asset.kind = self.import_kind;
        let diff = Diff::ImportAsset { asset: prepared.asset.clone() };
        let gate = live.gate(&diff);
        self.preview = Some(Ok(diff));
        gate?;
        let mut asset = prepared.commit(&self.blobs).map_err(|e| e.to_string())?;
        ragatta_capture::character::profile_asset(&mut asset)?;
        let id = asset.id.clone();
        live.dispatch(Diff::ImportAsset { asset })?;
        self.select(live, Some(id));
        Ok(())
    }

    /// Dispatches the draft; on success the draft matches the library again.
    pub fn apply(&mut self, live: &mut LiveScene) -> Result<(), String> {
        let asset = self.draft.clone().ok_or("no asset selected")?;
        live.dispatch(Diff::ImportAsset { asset })?;
        self.origin = self.draft.clone();
        Ok(())
    }

    fn report(&mut self, ok: &str, result: Result<(), String>) {
        self.status = result.map_or_else(|e| format!("Error: {e}"), |()| ok.to_owned());
    }

    fn refresh(&mut self, live: &mut LiveScene) {
        let revision = live.events.drain();
        if self.revision != revision && self.draft == self.origin {
            self.draft = self.selected.as_ref().and_then(|id| live.state.library.get(id)).cloned();
            self.origin = self.draft.clone();
            if self.draft.is_none() {
                self.selected = None;
            }
        }
        self.revision = revision;
    }

    pub fn dropped(&mut self, path: &Path, live: &mut LiveScene) {
        self.import_path = path.display().to_string();
        self.preview = None;
        let result = self.import(live);
        self.report("Imported", result);
    }

    pub fn library_ui(&mut self, ui: &mut egui::Ui, live: &mut LiveScene) {
        self.refresh(live);
        ui.add_enabled_ui(live.can_edit(), |ui| {
            let field = ui.add(egui::TextEdit::singleline(&mut self.import_path).hint_text("model.glb / model.gltf to import").desired_width(f32::INFINITY));
            if field.changed() || field.gained_focus() {
                self.preview = None;
            }
            ui.horizontal(|ui| {
                kind_combo(ui, "import_kind", &mut self.import_kind);
                let gate = ragatta_core::ResourcePolicy::can_allocate(&live.resources).map_err(|e| e.to_string()).and_then(|()| {
                    let path = Path::new(self.import_path.trim());
                    let preview = self.preview.get_or_insert_with(|| {
                        prepare_import(path, &self.blobs, None).map(|p| Diff::ImportAsset { asset: p.asset }).map_err(|e| e.to_string())
                    });
                    live.gate(preview.as_ref().map_err(Clone::clone)?)
                });
                if crate::pressure::button(ui, "Import", gate).clicked() {
                    let r = self.import(live);
                    self.report("Imported", r);
                }
            });
        });
        if !self.status.is_empty() {
            let color = if self.status.starts_with("Error") { egui::Color32::LIGHT_RED } else { ui.visuals().weak_text_color() };
            ui.colored_label(color, &self.status);
        }
        ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("filter").desired_width(f32::INFINITY));
        ui.separator();
        let needle = self.filter.to_lowercase();
        for preview in self.thumbnails.values_mut() {
            preview.poll(ui);
        }
        let mut pending = self.thumbnails.values().filter(|p| matches!(p, Preview::Pending(_))).count();
        if pending > 0 {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
        }
        let mut clicked = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (id, a) in &live.state.library {
                if !needle.is_empty() && !format!("{id} {}", a.name).to_lowercase().contains(&needle) {
                    continue;
                }
                let selected = self.selected.as_deref() == Some(id.as_str());
                ui.horizontal(|ui| {
                    let key = format!("{id}:{}:{}", a.source_uri, a.content_hash);
                    if let Some(entry) = self.thumbnails.get_mut(&key) {
                        entry.show(ui);
                    } else if pending < 2 {
                        pending += 1;
                        self.thumbnails.entry(key).or_insert_with(|| Preview::start(a)).show(ui);
                        ui.ctx().request_repaint();
                    } else {
                        ui.allocate_space(egui::Vec2::splat(40.));
                    }
                    if ui.selectable_label(selected, format!("{}  ·  {:?}\n{id}", a.name, a.kind)).clicked() {
                        clicked = Some(id.clone());
                    }
                });
            }
        });
        let save = if let Some(scene) = live.state.active_scene() {
            ui.collapsing("Characters", |ui| {
                let mut chars = live.state.characters.clone();
                chars.extend(scene.character_overrides.clone());
                for c in chars.values() {
                    if ui.button(&c.id).clicked() {
                        self.character = c.clone();
                    }
                }
                if ui.button("New from selected asset").clicked()
                    && let Some(id) = &self.selected
                {
                    self.character = ragatta_core::CharacterDef { asset_id: id.clone(), ..default() };
                }
                let c = &mut self.character;
                ui.label(&c.asset_id);
                ui.text_edit_singleline(&mut c.id);
                for (label, v) in [("Height", &mut c.proportions.height), ("Arms", &mut c.proportions.arms), ("Legs", &mut c.proportions.legs)] {
                    ui.add(egui::DragValue::new(v).speed(0.01).range(0.01..=10.).prefix(label));
                }
                if let Some(a) = live.state.library.get(&c.asset_id) {
                    for (i, target) in a.morph_targets.iter().enumerate() {
                        let alias = format!("target{i}");
                        let mut value = c.morph_weights.get(target).or_else(|| c.morph_weights.get(&alias)).copied().unwrap_or_default();
                        if ui.add(egui::DragValue::new(&mut value).speed(0.01).prefix(target)).changed() {
                            c.morph_weights.remove(&alias);
                            c.morph_weights.insert(target.clone(), value);
                        }
                    }
                    if let Some(asm) = scene.assembly(a) {
                        for (slot, def) in &asm.slots {
                            egui::ComboBox::from_label(slot).selected_text(c.assembly_choices.get(slot).map_or("Default", String::as_str)).show_ui(ui, |ui| {
                                if ui.button("Default").clicked() {
                                    c.assembly_choices.remove(slot);
                                }
                                for id in def.variants.keys() {
                                    if ui.button(id).clicked() {
                                        c.assembly_choices.insert(slot.clone(), id.clone());
                                    }
                                }
                            });
                        }
                    }
                }
                ui.button("Save character").clicked()
            })
            .body_returned
            .filter(|save| *save)
            .map(|_| self.character.clone())
        } else {
            None
        };
        if let Some(character) = save {
            let result = live.dispatch(Diff::UpsertCharacter { character });
            self.report("Saved character", result);
        }
        if let Some(id) = clicked {
            self.select(live, Some(id));
        }
    }

    pub fn inspector_ui(&mut self, ui: &mut egui::Ui, live: &mut LiveScene) {
        self.refresh(live);
        let Some(draft) = &self.draft else {
            ui.weak("Select an asset in the Library.");
            return;
        };
        let current = live.state.library.get(&draft.id);
        let stale = current != self.origin.as_ref();
        let exists = current.is_some();
        if stale {
            ui.strong("Stale asset — live definition changed or was removed.");
        }
        let (id, modified) = (draft.id.clone(), live.state.library.get(&draft.id) != Some(draft));
        let gate = if modified && exists { live.gate(&Diff::ImportAsset { asset: draft.clone() }) } else { Err("No applicable changes".into()) };
        ui.add_enabled_ui(live.can_edit(), |ui| {
            ui.horizontal(|ui| {
                ui.strong(&id);
                if crate::pressure::button(ui, if stale { "Reapply" } else { "Apply" }, gate).clicked() {
                    let r = self.apply(live);
                    self.report("Applied", r);
                }
                if ui.add_enabled(modified, egui::Button::new("Revert")).clicked() {
                    let id = self.selected.clone();
                    self.select(live, id);
                }
            });
            // `apply`/`select` may have replaced the draft; re-borrow for the editor.
            if let Some(draft) = self.draft.as_mut() {
                egui::ScrollArea::vertical().show(ui, |ui| edit_asset(ui, draft));
            }
        });
    }
}

fn kind_combo(ui: &mut egui::Ui, id: &str, kind: &mut AssetKind) {
    egui::ComboBox::from_id_salt(id).selected_text(format!("{kind:?}")).show_ui(ui, |ui| {
        for k in KINDS {
            ui.selectable_value(kind, k, format!("{k:?}"));
        }
    });
}

pub(crate) fn vec3(ui: &mut egui::Ui, v: &mut [f32; 3], speed: f32) {
    ui.horizontal(|ui| {
        for c in v.iter_mut() {
            ui.add(egui::DragValue::new(c).speed(speed).max_decimals(3));
        }
    });
}

/// The draft editor: identity, file facts, material slots, clips, poses and bone tags.
fn edit_asset(ui: &mut egui::Ui, a: &mut AssetDef) {
    egui::Grid::new("asset_ident").num_columns(2).show(ui, |ui| {
        ui.label("Name");
        ui.text_edit_singleline(&mut a.name);
        ui.end_row();
        ui.label("Kind");
        kind_combo(ui, "asset_kind", &mut a.kind);
        ui.end_row();
        ui.label("Unit scale");
        ui.add(egui::DragValue::new(&mut a.unit_scale).speed(0.001).range(0.001..=1000.0));
        ui.end_row();
        ui.label("Source");
        ui.label(egui::RichText::new(&a.source_uri).small()).on_hover_text(&a.source_uri);
        ui.end_row();
        ui.label("Instancing");
        ui.label(format!("{:?}", a.instancing_mode));
        ui.end_row();
        let m = &a.memory_estimate;
        let mb = |b: u64| b as f64 / 1_048_576.0;
        ui.label("Memory");
        ui.label(format!("{:.1} MB geometry, {:.1} MB textures", mb(m.geometry_bytes), mb(m.texture_bytes)));
        ui.end_row();
    });

    ui.collapsing(format!("Material slots ({})", a.material_slots.len()), |ui| {
        for (slot, value) in a.material_slots.iter_mut() {
            ui.horizontal(|ui| {
                ui.label(slot);
                hex_or_text(ui, value);
            });
        }
    });

    ui.collapsing(format!("Clips ({})", a.clips.len()), |ui| {
        for (i, c) in a.clips.iter().enumerate() {
            ui.monospace(format!("{i}: {c}"));
        }
    });

    ui.collapsing(format!("Poses ({})", a.poses.len()), |ui| {
        for pose in a.poses.values_mut() {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.monospace(&pose.id);
                    ui.text_edit_singleline(&mut pose.label);
                });
                ui.horizontal(|ui| {
                    ui.label("Root offset");
                    vec3(ui, &mut pose.root_offset, 0.01);
                });
                ui.weak(format!("{} bone overrides", pose.legacy_euler.len() + pose.rotations.len() + pose.node_rotations.len()));
            });
        }
    });

    ui.collapsing(format!("Bone tags ({})", a.bone_tags.len()), |ui| {
        let mut remove = None;
        for (i, t) in a.bone_tags.iter_mut().enumerate() {
            ui.group(|ui| {
                ui.horizontal(|ui| {
                    ui.text_edit_singleline(&mut t.id).on_hover_text("tag id");
                    if ui.small_button("Remove").clicked() {
                        remove = Some(i);
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Bone");
                    ui.text_edit_singleline(&mut t.bone_name);
                    ui.label("Shape");
                    ui.text_edit_singleline(&mut t.shape);
                    ui.label("Colour");
                    ui.text_edit_singleline(&mut t.color_hex);
                });
                ui.horizontal(|ui| {
                    ui.label("Offset");
                    vec3(ui, &mut t.offset, 0.01);
                });
                ui.horizontal(|ui| {
                    ui.label("Scale");
                    vec3(ui, &mut t.scale, 0.01);
                });
            });
        }
        if let Some(i) = remove {
            a.bone_tags.remove(i);
        }
        if ui.button("Add bone tag").clicked() {
            let id = (1..).map(|n| format!("tag{n}")).find(|id| !a.bone_tags.iter().any(|t| &t.id == id)).expect("unbounded");
            a.bone_tags.push(BoneTag { id, bone_name: String::new(), shape: "sphere".into(), color_hex: "#FF3030".into(), offset: [0.0; 3], scale: [0.1; 3] });
        }
    });
}

/// A colour picker for `#RRGGBB` values; a text field for anything else (a texture path).
pub(crate) fn hex_or_text(ui: &mut egui::Ui, value: &mut String) {
    match parse_hex(value) {
        Some(mut rgb) => {
            if ui.color_edit_button_srgb(&mut rgb).changed() {
                *value = format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]);
            }
            ui.monospace(value.as_str());
        }
        None => {
            ui.text_edit_singleline(value).on_hover_text("texture path or #RRGGBB");
        }
    }
}

/// `#RRGGBB` -> sRGB bytes; anything else (a texture path) is `None`.
pub(crate) fn parse_hex(v: &str) -> Option<[u8; 3]> {
    // ASCII hex only: byte slicing below would panic inside a multi-byte char, and from_str_radix accepts a sign.
    let h = v.strip_prefix('#').filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let b = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).ok();
    Some([b(0)?, b(2)?, b(4)?])
}

enum Preview {
    Pending(std::thread::JoinHandle<Option<egui::ColorImage>>),
    Ready(egui::TextureHandle),
    Missing,
}
impl Preview {
    fn start(a: &AssetDef) -> Self {
        let path = a.source_uri.clone();
        if path.starts_with("builtin:") {
            return Self::Missing;
        }
        Self::Pending(std::thread::spawn(move || {
            let (doc, buffers) = ragatta_capture::canonical::load_gltf_with_buffers(Path::new(&path)).ok()?;
            let mut points = Vec::new();
            for primitive in doc.meshes().flat_map(|m| m.primitives()) {
                let reader = primitive.reader(|b| buffers.get(b.index()).map(Vec::as_slice));
                if let Some(pos) = reader.read_positions() {
                    points.extend(pos.map(|[x, y, z]| Vec2::new(x - z * 0.45, -y + (x + z) * 0.2)));
                }
            }
            let lo = points.iter().copied().reduce(Vec2::min)?;
            let hi = points.iter().copied().reduce(Vec2::max)?;
            let mut image = egui::ColorImage::filled([48, 48], egui::Color32::from_gray(35));
            for p in points {
                let xy = (p - (hi + lo) * 0.5) * (42. / (hi - lo).max_element().max(0.0001)) + Vec2::splat(24.);
                let [x, y] = xy.as_uvec2().min(UVec2::splat(46)).to_array();
                for off in [0, 1, 48, 49] {
                    image.pixels[(y * 48 + x) as usize + off] = egui::Color32::LIGHT_BLUE;
                }
            }
            Some(image)
        }))
    }
    fn poll(&mut self, ui: &egui::Ui) {
        if matches!(self,Self::Pending(job) if job.is_finished())
            && let Self::Pending(job) = std::mem::replace(self, Self::Missing)
            && let Ok(Some(image)) = job.join()
        {
            *self = Self::Ready(ui.ctx().load_texture("asset preview", image, default()));
        }
    }
    fn show(&self, ui: &mut egui::Ui) {
        match self {
            Self::Ready(tex) => {
                ui.image((tex.id(), egui::Vec2::splat(40.)));
            }
            Self::Pending(_) => {
                ui.spinner();
            }
            Self::Missing => {
                ui.label("◇");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ragatta_core::AppState;

    const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/test/CesiumMan.glb");

    #[test]
    fn import_then_apply_a_draft_edit_through_the_bus_and_undo_it() {
        let d = tempfile::tempdir().unwrap();
        let mut panel = AssetPanel::new(BlobStore::open(d.path()).unwrap());
        let mut live = LiveScene::new(AppState::default());
        live.finish_loading();
        panel.import_path = FIXTURE.into();
        panel.import_kind = AssetKind::Character;
        live.resources.ram_total_mb = 100;
        live.resources.ram_available_mb = 15;
        assert!(panel.import(&mut live).unwrap_err().contains("RAM"));
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
        live.resources = default();
        panel.import(&mut live).unwrap();
        let id = panel.selected.clone().unwrap();
        assert_eq!(live.state.library[&id].kind, AssetKind::Character);

        panel.draft.as_mut().unwrap().unit_scale = 0.5;
        panel.apply(&mut live).unwrap();
        assert_eq!(live.state.library[&id].unit_scale, 0.5);
        live.dispatch(Diff::Undo).unwrap();
        assert_eq!(live.state.library[&id].unit_scale, 1.0);

        panel.import_path = "missing.glb".into();
        assert!(panel.import(&mut live).is_err());
    }

    #[test]
    fn hex_colours_parse_and_texture_paths_do_not() {
        assert_eq!(parse_hex("#D9B8A0"), Some([0xD9, 0xB8, 0xA0]));
        assert_eq!(parse_hex("textures/skin.png"), None);
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("#1é123"), None, "multi-byte input must not panic");
        assert_eq!(parse_hex("#+9+9+9"), None);
    }
}
