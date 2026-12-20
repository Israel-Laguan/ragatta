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
# The reference crowd is nearly all dark business wear, with the odd light collar; never red.
CLOTHES = ["#15171C", "#1B2233", "#202020", "#2A2A2E", "#111318", "#30333A", "#15171C", "#1B2233", "#C8C8C0", "#3A3F4A"]
RED, BLACK, LEATHER = "#D0101A", "#111111", "#1A1A1F"

# The asset library, written to library.json next to this script (gitignored: it points at the untracked /input downloads).
# Every character shares one canonical pose table; each rig maps canonical bone names to its own nodes with `boneMap`.
POSES = {
    'stand': {"id": "stand", "label": "Standing, arms down", "boneOverrides": {"upper_arm.L": [75, 0, -8], "upper_arm.R": [75, 0, 8]}},
    'stride': {"id": "stride", "label": "Mid-stride (frozen walk)", "boneOverrides": {"upper_arm.L": [80, 0, 25], "upper_arm.R": [80, 0, 5], "thigh.L": [-22, 0, 0], "thigh.R": [22, 0, 0], "shin.L": [25, 0, 0]}},
    'look_l': {"id": "look_l", "label": "Head turned left", "boneOverrides": {"upper_arm.L": [80, 0, 10], "upper_arm.R": [80, 0, -10], "chest": [0, 20, 0], "neck": [0, 50, 0]}},
    'look_r': {"id": "look_r", "label": "Head turned right", "boneOverrides": {"upper_arm.L": [80, 0, 10], "upper_arm.R": [80, 0, -10], "chest": [0, -20, 0], "neck": [0, -50, 0]}},
    'look_back': {"id": "look_back", "label": "Looking back over the shoulder", "boneOverrides": {"upper_arm.L": [80, 0, 10], "upper_arm.R": [80, 0, -10], "chest": [0, 35, 0], "neck": [0, 60, 0]}},
    'aim': {"id": "aim", "label": "Right arm aimed forward", "boneOverrides": {"upper_arm.L": [80, 0, 10], "upper_arm.R": [0, 0, -85], "neck": [0, -10, 0]}},
    'flinch': {"id": "flinch", "label": "Flinch, arms half raised", "boneOverrides": {"upper_arm.L": [35, 0, 40], "upper_arm.R": [35, 0, -40], "chest": [-15, 0, 0], "neck": [-15, 0, 0]}},
    'aim_head': {"id": "aim_head", "label": "Gun arm raised to head height", "boneOverrides": {"upper_arm.L": [80, 0, 10], "upper_arm.R": [0, 0, -112], "neck": [0, -10, 0]}},
    'stand_look_r': {"id": "stand_look_r", "label": "Standing, looking right", "boneOverrides": {"upper_arm.L": [75, 0, -8], "upper_arm.R": [75, 0, 8], "neck": [0, -25, 0], "head": [0, -10, 0]}},
    'aim_head_3shot': {"id": "aim_head_3shot", "label": "Body parallel to building, head and right arm aimed at Neo", "boneOverrides": {"upper_arm.L": [80, 0, 10], "upper_arm.R": [0, 0, 68], "neck": [0, -55, 0], "head": [0, -25, 0]}},
}


def crowd_wait_poses(seed=1999, count=16):
    """Generate deterministic mathematical standing pose variations for CITIZEN-M/F and SUIT."""
    r = random.Random(seed)
    citizen_poses, suit_poses = {}, {}
    for i in range(count):
        ny, nx_p, nz = round(r.uniform(-32, 32), 1), round(r.uniform(-14, 18), 1), round(r.uniform(-6, 6), 1)
        cy, cx = round(r.uniform(-10, 10), 1), round(r.uniform(-5, 6), 1)
        alx, alz = round(r.uniform(60, 82), 1), round(r.uniform(-18, -4), 1)
        arx, arz = round(r.uniform(60, 82), 1), round(r.uniform(4, 18), 1)
        tlx, trx = round(r.uniform(-15, 14), 1), round(r.uniform(-15, 14), 1)
        slx, srx = round(r.uniform(0, 18), 1), round(r.uniform(0, 18), 1)
        bo = {
            "spine": [round(cx * 0.5, 1), round(cy * 0.5, 1), 0],
            "chest": [cx, cy, 0],
            "neck": [nx_p, ny, nz],
            "head": [round(nx_p * 0.4, 1), round(ny * 0.4, 1), 0],
            "upper_arm.L": [alx, round(r.uniform(-15, 15), 1), alz],
            "upper_arm.R": [arx, round(r.uniform(-15, 15), 1), arz],
            "thigh.L": [tlx, 0, round(r.uniform(-4, 4), 1)], "shin.L": [slx, 0, 0],
            "thigh.R": [trx, 0, round(r.uniform(-4, 4), 1)], "shin.R": [srx, 0, 0],
        }
        if r.random() < 0.70:
            side = "forearm.L" if r.random() < 0.5 else "forearm.R"
            bo[side] = [round(r.uniform(-55, -15), 1), round(r.uniform(-15, 15), 1), 0]
            if r.random() < 0.25:
                other = "forearm.R" if side == "forearm.L" else "forearm.L"
                bo[other] = [round(r.uniform(-40, -15), 1), round(r.uniform(-10, 10), 1), 0]
        citizen_poses[f"wait_{i:02d}"] = {"id": f"wait_{i:02d}", "label": f"Crowd stand {i}", "boneOverrides": bo}

        sbo = {
            "chest": [round(r.uniform(-5, 6), 1), round(r.uniform(-10, 10), 1), 0],
            "neck": [round(r.uniform(-14, 18), 1), round(r.uniform(-32, 32), 1), round(r.uniform(-6, 6), 1)],
            "head": [round(r.uniform(-6, 8), 1), round(r.uniform(-12, 12), 1), 0],
            "thigh.L": [round(r.uniform(-10, 10), 1), 0, 0], "shin.L": [round(r.uniform(0, 12), 1), 0, 0],
            "thigh.R": [round(r.uniform(-10, 10), 1), 0, 0], "shin.R": [round(r.uniform(0, 12), 1), 0, 0],
        }
        if r.random() < 0.65:
            side = "forearm.L" if r.random() < 0.5 else "forearm.R"
            sbo[side] = [round(r.uniform(-45, -12), 1), 0, 0]
            if r.random() < 0.25:
                other = "forearm.R" if side == "forearm.L" else "forearm.L"
                sbo[other] = [round(r.uniform(-35, -12), 1), 0, 0]
        suit_poses[f"suit_wait_{i:02d}"] = {"id": f"suit_wait_{i:02d}", "label": f"Suit stand {i}", "sourceClip": "Rig|idle", "boneOverrides": sbo}
    return citizen_poses, suit_poses


