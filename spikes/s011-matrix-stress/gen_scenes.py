#!/usr/bin/env python3
"""Generate the four "woman in red" stress-test scenes (plain JSON scene manifests), blocked after the film's sequence.

Run from the repo root:  python3 -I spikes/s011-matrix-stress/gen_scenes.py
Writes spikes/s011-matrix-stress/out/scene-{1-walk,2-bump,3-red,4-agent}.json against spikes/s011-matrix-stress/library.json.

The blocking follows the film: a dense crowd walks in lockstep toward Neo and Morpheus, people pass within centimetres, Neo is
bumped, the woman in red passes close and looks at him, he turns to watch her, Morpheus asks if he was listening, Neo turns back
to an agent aiming at his head, and the crowd freezes. Everything runs on one continuous timeline (seconds), so every cut picks
up the positions where the previous one left off.

Why it's a generator: a JSON scene has no reuse, so the street, props and crowd are expanded into plain placements and per-cut
beats, repeated in every scene file. Pack offsets are asset `pivot`s (T-049; docs/spikes/011-json-packs-crowds-stress.md).
"""

import json
import math
import random
from pathlib import Path

OUT = Path(__file__).resolve().parent / "out"  # spikes/**/out/ is gitignored
FPS = 24
EAST, WEST = math.pi / 2, -math.pi / 2  # character rot.y facing +x / -x (models face +z)
V = 1.3  # walking speed, m/s; the crowd walks in lockstep at it

TILE_LEN = 10.93  # road pack tile `4in 2.007_6`, along x
BG_PEOPLE = ["BG-BUMAN10", "BG-MAN10", "BG-MAN11", "BG-MAN12", "BG-WOMAN10", "BG-BUWOMAN13", "BG-WOMAN14"]
CLOTHES = ["#2E4057", "#6B705C", "#A5A58D", "#3D405B", "#81B29A", "#F2CC8F", "#5C4D7D", "#8D99AE", "#BC6C25", "#283618"]  # never red
RED, BLACK, BROWN = "#D0101A", "#111111", "#4A3426"

