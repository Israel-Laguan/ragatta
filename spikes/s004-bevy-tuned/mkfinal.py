#!/usr/bin/env python3
"""Builds, from the PRISTINE crates/, (a) patch-work/ = real-style tree with the proposed edits (diff against crates/ gives the patch)
and (b) final-<name>/ = standalone cargo project (empty [workspace], path dep on ragatta-core) with the same edits.
usage: mkfinal.py <name> <settle|-> <cascades|-> <profile|->   e.g. mkfinal.py C 1 2 'opt-level = 1'"""
import os, re, shutil, sys
R = "/home/anthony/code/ytgrow/ragatta"; S = f"{R}/spikes/s004-bevy-tuned"
name, settle, casc, prof = sys.argv[1:5]
FEATS = '"std", "default_app", "jpeg", "bevy_render", "bevy_core_pipeline", "bevy_pbr", "bevy_gltf", "bevy_light", "bevy_camera", "bevy_color", "bevy_image", "bevy_mesh", "bevy_shader", "bevy_material", "bevy_window", "bevy_world_serialization", "bevy_mikktspace", "morph", "png", "tonemapping_luts", "ktx2", "zstd_rust"'
def edit_runtime(d):
    m = open(f"{d}/Cargo.toml").read()
    m = re.sub(r'^bevy = .*$', f'bevy = {{ version = "0.20", default-features = false, features = [{FEATS}] }}', m, flags=re.M); open(f"{d}/Cargo.toml", "w").write(m)
    p = f"{d}/src/studio.rs"; s = open(p).read()
    if settle != "-":
        a = "const SETTLE_FRAMES: u32 = 3;"; assert a in s
        s = s.replace(a, f"// S-004: the first two frames compile pipelines; one settle frame is byte-identical on every cut tested. 0 renders an empty frame.\nconst SETTLE_FRAMES: u32 = {settle};")
    if casc != "-":
        a = "DirectionalLight { color, illuminance: l.intensity * 4_000.0, shadow_maps_enabled: l.cast_shadow, ..default() }, tf, Projected));"; assert a in s
        s = s.replace(a, "DirectionalLight { color, illuminance: l.intensity * 4_000.0, shadow_maps_enabled: l.cast_shadow, ..default() }, CascadeShadowConfigBuilder { num_cascades: %s, maximum_distance: 40.0, ..default() }.build(), tf, Projected));" % casc)
        s = s.replace("    gltf::GltfMaterialName,\n", "    gltf::GltfMaterialName,\n    light::CascadeShadowConfigBuilder,\n", 1)
    open(p, "w").write(s)
# (a) real-style tree
pw = f"{S}/patch-work"; shutil.rmtree(pw, ignore_errors=True); shutil.copytree(f"{R}/crates/ragatta-runtime", f"{pw}/ragatta-runtime"); edit_runtime(f"{pw}/ragatta-runtime")
# (b) standalone project
fd = f"{S}/final-{name}"; shutil.rmtree(fd, ignore_errors=True); os.makedirs(fd)
for c in ("ragatta-runtime", "ragatta-cli"): shutil.copytree(f"{R}/crates/{c}", f"{fd}/{c}")
rt = open(f"{fd}/ragatta-runtime/Cargo.toml").read()
for k, v in {"version.workspace = true": 'version = "0.1.0"', "edition.workspace = true": 'edition = "2024"', "license.workspace = true": 'license = "MIT OR Apache-2.0"',
             "ragatta-core.workspace = true": 'ragatta-core = { path = "../../../../crates/ragatta-core" }', "serde.workspace = true": 'serde = { version = "1", features = ["derive"] }',
             "serde_json.workspace = true": 'serde_json = "1"', "thiserror.workspace = true": 'thiserror = "2"', "sha2.workspace = true": 'sha2 = "0.11"', "tempfile.workspace = true": 'tempfile = "3"'}.items(): rt = rt.replace(k, v)
open(f"{fd}/ragatta-runtime/Cargo.toml", "w").write(rt); edit_runtime(f"{fd}/ragatta-runtime")
c = open(f"{fd}/ragatta-cli/Cargo.toml").read()
for k, v in {"version.workspace = true": 'version = "0.1.0"', "edition.workspace = true": 'edition = "2024"', "license.workspace = true": 'license = "MIT OR Apache-2.0"',
             "ragatta-core.workspace = true": 'ragatta-core = { path = "../../../../crates/ragatta-core" }', "ragatta-runtime.workspace = true": 'ragatta-runtime = { path = "../ragatta-runtime" }',
             "serde_json.workspace = true": 'serde_json = "1"', "clap.workspace = true": 'clap = { version = "4", features = ["derive"] }', "tempfile.workspace = true": 'tempfile = "3"'}.items(): c = c.replace(k, v)
c += "\n[workspace]\n" + (f"\n[profile.release]\n{prof}\n" if prof != "-" else "")
open(f"{fd}/ragatta-cli/Cargo.toml", "w").write(c); shutil.copy(f"{R}/Cargo.lock", f"{fd}/ragatta-cli/Cargo.lock")
print("ok", name)