WAIT_CITIZEN_POSES, WAIT_SUIT_POSES = crowd_wait_poses()
POSES.update(WAIT_CITIZEN_POSES)
# Per-rig clip poses (T-051 layers overrides on a playing clip, B-017 samples one frame); clip names differ per rig.
def clip_poses(walk):
    return {
        "frozen": {"id": "frozen", "label": "Frozen mid-step (walk clip sampled)", "sourceClip": walk, "sampleTimeSec": 0.35},
        "walk_look_l": {"id": "walk_look_l", "label": "Walking, head turned left", "sourceClip": walk, "boneOverrides": {"chest": [0, 20, 0], "neck": [0, 50, 0]}},
        "walk_look_r": {"id": "walk_look_r", "label": "Walking, head turned right", "sourceClip": walk, "boneOverrides": {"chest": [0, -10, 0], "neck": [0, -25, 0]}},
        "walk_look_back": {"id": "walk_look_back", "label": "Walking, looking back", "sourceClip": walk, "boneOverrides": {"chest": [0, 35, 0], "neck": [0, 60, 0]}},
        "walk_bump_mor": {"id": "walk_bump_mor", "label": "Walking, head turned right toward Morpheus", "sourceClip": walk, "boneOverrides": {"neck": [0, -50, 0], "head": [0, -25, 0]}},
    }