# The asset library, written to library.json next to this script (gitignored: it points at the untracked /input downloads).
# Every character shares one canonical pose table; each rig maps canonical bone names to its own nodes with `boneMap`.
POSES = {
    'stand': {"id": "stand", "label": "Standing, arms down", "boneOverrides": {"upper_arm.L": [80, 0, 10], "upper_arm.R": [80, 0, -10]}},
    'stride': {"id": "stride", "label": "Mid-stride (frozen walk)", "boneOverrides": {"upper_arm.L": [80, 0, 25], "upper_arm.R": [80, 0, 5], "thigh.L": [-22, 0, 0], "thigh.R": [22, 0, 0], "shin.L": [25, 0, 0]}},
    'look_l': {"id": "look_l", "label": "Head turned left", "boneOverrides": {"upper_arm.L": [80, 0, 10], "upper_arm.R": [80, 0, -10], "chest": [0, 20, 0], "neck": [0, 50, 0]}},
    'look_r': {"id": "look_r", "label": "Head turned right", "boneOverrides": {"upper_arm.L": [80, 0, 10], "upper_arm.R": [80, 0, -10], "chest": [0, -20, 0], "neck": [0, -50, 0]}},
    'look_back': {"id": "look_back", "label": "Looking back over the shoulder", "boneOverrides": {"upper_arm.L": [80, 0, 10], "upper_arm.R": [80, 0, -10], "chest": [0, 35, 0], "neck": [0, 60, 0]}},
    'aim': {"id": "aim", "label": "Right arm aimed forward", "boneOverrides": {"upper_arm.L": [80, 0, 10], "upper_arm.R": [0, 0, -85], "neck": [0, -10, 0]}},
    'flinch': {"id": "flinch", "label": "Flinch, arms half raised", "boneOverrides": {"upper_arm.L": [35, 0, 40], "upper_arm.R": [35, 0, -40], "chest": [-15, 0, 0], "neck": [-15, 0, 0]}},
}
LIBRARY = [
    {"id": "CITY-ROAD", "kind": "Environment", "name": "Modular City Road Pack (Sketchfab, abbasyounis214, CC-BY)", "attribution": {"author": "abbasyounis214", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/modular-city-road-pack-game-ready-d9df5cfa079f4da8a18ef1372c00d01c"}, "sourceUri": "../../input/sketchfab/Modular-City-Road-Pack-Game-Ready-d9df5cfa/scene.gltf", "instancingMode": "InstancedStatic"},
    {"id": "ROAD-TILE", "kind": "Prop", "name": "Straight road tile (from the road pack)", "attribution": {"author": "abbasyounis214", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/modular-city-road-pack-game-ready-d9df5cfa079f4da8a18ef1372c00d01c"}, "sourceUri": "../../input/sketchfab/Modular-City-Road-Pack-Game-Ready-d9df5cfa/scene.gltf", "instancingMode": "InstancedStatic", "sourceNode": "4in 2.007_6"},
    {"id": "CITY-STREET", "kind": "Environment", "name": "Lowpoly City Street Pack (Sketchfab, haykel1993, CC-BY)", "attribution": {"author": "haykel1993", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/lowpoly-city-street-pack-buildings-stylized-8e1ba8a437c4460eaaa643953eaf79d0"}, "sourceUri": "../../input/sketchfab/LOWPOLY-CITY-STREET-PACK-BUILDINGS-STYLIZED-8e1ba8a4/scene.gltf", "unitScale": 0.01, "instancingMode": "InstancedStatic"},
    {"id": "CITY-TREE", "kind": "Prop", "name": "Street tree (from the city street pack)", "attribution": {"author": "haykel1993", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/lowpoly-city-street-pack-buildings-stylized-8e1ba8a437c4460eaaa643953eaf79d0"}, "sourceUri": "../../input/sketchfab/LOWPOLY-CITY-STREET-PACK-BUILDINGS-STYLIZED-8e1ba8a4/scene.gltf", "sourceNode": "Tree_6A.007", "unitScale": 0.01, "instancingMode": "InstancedStatic"},
    {"id": "CITY-BENCH", "kind": "Prop", "name": "Bench (from the city street pack)", "attribution": {"author": "haykel1993", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/lowpoly-city-street-pack-buildings-stylized-8e1ba8a437c4460eaaa643953eaf79d0"}, "sourceUri": "../../input/sketchfab/LOWPOLY-CITY-STREET-PACK-BUILDINGS-STYLIZED-8e1ba8a4/scene.gltf", "sourceNode": "banca_01.004", "unitScale": 0.01, "instancingMode": "InstancedStatic"},
    {"id": "CITY-LAMP", "kind": "Prop", "name": "Street lamp (from the city street pack)", "attribution": {"author": "haykel1993", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/lowpoly-city-street-pack-buildings-stylized-8e1ba8a437c4460eaaa643953eaf79d0"}, "sourceUri": "../../input/sketchfab/LOWPOLY-CITY-STREET-PACK-BUILDINGS-STYLIZED-8e1ba8a4/scene.gltf", "sourceNode": "Light_01.006", "unitScale": 0.01, "instancingMode": "InstancedStatic"},
    {"id": "CITIZEN-M", "kind": "Character", "name": "Low Poly Male (Sketchfab, Loves_Art, CC-BY)", "attribution": {"author": "Loves_Art", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/low-poly-male-7d601a034c1c45e68151bddf386e48b3"}, "sourceUri": "../../input/sketchfab/Low-Poly-Male-7d601a03/scene.gltf", "clips": ["walking"], "unitScale": 0.55, "boneMap": {"spine": "mixamorig:Spine1_03", "chest": "mixamorig:Spine2_04", "neck": "mixamorig:Neck_05", "head": "mixamorig:Head_06", "upper_arm.L": "mixamorig:LeftArm_09", "forearm.L": "mixamorig:LeftForeArm_010", "upper_arm.R": "mixamorig:RightArm_033", "forearm.R": "mixamorig:RightForeArm_034", "thigh.L": "mixamorig:LeftUpLeg_056", "shin.L": "mixamorig:LeftLeg_00", "thigh.R": "mixamorig:RightUpLeg_060", "shin.R": "mixamorig:RightLeg_061"}, "poses": POSES},
    {"id": "CITIZEN-F", "kind": "Character", "name": "Low Poly Female (Sketchfab, Loves_Art, CC-BY)", "attribution": {"author": "Loves_Art", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/low-poly-female-07eeb124d210402bbc061e543d0b97a1"}, "sourceUri": "../../input/sketchfab/Low-Poly-Female-07eeb124/scene.gltf", "clips": ["walking"], "unitScale": 0.55, "boneMap": {"spine": "mixamorig:Spine1_03", "chest": "mixamorig:Spine2_04", "neck": "mixamorig:Neck_05", "head": "mixamorig:Head_06", "upper_arm.L": "mixamorig:LeftArm_09", "forearm.L": "mixamorig:LeftForeArm_010", "upper_arm.R": "mixamorig:RightArm_033", "forearm.R": "mixamorig:RightForeArm_034", "thigh.L": "mixamorig:LeftUpLeg_057", "shin.L": "mixamorig:LeftLeg_058", "thigh.R": "mixamorig:RightUpLeg_062", "shin.R": "mixamorig:RightLeg_063"}, "poses": POSES},
    {"id": "SUIT", "kind": "Character", "name": "Business Man (Sketchfab, manoeldarochadeoliveira, CC-BY)", "attribution": {"author": "manoeldarochadeoliveira", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/business-man-low-polygon-game-character-b6f6740f883b4749abac47af0045a9dd"}, "sourceUri": "../../input/sketchfab/Business-Man---Low-Polygon-game-character-b6f6740f/scene.gltf", "clips": ["Rig|idle", "Rig|cycle_talking", "Rig|Eyes blinking", "Rig|jump", "Rig|phonemes  - A-I", "Rig|phonemes  - C-G-D-K-N-S-T", "Rig|phonemes  - closed", "Rig|phonemes  - E", "Rig|phonemes  - F-V-D-Th", "Rig|phonemes  - I-D-Th", "Rig|phonemes  - M-P-B", "Rig|phonemes  - O", "Rig|phonemes  - Q", "Rig|phonemes  - stand", "Rig|phonemes  - U", "Rig|run", "Rig|sitting_end", "Rig|sitting_idle", "Rig|sitting_start", "Rig|Static_Pose", "Rig|step_left", "Rig|step_right", "Rig|turning_left", "Rig|turning_right", "Rig|walk"], "boneMap": {"spine": "Spine 1_03", "chest": "Chest_04", "neck": "Neck_05", "head": "Head_06", "upper_arm.L": {"node": "Upper_Arm_L_027", "sign": [-1, 1, -1]}, "forearm.L": "Lower_Arm_L_028", "upper_arm.R": {"node": "Upper_Arm_R_046", "sign": [-1, 1, -1]}, "forearm.R": "Lower_Arm_R_047", "thigh.L": {"node": "Upper_Leg_L_063", "axes": [2, 1, 0]}, "shin.L": {"node": "Lower_Leg_L_064", "axes": [2, 1, 0]}, "thigh.R": {"node": "Upper_Leg_R_067", "axes": [2, 1, 0]}, "shin.R": {"node": "Lower_Leg_R_068", "axes": [2, 1, 0]}}, "poses": POSES},
    {"id": "BG-BUMAN10", "kind": "Character", "name": "Background person Buman10 (Sketchfab, jungle_jim, CC-BY)", "attribution": {"author": "jungle_jim", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/background-people-add-on-for-blender-90c6afc1f0374bed98ecf404d9ce228c"}, "sourceUri": "../../input/sketchfab/Background-People-add-on-for-Blender-90c6afc1/scene.gltf", "sourceNode": "Armature", "clips": ["Scene"]},
    {"id": "BG-MAN10", "kind": "Character", "name": "Background person Man10 (Sketchfab, jungle_jim, CC-BY)", "attribution": {"author": "jungle_jim", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/background-people-add-on-for-blender-90c6afc1f0374bed98ecf404d9ce228c"}, "sourceUri": "../../input/sketchfab/Background-People-add-on-for-Blender-90c6afc1/scene.gltf", "sourceNode": "Armature.001", "clips": ["Scene"]},
    {"id": "BG-MAN11", "kind": "Character", "name": "Background person Man11 (Sketchfab, jungle_jim, CC-BY)", "attribution": {"author": "jungle_jim", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/background-people-add-on-for-blender-90c6afc1f0374bed98ecf404d9ce228c"}, "sourceUri": "../../input/sketchfab/Background-People-add-on-for-Blender-90c6afc1/scene.gltf", "sourceNode": "Armature.002", "clips": ["Scene"]},
    {"id": "BG-MAN12", "kind": "Character", "name": "Background person Man12 (Sketchfab, jungle_jim, CC-BY)", "attribution": {"author": "jungle_jim", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/background-people-add-on-for-blender-90c6afc1f0374bed98ecf404d9ce228c"}, "sourceUri": "../../input/sketchfab/Background-People-add-on-for-Blender-90c6afc1/scene.gltf", "sourceNode": "Armature.003", "clips": ["Scene"]},
    {"id": "BG-WOMAN10", "kind": "Character", "name": "Background person Woman10 (Sketchfab, jungle_jim, CC-BY)", "attribution": {"author": "jungle_jim", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/background-people-add-on-for-blender-90c6afc1f0374bed98ecf404d9ce228c"}, "sourceUri": "../../input/sketchfab/Background-People-add-on-for-Blender-90c6afc1/scene.gltf", "sourceNode": "Armature.004", "clips": ["Scene"]},
    {"id": "BG-BUWOMAN13", "kind": "Character", "name": "Background person Buwoman13 (Sketchfab, jungle_jim, CC-BY)", "attribution": {"author": "jungle_jim", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/background-people-add-on-for-blender-90c6afc1f0374bed98ecf404d9ce228c"}, "sourceUri": "../../input/sketchfab/Background-People-add-on-for-Blender-90c6afc1/scene.gltf", "sourceNode": "Armature.005", "clips": ["Scene"]},
    {"id": "BG-WOMAN14", "kind": "Character", "name": "Background person Woman14 (Sketchfab, jungle_jim, CC-BY)", "attribution": {"author": "jungle_jim", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/background-people-add-on-for-blender-90c6afc1f0374bed98ecf404d9ce228c"}, "sourceUri": "../../input/sketchfab/Background-People-add-on-for-Blender-90c6afc1/scene.gltf", "sourceNode": "Armature.006", "clips": ["Scene"]},
    {"id": "PROP-GUN", "kind": "Prop", "name": "Pistol proxy (box)", "sourceUri": "builtin:box"},
]

# B-019: the female rig's arms hang at X 45 where the male's hang at X 80 (80 swings hers behind her back). Found by trying values
# through the MCP `upsert_pose` tool on CITIZEN-F and rendering RED-LOOK (S-012); other poses keep their values.
FEMALE_POSES = {
    pid: {**pose, "boneOverrides": {b: [45, v[1], v[2]] if b.startswith("upper_arm") and v[0] == 80 else v for b, v in pose["boneOverrides"].items()}}
    for pid, pose in POSES.items()
}
for _a in LIBRARY:
    if _a["id"] == "CITIZEN-F":
        _a["poses"] = FEMALE_POSES

# T-049: the model point (metres) each pack bakes away from the item's origin; it lands on the placement position.
PIVOTS = {
    "ROAD-TILE": (7.845, 0, 2.095),  # the tile's vertices sit that far from its node origin
    "CITY-TREE": (0, 3.106, 0), "CITY-LAMP": (0, 3.106, 0), "CITY-BENCH": (0, 3.926, 0), "CITY-STREET": (0, 3.1, 0),  # ground level in the file
    **{a: (0, 0.44, 0) for a in BG_PEOPLE},  # Background People armatures sit 0.44 m up
}
for _a in LIBRARY:
    if _a["id"] in PIVOTS:
        _a["pivot"] = list(PIVOTS[_a["id"]])

# The timeline (seconds). Heroes walk east from NEO_X0 and stop at STOP_T; the crowd walks west forever.
NEO_X0, NEO_Z, MOR_Z, MOR_LEAD = -12.0, 1.2, 0.45, 0.6
STOP_T = 20.0
BUMP_T = 9.5  # a couple brushes Neo's shoulder
RED_T, RED_Z, RED_V = 17.5, 1.75, 1.1  # the woman in red passes Neo's right shoulder, 0.55 m off his lane
FREEZE_T = 23.5


def neo_x(t):
    return NEO_X0 + V * min(t, STOP_T)


def red_x(t):
    return neo_x(RED_T) - RED_V * (t - RED_T)


def tf(pos, rot_y=0.0, scale=(1, 1, 1)):
    return {"pos": [round(v, 3) for v in pos], "rot": [0, round(rot_y, 4), 0], "scale": list(scale)}


def placement(pid, asset, pos, rot_y=0.0, **extra):
    return {"id": pid, "assetId": asset, "transform": tf(pos, rot_y), **extra}


def camera(pos, target, focal=35):
    r = lambda v: [round(x, 3) for x in v]
    return {"id": "cam", "name": "cam", "pos": r(pos), "target": r(target), "rollDeg": 0, "focalLengthMm": focal, "sensorHeightMm": 24}


def path(pid, waypoints, speed, frames):
    """Moves `pid` along `waypoints` at `speed`; one waypoint with speed 0 holds it there (used for the freeze)."""
    return {"kind": "placement_path", "id": f"walk_{pid}", "startFrame": 0, "endFrame": frames - 1, "placementId": pid,
            "waypoints": [[round(v, 3) for v in w] for w in waypoints], "speedMetersPerSec": speed}


def straight(pid, x_at, z, t0, frames, speed):
    """A path for a walker whose x at time t is x_at(t)."""
    return path(pid, [(x_at(t0), 0, z), (x_at(t0 + frames / FPS), 0, z)], speed, frames)


def street():
    """Two rows of the straight road tile (a 9.4 m wide street from x=-38 to 38), props on the far side, the city far behind."""
    out = {}
    for i in range(-3, 4):
        x = i * TILE_LEN
        out[f"road_a{i + 3}"] = placement(f"road_a{i + 3}", "ROAD-TILE", (x, 0, -2.355))
        out[f"road_b{i + 3}"] = placement(f"road_b{i + 3}", "ROAD-TILE", (x, 0, 2.355), math.pi)
    for i, x in enumerate(range(-35, 36, 7)):
        asset = "CITY-TREE" if i % 2 == 0 else "CITY-LAMP"
        out[f"far_{i}"] = placement(f"far_{i}", asset, (x, 0, -5.6))
        if i % 3 == 1:
            out[f"bench_{i}"] = placement(f"bench_{i}", "CITY-BENCH", (x + 2.5, 0, -5.3))
    out["city"] = placement("city", "CITY-STREET", (0, 0, -250))  # the pack is ~600 m across
    return out


def crowd(rng):
    """The lockstep crowd: lanes of walkers heading west at V, same clip phase, some walking in pairs 0.5 m apart.
    Returns (placements, {pid: (x_at_t0, z)}) where x(t) = x0 - V * t."""
    places, walkers = {}, {}
    lanes = [-3.4, -2.3, -1.2, -0.2, 2.05, 3.1, 4.1]  # -0.2 passes Morpheus at 0.65 m, 2.05 passes Neo at 0.85 m
    n = 0
    for row, x0 in enumerate(range(-20, 70, 2)):
        for lane in lanes:
            if rng.random() < 0.35:
                continue
            members = [lane] + ([lane + 0.5] if rng.random() < 0.15 else [])  # a pair, shoulder to shoulder
            for z in members:
                pid = f"crowd_{n:03d}"
                n += 1
                asset = rng.choices(["CITIZEN-M", "CITIZEN-F", "SUIT"], [4, 4, 3])[0]
                x = x0 + rng.uniform(-0.4, 0.4)
                extra = {"poseOrAnim": "Rig|walk" if asset == "SUIT" else "walking", "animTimeSec": 0.0}  # lockstep: same phase
                if asset != "SUIT":
                    extra["materialOverrides"] = {"clothing": rng.choice(CLOTHES)}
                places[pid] = placement(pid, asset, (x, 0, z), WEST, **extra)
                walkers[pid] = (x, z)
    for i in range(10):
        pid = f"stand_{i:02d}"
        places[pid] = placement(pid, BG_PEOPLE[i % len(BG_PEOPLE)], (rng.uniform(-30, 30), 0, rng.uniform(-4.6, -4.1)),
                                rng.uniform(-0.6, 0.6), poseOrAnim="Scene", animTimeSec=round(rng.uniform(0, 2.0), 3))
    return places, walkers


def crowd_beats(walkers, t0, frames, frozen=False):
    if frozen:
        return [path(pid, [(x - V * t0, 0, z)], 0, frames) for pid, (x, z) in walkers.items()]
    return [straight(pid, lambda t, x=x: x - V * t, z, t0, frames, V) for pid, (x, z) in walkers.items()]


def hero_beats(t0, frames):
    """Neo and Morpheus walking east (or standing once stopped)."""
    t1 = t0 + frames / FPS
    speed = V if t1 <= STOP_T else 0
    return [straight("neo", neo_x, NEO_Z, t0, frames, speed),
            straight("morpheus", lambda t: neo_x(t) + MOR_LEAD, MOR_Z, t0, frames, speed)]


def scene(sid, name, places, cuts):
    return {"$comment": f"Generated by gen_scenes.py ({name}). Edit the generator, not this file.", "schemaVersion": 1, "id": sid,
            "name": name, "fps": FPS, "renderWidth": 960, "renderHeight": 540, "renderPass": "pbr", "placements": places,
            "lights": {"sun": {"id": "sun", "kind": "directional", "colorHex": "#E8F0E0", "intensity": 2.6, "pos": [-10, 14, 12],
                               "target": [0, 0, 0], "castShadow": True}},
            "cuts": cuts}


class Cuts:
    """Builds a scene's cuts back to back on the shared timeline."""

    def __init__(self, t0):
        self.t, self.cuts = t0, []

    def add(self, cid, name, frames, cams, beats, start_over=None, end_over=None):
        t0 = self.t
        self.cuts.append({"id": cid, "order": len(self.cuts) + 1, "name": name, "durationFrames": frames,
                          "deterministicSeed": len(self.cuts) + 1,
                          "start": {"camera": cams[0], "placements": start_over or {}},
                          "end": {"camera": cams[1], "placements": end_over or {}}, "beats": beats(t0, frames)})
        self.t += frames / FPS
        return t0


def build():
    base = street()
    crowd_places, walkers = crowd(random.Random(1999))
    walk = lambda t0, frames: hero_beats(t0, frames) + crowd_beats(walkers, t0, frames)
    heroes = {"neo": placement("neo", "CITIZEN-M", (neo_x(0), 0, NEO_Z), EAST, poseOrAnim="walking", materialOverrides={"clothing": BLACK}),
              "morpheus": placement("morpheus", "CITIZEN-M", (neo_x(0) + MOR_LEAD, 0, MOR_Z), EAST, poseOrAnim="walking",
                                    animTimeSec=0.4, materialOverrides={"clothing": BROWN})}
    pose = lambda pid, p: {pid: {"poseOrAnim": p}}
    scenes = {}

    # 1. The walk: a high wide shot of the lockstep crowd coming at them, then a tracking two-shot backing up ahead of them.
    c = Cuts(0.0)
    c.add("WALK-WIDE", "Wide, high: the crowd walks at them in lockstep", 96,
          (camera([6, 6.5, 6], [-10, 0.8, 0.5], 24), camera([6, 6.0, 6], [-6, 0.8, 0.5], 24)), walk)
    t = c.t
    c.add("WALK-TRACK", "Tracking two-shot: backing up ahead of them, passersby brush past", 96,
          (camera([neo_x(t) + 3.2, 1.55, 0.8], [neo_x(t), 1.35, 0.8], 32), camera([neo_x(t + 4) + 3.2, 1.55, 0.8], [neo_x(t + 4), 1.35, 0.8], 32)),
          walk)
    scenes["scene-1-walk"] = scene("matrix_1_walk", "Matrix 1: the walk", {**base, **crowd_places, **heroes}, c.cuts)

    # 2. The bump: a pair walks through Neo's lane; the near one clips his shoulder (0.25 m between their centres).
    c = Cuts(c.t)  # 8.0 s
    bx = neo_x(BUMP_T)
    pair = {"bump_a": (1.45, "SUIT", {}), "bump_b": (1.95, "CITIZEN-F", {"materialOverrides": {"clothing": "#3D405B"}})}
    bump_places = {pid: placement(pid, a, (bx + V * BUMP_T, 0, z), WEST, poseOrAnim="Rig|walk" if a == "SUIT" else "walking", **kw)
                   for pid, (z, a, kw) in pair.items()}
    bump_x = lambda t: bx - V * (t - BUMP_T)

    def bump_beats(t0, frames):
        out = walk(t0, frames)
        for pid, (z, _, _) in pair.items():
            # after the contact the pair sidesteps 0.3 m away from Neo's lane
            pts = [(bump_x(t0), 0, z), (bump_x(BUMP_T), 0, z), (bump_x(BUMP_T + 0.6), 0, z + 0.3), (bump_x(t0 + frames / FPS + 1), 0, z + 0.3)]
            out.append(path(pid, pts if t0 < BUMP_T else pts[2:], V, frames))
        return out

    t = c.t
    c.add("BUMP-FRONT", "Tracking, ahead of Neo: the pair walks into his shoulder", 72,
          (camera([neo_x(t) + 3.0, 1.7, 1.75], [neo_x(t), 1.3, 1.3], 40), camera([neo_x(t + 3) + 3.0, 1.7, 1.75], [neo_x(t + 3), 1.3, 1.3], 40)),
          bump_beats)
    t = c.t
    c.add("BUMP-LOOK", "Close, over Neo's shoulder: he glances back at them", 36,
          (camera([neo_x(t) + 1.4, 1.75, 2.1], [neo_x(t) - 1.5, 1.5, 1.6], 45), camera([neo_x(t + 1.5) + 1.4, 1.75, 2.1], [neo_x(t + 1.5) - 1.5, 1.5, 1.6], 45)),
          bump_beats, pose("neo", "look_back"), pose("neo", "look_back"))
    scenes["scene-2-bump"] = scene("matrix_2_bump", "Matrix 2: Neo is bumped by passersby", {**base, **crowd_places, **heroes, **bump_places}, c.cuts)

    # 3. The woman in red: Neo's POV as she comes through the crowd, a close shot as she passes and looks at him, then he turns to watch her go.
    c = Cuts(12.5)
    red = {"red": placement("red", "CITIZEN-F", (red_x(0), 0, RED_Z), WEST, poseOrAnim="walking", materialOverrides={"clothing": RED})}
    red_walk = lambda t0, frames: walk(t0, frames) + [straight("red", red_x, RED_Z, t0, frames, RED_V)]
    t = c.t
    c.add("RED-POV", "Neo's POV: the woman in red walks toward him through the crowd", 96,
          (camera([neo_x(t) + 0.35, 1.62, NEO_Z], [red_x(t), 1.45, RED_Z], 50), camera([neo_x(t + 4) + 0.35, 1.62, NEO_Z], [red_x(t + 4), 1.5, RED_Z], 50)),
          red_walk)
    t = c.t
    c.add("RED-LOOK", "Close, waist up: she passes and turns her head to look at him", 36,
          (camera([red_x(t) - 2.0, 1.6, RED_Z - 1.0], [red_x(t), 1.5, RED_Z], 60), camera([red_x(t + 1.5) - 2.0, 1.6, RED_Z - 1.0], [red_x(t + 1.5), 1.5, RED_Z], 60)),
          red_walk, pose("red", "look_r"), pose("red", "look_r"))
    t = c.t
    c.add("RED-WATCH", "Over Neo's right shoulder: he turns to watch her walk away", 48,
          (camera([neo_x(t) + 1.0, 1.75, NEO_Z + 0.55], [red_x(t), 1.4, RED_Z], 40), camera([neo_x(t + 2) + 1.0, 1.75, NEO_Z + 0.55], [red_x(t + 2), 1.4, RED_Z], 40)),
          red_walk, {"neo": {"poseOrAnim": "walking"}}, pose("neo", "look_back"))
    scenes["scene-3-red"] = scene("matrix_3_red", "Matrix 3: the woman in red", {**base, **crowd_places, **heroes, **red}, c.cuts)

    # 4. The agent: Morpheus asks if Neo was listening; Neo turns back to an agent aiming at his head; the program freezes.
    c = Cuts(STOP_T)
    nx = neo_x(STOP_T)
    ax = nx - 0.95  # the agent, right behind Neo, where she was looking from
    gun = (ax + 0.62, 1.37, NEO_Z + 0.17)  # at the aimed right hand; the box has its origin at its base
    agent = {"agent": placement("agent", "SUIT", (ax, 0, NEO_Z), EAST, poseOrAnim="aim"),
             "gun": placement("gun", "PROP-GUN", gun, 0, transform=tf(gun, 0, (0.22, 0.12, 0.04)), materialOverrides={"color": BLACK})}  # T-054
    away = {"agent": {"visible": False}, "gun": {"visible": False}}
    stopped = {"neo": {"poseOrAnim": "look_back"}, "morpheus": {"poseOrAnim": "look_r"}}
    c.add("AGENT-ASK", "Two-shot: Morpheus turns to Neo, who is still looking back", 48,
          (camera([nx + 3.0, 1.6, 0.8], [nx + 0.3, 1.45, 0.8], 40), camera([nx + 2.8, 1.6, 0.8], [nx + 0.3, 1.45, 0.8], 40)), walk,
          {**stopped, **away}, {**stopped, **away})
    turned = {"neo": {"poseOrAnim": "flinch", "transform": tf((nx, 0, NEO_Z), WEST)}, "morpheus": {"poseOrAnim": "look_r"}}
    c.add("AGENT-GUN", "Over Neo's shoulder: he turns back into an agent's gun", 36,
          (camera([nx + 0.55, 1.68, NEO_Z + 0.35], [ax, 1.55, NEO_Z], 35), camera([nx + 0.45, 1.66, NEO_Z + 0.3], [ax, 1.55, NEO_Z], 50)), walk,
          turned, turned)
    frozen = {pid: {"poseOrAnim": "stride"} for pid in walkers}
    c.add("FREEZE", "Wide: \"Freeze it\", the whole crowd stops mid-step", 60,
          (camera([nx + 5, 3.0, 5.5], [nx - 1, 1.0, 0.5], 28), camera([nx + 4, 2.6, 4.8], [nx - 0.5, 1.1, 0.8], 28)),
          lambda t0, f: hero_beats(t0, f) + crowd_beats(walkers, t0, f, frozen=True), {**turned, **frozen}, {**turned, **frozen})
    assert c.t >= FREEZE_T
    scenes["scene-4-agent"] = scene("matrix_4_agent", "Matrix 4: the woman is an agent", {**base, **crowd_places, **heroes, **agent}, c.cuts)
    return scenes


if __name__ == "__main__":
    OUT.mkdir(exist_ok=True)
    (OUT.parent / "library.json").write_text(json.dumps(LIBRARY, indent=2) + "\n")
    for name, doc in build().items():
        text = json.dumps(doc, indent=1) + "\n"
        (OUT / f"{name}.json").write_text(text)
        print(f"{name}.json: {len(doc['placements'])} placements, {len(doc['cuts'])} cuts, "
              f"{sum(len(c['beats']) for c in doc['cuts'])} beats, {len(text):,} bytes")