LIBRARY = [
    {"id": "CITY-ROAD", "kind": "Environment", "name": "Modular City Road Pack (Sketchfab, abbasyounis214, CC-BY)", "attribution": {"author": "abbasyounis214", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/modular-city-road-pack-game-ready-d9df5cfa079f4da8a18ef1372c00d01c"}, "sourceUri": "../../input/sketchfab/Modular-City-Road-Pack-Game-Ready-d9df5cfa/scene.gltf", "instancingMode": "InstancedStatic"},
    {"id": "ROAD-TILE", "kind": "Prop", "name": "Straight road tile (from the road pack)", "attribution": {"author": "abbasyounis214", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/modular-city-road-pack-game-ready-d9df5cfa079f4da8a18ef1372c00d01c"}, "sourceUri": "../../input/sketchfab/Modular-City-Road-Pack-Game-Ready-d9df5cfa/scene.gltf", "instancingMode": "InstancedStatic", "sourceNode": "4in 2.007_6"},
    {"id": "CITY-STREET", "kind": "Environment", "name": "Lowpoly City Street Pack (Sketchfab, haykel1993, CC-BY)", "attribution": {"author": "haykel1993", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/lowpoly-city-street-pack-buildings-stylized-8e1ba8a437c4460eaaa643953eaf79d0"}, "sourceUri": "../../input/sketchfab/LOWPOLY-CITY-STREET-PACK-BUILDINGS-STYLIZED-8e1ba8a4/scene.gltf", "unitScale": 0.01, "instancingMode": "InstancedStatic"},
    {"id": "CITY-TREE", "kind": "Prop", "name": "Street tree (from the city street pack)", "attribution": {"author": "haykel1993", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/lowpoly-city-street-pack-buildings-stylized-8e1ba8a437c4460eaaa643953eaf79d0"}, "sourceUri": "../../input/sketchfab/LOWPOLY-CITY-STREET-PACK-BUILDINGS-STYLIZED-8e1ba8a4/scene.gltf", "sourceNode": "Tree_6A.007", "unitScale": 0.01, "instancingMode": "InstancedStatic"},
    {"id": "CITY-BENCH", "kind": "Prop", "name": "Bench (from the city street pack)", "attribution": {"author": "haykel1993", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/lowpoly-city-street-pack-buildings-stylized-8e1ba8a437c4460eaaa643953eaf79d0"}, "sourceUri": "../../input/sketchfab/LOWPOLY-CITY-STREET-PACK-BUILDINGS-STYLIZED-8e1ba8a4/scene.gltf", "sourceNode": "banca_01.004", "unitScale": 0.01, "instancingMode": "InstancedStatic"},
    {"id": "CITY-LAMP", "kind": "Prop", "name": "Street lamp (from the city street pack)", "attribution": {"author": "haykel1993", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/lowpoly-city-street-pack-buildings-stylized-8e1ba8a437c4460eaaa643953eaf79d0"}, "sourceUri": "../../input/sketchfab/LOWPOLY-CITY-STREET-PACK-BUILDINGS-STYLIZED-8e1ba8a4/scene.gltf", "sourceNode": "Light_01.006", "unitScale": 0.01, "instancingMode": "InstancedStatic"},
    {"id": "CITIZEN-M", "kind": "Character", "name": "Low Poly Male (Sketchfab, Loves_Art, CC-BY)", "attribution": {"author": "Loves_Art", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/low-poly-male-7d601a034c1c45e68151bddf386e48b3"}, "sourceUri": "../../input/sketchfab/Low-Poly-Male-7d601a03/scene.gltf", "clips": ["walking"], "unitScale": 0.55, "boneMap": {"spine": "mixamorig:Spine1_03", "chest": "mixamorig:Spine2_04", "neck": "mixamorig:Neck_05", "head": "mixamorig:Head_06", "hand.L": "mixamorig:LeftHand_011", "hand.R": "mixamorig:RightHand_035", "upper_arm.L": "mixamorig:LeftArm_09", "forearm.L": "mixamorig:LeftForeArm_010", "upper_arm.R": "mixamorig:RightArm_033", "forearm.R": "mixamorig:RightForeArm_034", "thigh.L": "mixamorig:LeftUpLeg_056", "shin.L": "mixamorig:LeftLeg_00", "thigh.R": "mixamorig:RightUpLeg_060", "shin.R": "mixamorig:RightLeg_061"}, "poses": POSES},
    {"id": "CITIZEN-F", "kind": "Character", "name": "Low Poly Female (Sketchfab, Loves_Art, CC-BY)", "attribution": {"author": "Loves_Art", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/low-poly-female-07eeb124d210402bbc061e543d0b97a1"}, "sourceUri": "../../input/sketchfab/Low-Poly-Female-07eeb124/scene.gltf", "clips": ["walking"], "unitScale": 0.55, "boneMap": {"spine": "mixamorig:Spine1_03", "chest": "mixamorig:Spine2_04", "neck": "mixamorig:Neck_05", "head": "mixamorig:Head_06", "hand.L": "mixamorig:LeftHand_011", "hand.R": "mixamorig:RightHand_035", "upper_arm.L": "mixamorig:LeftArm_09", "forearm.L": "mixamorig:LeftForeArm_010", "upper_arm.R": "mixamorig:RightArm_033", "forearm.R": "mixamorig:RightForeArm_034", "thigh.L": "mixamorig:LeftUpLeg_057", "shin.L": "mixamorig:LeftLeg_058", "thigh.R": "mixamorig:RightUpLeg_062", "shin.R": "mixamorig:RightLeg_063"}, "poses": POSES},
    {"id": "SUIT", "kind": "Character", "name": "Business Man (Sketchfab, manoeldarochadeoliveira, CC-BY)", "attribution": {"author": "manoeldarochadeoliveira", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/business-man-low-polygon-game-character-b6f6740f883b4749abac47af0045a9dd"}, "sourceUri": "../../input/sketchfab/Business-Man---Low-Polygon-game-character-b6f6740f/scene.gltf", "clips": ["Rig|idle", "Rig|cycle_talking", "Rig|Eyes blinking", "Rig|jump", "Rig|phonemes  - A-I", "Rig|phonemes  - C-G-D-K-N-S-T", "Rig|phonemes  - closed", "Rig|phonemes  - E", "Rig|phonemes  - F-V-D-Th", "Rig|phonemes  - I-D-Th", "Rig|phonemes  - M-P-B", "Rig|phonemes  - O", "Rig|phonemes  - Q", "Rig|phonemes  - stand", "Rig|phonemes  - U", "Rig|run", "Rig|sitting_end", "Rig|sitting_idle", "Rig|sitting_start", "Rig|Static_Pose", "Rig|step_left", "Rig|step_right", "Rig|turning_left", "Rig|turning_right", "Rig|walk"], "boneMap": {"spine": "Spine 1_03", "chest": "Chest_04", "neck": "Neck_05", "head": "Head_06", "eye.L": "Eye_L_015", "eye.R": "Eye_R_016", "hand.L": "Hand_L_029", "hand.R": "Hand_R_048", "upper_arm.L": {"node": "Upper_Arm_L_027", "sign": [-1, 1, -1]}, "forearm.L": "Lower_Arm_L_028", "upper_arm.R": {"node": "Upper_Arm_R_046", "sign": [-1, 1, -1]}, "forearm.R": "Lower_Arm_R_047", "thigh.L": {"node": "Upper_Leg_L_063", "axes": [2, 1, 0]}, "shin.L": {"node": "Lower_Leg_L_064", "axes": [2, 1, 0]}, "thigh.R": {"node": "Upper_Leg_R_067", "axes": [2, 1, 0]}, "shin.R": {"node": "Lower_Leg_R_068", "axes": [2, 1, 0]}}, "poses": POSES},
    {"id": "BG-BUMAN10", "kind": "Character", "name": "Background person Buman10 (Sketchfab, jungle_jim, CC-BY)", "attribution": {"author": "jungle_jim", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/background-people-add-on-for-blender-90c6afc1f0374bed98ecf404d9ce228c"}, "sourceUri": "../../input/sketchfab/Background-People-add-on-for-Blender-90c6afc1/scene.gltf", "sourceNode": "Armature", "clips": ["Scene"]},
    {"id": "BG-MAN10", "kind": "Character", "name": "Background person Man10 (Sketchfab, jungle_jim, CC-BY)", "attribution": {"author": "jungle_jim", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/background-people-add-on-for-blender-90c6afc1f0374bed98ecf404d9ce228c"}, "sourceUri": "../../input/sketchfab/Background-People-add-on-for-Blender-90c6afc1/scene.gltf", "sourceNode": "Armature.001", "clips": ["Scene"]},
    {"id": "BG-MAN11", "kind": "Character", "name": "Background person Man11 (Sketchfab, jungle_jim, CC-BY)", "attribution": {"author": "jungle_jim", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/background-people-add-on-for-blender-90c6afc1f0374bed98ecf404d9ce228c"}, "sourceUri": "../../input/sketchfab/Background-People-add-on-for-Blender-90c6afc1/scene.gltf", "sourceNode": "Armature.002", "clips": ["Scene"]},
    {"id": "BG-MAN12", "kind": "Character", "name": "Background person Man12 (Sketchfab, jungle_jim, CC-BY)", "attribution": {"author": "jungle_jim", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/background-people-add-on-for-blender-90c6afc1f0374bed98ecf404d9ce228c"}, "sourceUri": "../../input/sketchfab/Background-People-add-on-for-Blender-90c6afc1/scene.gltf", "sourceNode": "Armature.003", "clips": ["Scene"]},
    {"id": "BG-WOMAN10", "kind": "Character", "name": "Background person Woman10 (Sketchfab, jungle_jim, CC-BY)", "attribution": {"author": "jungle_jim", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/background-people-add-on-for-blender-90c6afc1f0374bed98ecf404d9ce228c"}, "sourceUri": "../../input/sketchfab/Background-People-add-on-for-Blender-90c6afc1/scene.gltf", "sourceNode": "Armature.004", "clips": ["Scene"]},
    {"id": "BG-BUWOMAN13", "kind": "Character", "name": "Background person Buwoman13 (Sketchfab, jungle_jim, CC-BY)", "attribution": {"author": "jungle_jim", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/background-people-add-on-for-blender-90c6afc1f0374bed98ecf404d9ce228c"}, "sourceUri": "../../input/sketchfab/Background-People-add-on-for-Blender-90c6afc1/scene.gltf", "sourceNode": "Armature.005", "clips": ["Scene"]},
    {"id": "BG-WOMAN14", "kind": "Character", "name": "Background person Woman14 (Sketchfab, jungle_jim, CC-BY)", "attribution": {"author": "jungle_jim", "license": "CC Attribution", "sourceUrl": "https://sketchfab.com/3d-models/background-people-add-on-for-blender-90c6afc1f0374bed98ecf404d9ce228c"}, "sourceUri": "../../input/sketchfab/Background-People-add-on-for-Blender-90c6afc1/scene.gltf", "sourceNode": "Armature.006", "clips": ["Scene"]},
    {"id": "PROP-GUN", "kind": "Prop", "name": "Pistol proxy (box)", "sourceUri": "builtin:box"},
    {"id": "PROP-BOX", "kind": "Prop", "name": "Architectural block (box)", "sourceUri": "builtin:box"},
]

# B-019: the female rig's arms hang at X 45 where the male's hang at X 80 (80 swings hers behind her back). Found by trying values
# through the MCP `upsert_pose` tool on CITIZEN-F and rendering RED-LOOK (S-012); other poses keep their values.
FEMALE_POSES = {
    pid: {**pose, "boneOverrides": {b: [round(45 + (v[0] - 75) * 0.5, 1), v[1], v[2]] if b.startswith("upper_arm") and v[0] >= 65 else v for b, v in pose["boneOverrides"].items()}}
    for pid, pose in POSES.items()
}
for _a in LIBRARY:
    if _a["id"] == "CITIZEN-F":
        _a["poses"] = FEMALE_POSES
    if _a["id"] == "SUIT":
        _a["poses"] = {**_a["poses"], **WAIT_SUIT_POSES}
    if _a["id"] in ("CITIZEN-M", "CITIZEN-F", "SUIT"):
        _a["poses"] = {**_a["poses"], **clip_poses("Rig|walk" if _a["id"] == "SUIT" else "walking")}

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
# Walking east, +z is Neo's right: Morpheus walks a step ahead on his right; passersby and the woman in red pass on his left (as in the film).
NEO_X0, NEO_Z, MOR_Z, MOR_LEAD = -12.0, 1.2, 1.95, 0.6
STOP_T = 20.0
BUMP_T = 9.5  # a couple brushes Neo's left shoulder
RED_T, RED_Z, RED_V = 18.10, 2.55, 1.1  # the woman in red passes on Neo's right, close to the building facade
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


def box_place(pid, pos, scale, color, rot_y=0.0):
    return placement(pid, "PROP-BOX", pos, rot_y, transform=tf(pos, rot_y, scale), materialOverrides={"color": color})


def facade(out, prefix, wall_z, x_start=-36, x_end=40, step=4.5, face_dir=-1):
    """Sandstone building facade with pilasters, cornice, and recessed dark windows."""
    cx = (x_start + x_end) / 2
    span = x_end - x_start
    out[f"{prefix}_wall"] = box_place(f"{prefix}_wall", (cx, 0, wall_z - face_dir * 0.5), (span, 12.0, 1.0), "#6D6659")
    out[f"{prefix}_ledge"] = box_place(f"{prefix}_ledge", (cx, 4.25, wall_z + face_dir * 0.12), (span, 0.35, 0.35), "#5E584D")
    x = x_start
    i = 0
    while x <= x_end:
        out[f"{prefix}_pil_{i}"] = box_place(f"{prefix}_pil_{i}", (x, 0, wall_z + face_dir * 0.18), (1.05, 12.0, 0.45), "#7B7365")
        if x + step * 0.5 <= x_end:
            wx = x + step * 0.5
            out[f"{prefix}_win1_{i}"] = box_place(f"{prefix}_win1_{i}", (wx, 0.85, wall_z + face_dir * 0.02), (2.3, 3.1, 0.10), "#1A1F22")
            out[f"{prefix}_win2_{i}"] = box_place(f"{prefix}_win2_{i}", (wx, 4.90, wall_z + face_dir * 0.02), (2.3, 3.1, 0.10), "#1A1F22")
        x += step
        i += 1


def street(wall_z=4.9):
    """Sidewalk + sandstone building facade on +z, roadway shifted to -z, far buildings across the street."""
    out = {}
    for i in range(-3, 4):
        x = i * TILE_LEN
        out[f"road_a{i + 3}"] = placement(f"road_a{i + 3}", "ROAD-TILE", (x, 0, -5.8))
        out[f"road_b{i + 3}"] = placement(f"road_b{i + 3}", "ROAD-TILE", (x, 0, -10.5), math.pi)
    out["sidewalk"] = box_place("sidewalk", (2.0, -0.16, (wall_z - 1.6) / 2), (80.0, 0.16, wall_z + 2.4), "#6E6C66")
    out["kerb"] = box_place("kerb", (2.0, -0.14, -1.6), (80.0, 0.18, 0.25), "#827F77")
    facade(out, "bldg_r", wall_z, face_dir=-1)
    facade(out, "bldg_l", -13.5, step=6.0, face_dir=1)
    for i, x in enumerate(range(-35, 36, 14)):
        out[f"lamp_{i}"] = placement(f"lamp_{i}", "CITY-LAMP", (x, 0, -1.55))
        out[f"tree_{i}"] = placement(f"tree_{i}", "CITY-TREE", (x + 5.0, 0, -12.5))
    out["city"] = placement("city", "CITY-STREET", (0, 0, -250))  # the pack is ~600 m across
    return out


def crowd(rng):
    """The lockstep crowd: lanes of walkers heading west at V, same clip phase, some walking in pairs 0.5 m apart.
    Returns (placements, {pid: (x_at_t0, z)}) where x(t) = x0 - V * t."""
    places, walkers = {}, {}
    lanes = [-3.4, -2.4, -1.4, -0.35, 2.75, 3.6, 4.3]  # -0.35 passes the woman in red at 0.9 m, 2.75 passes Morpheus at 0.8 m
    n = 0
    for row, x0 in enumerate(range(-20, 70, 2)):
        for lane in lanes:
            if rng.random() < 0.35:
                continue
            members = [lane] + ([lane + 0.5] if rng.random() < 0.15 else [])  # a pair, shoulder to shoulder
            for z in members:
                pid = f"crowd_{n:03d}"
                n += 1
                asset = rng.choices(["CITIZEN-M", "CITIZEN-F", "SUIT"], [3, 3, 5])[0]  # mostly suits, like the reference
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
        # every cut of the stopped crowd shows it where it froze, whichever cut it is
        return [path(pid, [(x - V * FREEZE_T, 0, z)], 0, frames) for pid, (x, z) in walkers.items()]
    return [straight(pid, lambda t, x=x: x - V * t, z, t0, frames, V) for pid, (x, z) in walkers.items()]


def hero_beats(t0, frames):
    """Neo and Morpheus walking east (or standing once stopped)."""
    t1 = t0 + frames / FPS
    speed = V if t1 <= STOP_T else 0
    return [straight("neo", neo_x, NEO_Z, t0, frames, speed),
            straight("morpheus", lambda t: neo_x(t) + MOR_LEAD, MOR_Z, t0, frames, speed)]


def scene(sid, name, places, cuts):
    return {"$comment": f"Generated by gen_scenes.py ({name}). Edit the generator, not this file.", "schemaVersion": 2, "id": sid,
            "name": name, "fps": FPS, "renderWidth": 960, "renderHeight": 402, "renderPass": "pbr", "placements": places,  # 2.39:1, the film's frame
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
    rng = random.Random(1999)
    crowd_places, walkers = crowd(rng)
    walk = lambda t0, frames: hero_beats(t0, frames) + crowd_beats(walkers, t0, frames)
    heroes = {"neo": placement("neo", "CITIZEN-M", (neo_x(0), 0, NEO_Z), EAST, poseOrAnim="walking", materialOverrides={"clothing": BLACK}),
              "morpheus": placement("morpheus", "CITIZEN-M", (neo_x(0) + MOR_LEAD, 0, MOR_Z), EAST, poseOrAnim="walking",
                                    animTimeSec=0.4, materialOverrides={"clothing": LEATHER})}
    pose = lambda pid, p: {pid: {"poseOrAnim": p}}
    scenes = {}

    # 1. The walk. CROSSWALK matches the reference's opening POV: a wall of suits waiting at the kerb, seen on a long lens.
    #    The walking crowd is parked 40 m further down the street, behind the wall, so nothing stands between Neo and it.
    wait = {}
    dark_clothes = [c for c in CLOTHES if c != "#C8C8C0"]
    for r in range(6):
        for k in range(15):
            pid = f"wait_{r}{k:02d}"
            weights = [3, 4, 5]
            asset = rng.choices(["CITIZEN-M", "CITIZEN-F", "SUIT"], weights)[0]
            extra = ({"poseOrAnim": f"suit_wait_{rng.randrange(16):02d}", "animTimeSec": round(rng.uniform(0, 1.0), 3)} if asset == "SUIT"
                     else {"poseOrAnim": f"wait_{rng.randrange(16):02d}", "materialOverrides": {"clothing": rng.choice(dark_clothes)}})
            stagger = (r % 2) * 0.23
            wait[pid] = placement(pid, asset, (NEO_X0 + 7.5 + r * 0.62 + rng.uniform(-0.10, 0.10), 0, -2.4 + k * 0.46 + stagger + rng.uniform(-0.06, 0.06)),
                                  WEST + rng.uniform(-0.28, 0.28), **extra)
    gone = {pid: {"visible": False} for pid in wait}  # shown first, hidden after: not the B-015 direction

    def crosswalk_beats(t0, frames):
        hold = lambda pid, x, z: path(pid, [(x, 0, z)], 0, frames)
        return [hold("neo", NEO_X0 - 4.0, NEO_Z), hold("morpheus", NEO_X0 - 4.0, MOR_Z)] + \
            [hold(pid, x + 40, z) for pid, (x, z) in walkers.items()]

    c = Cuts(-2.0)
    cam = camera([NEO_X0 - 2.5, 1.60, NEO_Z + 0.3], [NEO_X0 + 8, 1.65, 0.9], 110)
    c.add("CROSSWALK", "Neo's POV, long lens: a wall of suits waits at the crossing (ref shot 2)", 48, (cam, cam), crosswalk_beats)
    c.add("WALK-WIDE", "Wide, high: the crowd walks at them in lockstep", 96,
          (camera([6, 6.5, -5.5], [-10, 0.8, 1.5], 24), camera([6, 6.0, -5.5], [-6, 0.8, 1.5], 24)), walk, gone, gone)
    t = c.t
    c.add("WALK-TRACK", "Tracking two-shot: backing up ahead of them, passersby brush past", 96,
          (camera([neo_x(t) + 3.2, 1.55, 1.6], [neo_x(t), 1.35, 1.6], 32), camera([neo_x(t + 4) + 3.2, 1.55, 1.6], [neo_x(t + 4), 1.35, 1.6], 32)),
          walk, gone, gone)
    scenes["scene-1-walk"] = scene("matrix_1_walk", "Matrix 1: the walk", {**base, **crowd_places, **heroes, **wait}, c.cuts)

    # 2. The bump. BUMP-OTS matches the reference: handheld just behind Neo's right shoulder, Morpheus a step ahead on the right,
    #    a pair coming down his left side; the near one clips his shoulder (0.25 m between centres).
    c = Cuts(BUMP_T - 1.5)
    bx = neo_x(BUMP_T)
    pair = {"bump_a": (0.72, 0.18, "CITIZEN-F", {"materialOverrides": {"clothing": "#DCDCD6"}}),
            "bump_b": (0.40, 0.55, "SUIT", {}),
            "bump_c": (0.96, 0.65, "CITIZEN-F", {"materialOverrides": {"clothing": "#15171C"}}),
            "bump_d": (1.30, 1.35, "CITIZEN-M", {"materialOverrides": {"clothing": "#111318"}})}
    bump_places = {pid: placement(pid, a, (bx + dx + V * BUMP_T, 0, z), WEST, poseOrAnim="Rig|walk" if a == "SUIT" else "walking", **kw)
                   for pid, (z, dx, a, kw) in pair.items()}
    bump_places["bump_a"]["transform"]["scale"] = [0.86, 0.86, 0.86]
    bump_x = lambda t, dx=0.0: bx + dx - V * (t - BUMP_T)

    bump_walkers = {pid: v for pid, v in walkers.items() if v[1] < 2.5}
    bump_crowd = {pid: p for pid, p in crowd_places.items() if pid not in walkers or pid in bump_walkers}
    bump_walk = lambda t0, frames: hero_beats(t0, frames) + crowd_beats(bump_walkers, t0, frames)

    def bump_beats(t0, frames):
        out = bump_walk(t0, frames)
        for pid, (z, dx, _, _) in pair.items():
            # after the contact the pair sidesteps 0.3 m away from Neo's lane
            pts = [(bump_x(t0, dx), 0, z), (bump_x(BUMP_T, dx), 0, z), (bump_x(BUMP_T + 0.6, dx), 0, z - 0.3), (bump_x(t0 + frames / FPS + 1, dx), 0, z - 0.3)]
            # a cut that starts after the contact continues from where the pair is then, already sidestepped
            out.append(path(pid, pts if t0 < BUMP_T else [(bump_x(t0, dx), 0, z - 0.3), pts[3]], V, frames))
        return out

    t = c.t
    # just behind and left of Neo: his back fills centre-right, Morpheus beyond it on the right, the pair comes down the left
    ots = lambda t: camera([neo_x(t) - 0.44, 1.44, NEO_Z - 0.28], [neo_x(t) + 5.0, 1.46, NEO_Z + 0.85], 45)
    neo_bump = {"neo": {"poseOrAnim": "walk_bump_mor", "transform": tf((neo_x(t), 0, NEO_Z), EAST + 0.52)}}
    c.add("BUMP-OTS", "Handheld, just behind Neo: the pair brushes past his left (ref f-032)", 72, (ots(t), ots(t + 3)), bump_beats,
          neo_bump, neo_bump)
    t = c.t
    c.add("BUMP-LOOK", "Ahead of Neo: walking, he glances back at them", 36,
          (camera([neo_x(t) + 1.4, 1.75, 0.6], [neo_x(t) - 1.5, 1.5, 1.0], 45), camera([neo_x(t + 1.5) + 1.4, 1.75, 0.6], [neo_x(t + 1.5) - 1.5, 1.5, 1.0], 45)),
          bump_beats, pose("neo", "walk_look_back"), pose("neo", "walk_look_back"))
    scenes["scene-2-bump"] = scene("matrix_2_bump", "Matrix 2: Neo is bumped by passersby", {**street(wall_z=2.85), **bump_crowd, **heroes, **bump_places}, c.cuts)

    # 3. The woman in red. RED-LOOK matches the reference: Neo's POV, waist up, she is frame left ~2.4 m away, walking at him,
    #    head turned to him (overrides layered on her walk clip, T-051).
    c = Cuts(12.5)
    red = {"red": placement("red", "CITIZEN-F", (red_x(0), 0, RED_Z), WEST, poseOrAnim="walking", materialOverrides={"clothing": RED})}
    # Extra dark-clothed walkers around and behind her on the sidewalk near the building wall
    red_escorts = [
        ("red_dark_0", 2.15, 0.55, "CITIZEN-M", WEST, "#15171C"),
        ("red_dark_1", 3.10, 0.25, "CITIZEN-M", EAST, "#111318"),
        ("red_dark_2", 3.45, 0.75, "CITIZEN-M", EAST, "#1B2233"),
        ("red_dark_3", 3.70, -0.25, "CITIZEN-F", WEST, "#15171C"),
    ]
    for pid, z, dx, asset, rot, col in red_escorts:
        red[pid] = placement(pid, asset, (red_x(0) + dx, 0, z), rot, poseOrAnim="walking", animTimeSec=0.2,
                             materialOverrides={"clothing": col})
    red_walk = lambda t0, frames: walk(t0, frames) + [straight("red", red_x, RED_Z, t0, frames, RED_V)] + [
        straight(pid, lambda t, dx=dx: red_x(t) + dx, z, t0, frames, RED_V) for pid, z, dx, _, _, _ in red_escorts
    ]
    t = c.t
    c.add("RED-POV", "Neo's POV: the woman in red walks toward him through the crowd", 96,
          (camera([neo_x(t) + 2.5, 1.58, NEO_Z], [red_x(t), 1.42, RED_Z], 70), camera([neo_x(t + 4) + 2.5, 1.58, NEO_Z], [red_x(t + 4), 1.45, RED_Z], 70)),
          red_walk)
    t = c.t
    pov = lambda t: camera([neo_x(t) + 0.65, 1.50, NEO_Z + 0.25], [neo_x(t) + 4.3, 1.40, NEO_Z + 4.5], 50)
    c.add("RED-LOOK", "Neo's POV, waist up: she passes on his right near the building and looks at him (ref f-075)", 24, (pov(t), pov(t + 1)),
          red_walk, pose("red", "walk_look_r"), pose("red", "walk_look_r"))
    t = c.t
    c.add("RED-WATCH", "Over Neo's shoulder: walking on, he turns to watch her go", 48,
          (camera([neo_x(t) + 1.0, 1.75, NEO_Z - 0.45], [red_x(t), 1.4, RED_Z], 40), camera([neo_x(t + 2) + 1.0, 1.75, NEO_Z - 0.45], [red_x(t + 2), 1.4, RED_Z], 40)),
          red_walk, {"neo": {"poseOrAnim": "walking"}}, pose("neo", "walk_look_back"))
    scenes["scene-3-red"] = scene("matrix_3_red", "Matrix 3: the woman in red", {**base, **crowd_places, **heroes, **red}, c.cuts)

    # 4. The agent: Morpheus asks; Neo turns into the gun; "freeze it"; then the frozen three-shot (ref shot 10).
    c = Cuts(STOP_T)
    nx = neo_x(STOP_T)
    ax = nx - 1.00  # the agent, an arm and a gun's length from Neo
    gun = (ax + 0.57, 1.52, NEO_Z + 0.18)  # at the raised right hand; the box has its origin at its base
    agent = {"agent": placement("agent", "SUIT", (ax, 0, NEO_Z), EAST, poseOrAnim="aim_head"),
             "gun": placement("gun", "PROP-GUN", gun, 0, transform=tf(gun, 0, (0.15, 0.06, 0.03)), materialOverrides={"color": BLACK})}  # T-054
    bg_frozen_specs = [
        ("bg_f0", nx + 0.45, NEO_Z + 1.85, "CITIZEN-M", "#111318"),
        ("bg_f1", nx - 0.15, NEO_Z + 2.15, "CITIZEN-F", "#15171C"),
        ("bg_f2", nx - 0.75, NEO_Z + 1.65, "SUIT", None),
        ("bg_f3", nx - 1.25, NEO_Z + 2.05, "CITIZEN-M", "#1B2233"),
        ("bg_f4", nx - 1.75, NEO_Z + 1.75, "CITIZEN-F", "#15171C"),
        ("bg_f5", nx - 2.20, NEO_Z + 2.20, "SUIT", None),
    ]
    for pid, bx_f, bz_f, asset, col in bg_frozen_specs:
        kw = {"materialOverrides": {"clothing": col}} if col else {}
        agent[pid] = placement(pid, asset, (bx_f, 0, bz_f), WEST, poseOrAnim="frozen", **kw)
    away = {"agent": {"visible": False}, "gun": {"visible": False}}
    stopped = {"neo": {"poseOrAnim": "look_back"}, "morpheus": {"poseOrAnim": "look_l"}}
    c.add("AGENT-ASK", "Two-shot: Morpheus turns to Neo, who is still looking back", 48,
          (camera([nx + 3.0, 1.6, 1.6], [nx + 0.3, 1.45, 1.6], 40), camera([nx + 2.8, 1.6, 1.6], [nx + 0.3, 1.45, 1.6], 40)), walk,
          {**stopped, **away}, {**stopped, **away})
    turned = {"neo": {"poseOrAnim": "flinch", "transform": tf((nx, 0, NEO_Z), WEST)}, "morpheus": {"poseOrAnim": "look_l"}}
    c.add("AGENT-GUN", "Over Neo's shoulder: he turns back into an agent's gun", 36,
          (camera([nx + 0.55, 1.68, NEO_Z + 0.35], [ax, 1.55, NEO_Z], 35), camera([nx + 0.45, 1.66, NEO_Z + 0.3], [ax, 1.55, NEO_Z], 50)), walk,
          turned, turned)
    frozen = {pid: {"poseOrAnim": "frozen"} for pid in walkers}  # B-017: each rig's walk clip sampled mid-step
    still = lambda t0, f: hero_beats(t0, f) + crowd_beats(walkers, t0, f, frozen=True)
    c.add("FREEZE", "Wide: \"Freeze it\", the whole crowd stops mid-step", 60,
          (camera([nx + 5, 3.0, -4.5], [nx - 1, 1.0, 1.5], 28), camera([nx + 4, 2.6, -4.0], [nx - 0.5, 1.1, 1.5], 28)),
          still, {**turned, **frozen}, {**turned, **frozen})
    # Camera on Neo's left (-z) looking across: Neo foreground left with his back half to us, the agent right aiming at his head,
    # Morpheus between and behind them facing camera, the frozen crowd behind.
    # On Neo's left and a little behind: screen order is Neo (near, left), Morpheus (a step back, centre-left), the agent (right).
    cam3 = ([nx + 0.95, 1.48, NEO_Z - 1.25], [nx - 0.65, 1.50, NEO_Z + 0.25])
    mor3 = (nx - 0.58, 0, NEO_Z + 0.55)
    agent3 = (nx - 1.35, 0, NEO_Z + 0.05)
    gun3 = (nx - 0.72, 1.56, NEO_Z + 0.05)
    # T-079: 180 deg is the intended stage-front orientation in AGENT-3SHOT (stand_look_r turns the head);
    # face_placement(camera) solves 134.39 deg directly toward the diagonal camera.
    three = {"neo": {"poseOrAnim": "stand", "transform": tf((nx, 0, NEO_Z), WEST)},
             "morpheus": {"poseOrAnim": "stand_look_r", "transform": tf(mor3, math.pi)},
             "agent": {"poseOrAnim": "aim_head_3shot", "transform": tf(agent3, math.pi)},
             "gun": {"transform": tf(gun3, 0, (0.16, 0.06, 0.03))}, **frozen}
    c.add("AGENT-3SHOT", "Frozen three-shot: the agent holds the gun to Neo's head (ref shot 10)", 48,
          (camera(*cam3, 36), camera([nx + 0.90, 1.48, NEO_Z - 1.20], cam3[1], 37)),
          # beats apply after anchor overrides, so Morpheus's hold point (not the override) decides where he stands
          lambda t0, f: [path("neo", [(nx, 0, NEO_Z)], 0, f), path("morpheus", [mor3], 0, f)] + crowd_beats(walkers, t0, f, frozen=True),
          three, three)
    assert c.t >= FREEZE_T
    scenes["scene-4-agent"] = scene("matrix_4_agent", "Matrix 4: the woman is an agent", {**base, **crowd_places, **heroes, **agent}, c.cuts)
    return scenes


if __name__ == "__main__":
    OUT.mkdir(exist_ok=True)
    (OUT.parent / "library.json").write_text(json.dumps({"schemaVersion":2,"assets":LIBRARY,"characters":[]}, indent=2) + "\n")
    for name, doc in build().items():
        text = json.dumps(doc, indent=1) + "\n"
        (OUT / f"{name}.json").write_text(text)
        print(f"{name}.json: {len(doc['placements'])} placements, {len(doc['cuts'])} cuts, "
              f"{sum(len(c['beats']) for c in doc['cuts'])} beats, {len(text):,} bytes")
