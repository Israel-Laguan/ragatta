#!/usr/bin/env python3
"""S-013 automated closed-loop pose reproduction driver:
  1. Extract RTMW3D on reference image
  2. Fit initial pose via fit_ik.py (coarse-to-fine root_yaw + 2D+3D IK)
  3. Render iter1 in Ragatta -> extract RTMW3D -> compute canonical angular --diff
  4. Apply damped angular correction -> render iter2 -> re-extract -> keep best
  5. Build 4-row comparison image
"""

import argparse
import json
import math
import os
import subprocess
import sys
from pathlib import Path


def run(cmd):
    return subprocess.check_output(cmd, text=True)


def frame_camera_to_reference(ref_doc, ref_person_idx, rig_neck_y=1.42, rig_th=0.48, focal_mm=50.0, sensor_h_mm=24.0, out_w=960, out_h=404):
    ref_w = max(1.0, float(ref_doc.get("width", out_w)))
    ref_h = max(1.0, float(ref_doc.get("height", out_h)))
    p = next(x for x in ref_doc["people"] if x["personIndex"] == ref_person_idx)
    k = p["keypoints2d"]
    neck_u = 0.5 * (k[5][0] + k[6][0]) / ref_w
    neck_v = 0.5 * (k[5][1] + k[6][1]) / ref_h
    hip_u = 0.5 * (k[11][0] + k[12][0]) / ref_w
    hip_v = 0.5 * (k[11][1] + k[12][1]) / ref_h
    ref_th_frac = max(0.15, math.hypot((neck_u - hip_u) * (ref_w / ref_h), neck_v - hip_v))

    tan_half = (sensor_h_mm * 0.5) / focal_mm
    vis_h = rig_th / ref_th_frac
    # Ensure top of head (rig_neck_y + 0.36m) stays inside top 8% of viewport (<= target_y + 0.42 * vis_h)
    if neck_v > 0.08:
        vis_h = max(vis_h, 0.36 / (neck_v - 0.08))
    vis_w = vis_h * (out_w / out_h)
    target_x = -(neck_u - 0.5) * vis_w
    target_y = rig_neck_y + (neck_v - 0.5) * vis_h
    if neck_v <= 0.08:
        target_y = max(target_y, rig_neck_y + 0.36 - 0.42 * vis_h)
    dist = vis_h / (2.0 * tan_half)
    return {
        "id": "cam",
        "name": "cam",
        "pos": [round(target_x, 3), round(target_y, 3), round(dist, 3)],
        "target": [round(target_x, 3), round(target_y, 3), 0.0],
        "rollDeg": 0.0,
        "focalLengthMm": focal_mm,
        "sensorHeightMm": sensor_h_mm,
    }


def main():
    parser = argparse.ArgumentParser(description="Automated closed-loop pose reproduction")
    parser.add_argument("--ref-image", type=Path, required=True)
    parser.add_argument("--out-dir", type=Path, required=True)
    parser.add_argument("--venv-py", type=Path, default=Path("/tmp/ragatta-s013-venv/bin/python"))
    args = parser.parse_args()

    args.out_dir.mkdir(parents=True, exist_ok=True)
    ref_dir = args.out_dir / "reference"
    iter_dir = args.out_dir / "iterations"
    ref_dir.mkdir(parents=True, exist_ok=True)
    iter_dir.mkdir(parents=True, exist_ok=True)
    stem = args.ref_image.stem

    # 1. Extract RTMW3D on reference image
    run([str(args.venv_py), "spikes/s013-pose-retarget/extract_rtmw3d.py", str(args.ref_image), "--out-dir", str(ref_dir)])
    ref_json = ref_dir / f"{stem}.rtmw3d.json"
    ref_doc = json.loads(ref_json.read_text())

    # Pick largest/highest-confidence foreground person
    def fg_score(p):
        k = p["keypoints2d"]
        sw = math.hypot(k[5][0] - k[6][0], k[5][1] - k[6][1])
        return (p.get("bodyConf", 0.0) + p.get("faceConf", 0.0)) * max(1.0, sw)

    ref_person = max(ref_doc["people"], key=fg_score)["personIndex"]
    print(f"Selected foreground ref_person={ref_person}")

    # 2. Build clean single-character studio library & scene
    lib_path = args.out_dir / "studio-library.json"
    scene_path = args.out_dir / "studio-scene.json"
    hero_asset_abs = Path(__file__).resolve().parents[2] / "input/sketchfab/Rigged-T-Pose-Human-Male-w-50-Face-Blendshapes-cc7e4596/scene.gltf"
    lib = [
        {
            "id": "HERO-TPOSE",
            "kind": "Character",
            "name": "Mixamo T-Pose Male",
            "sourceUri": os.path.relpath(hero_asset_abs, lib_path.parent),
            "resetToBindPose": False,
            "boneMap": {
                "spine": "mixamorig_Spine_02",
                "chest": "mixamorig_Spine2_04",
                "neck": "mixamorig_Neck_05",
                "head": "mixamorig_Head_06",
                "upper_arm.L": "mixamorig_LeftArm_011",
                "forearm.L": "mixamorig_LeftForeArm_012",
                "hand.L": "mixamorig_LeftHand_013",
                "upper_arm.R": "mixamorig_RightArm_035",
                "forearm.R": "mixamorig_RightForeArm_036",
                "hand.R": "mixamorig_RightHand_037",
                "thigh.L": "mixamorig_LeftUpLeg_062",
                "shin.L": "mixamorig_LeftLeg_063",
                "thigh.R": "mixamorig_RightUpLeg_058",
                "shin.R": "mixamorig_RightLeg_00",
            },
            "poses": {},
            "tags": ["s013-studio"],
            "clips": [],
        }
    ]
    lib_path.write_text(json.dumps(lib, indent=2))

    cam = frame_camera_to_reference(ref_doc, ref_person)
    scene = {
        "schemaVersion": 1,
        "id": "s013-studio",
        "name": "S-013 Closed Loop",
        "placements": {
            "hero": {"id": "hero", "assetId": "HERO-TPOSE", "transform": {"pos": [0.0, 0.0, 0.0], "rot": [0.0, 0.0, 0.0], "scale": [1.0, 1.0, 1.0]}, "poseOrAnim": "ik_pose"}
        },
        "lights": {"key": {"id": "key", "kind": "directional", "pos": [2.0, 4.0, 3.0], "colorHex": "#ffffff", "intensity": 2.5}},
        "cuts": [{"id": "SHOT", "order": 1, "name": "Shot", "durationFrames": 2, "deterministicSeed": 1, "start": {"camera": cam}, "end": {"camera": cam}}],
    }
    scene_path.write_text(json.dumps(scene, indent=2))

    # 3. Iter 1: fit_ik.py
    ik = json.loads(
        run([
            sys.executable, "spikes/s013-pose-retarget/fit_ik.py",
            "--rtmw3d", str(ref_json), "--person", str(ref_person),
            "--library", str(lib_path), "--asset-id", "HERO-TPOSE",
            "--scene", str(scene_path), "--cut", "SHOT", "--placement", "hero",
        ])
    )

    def render_and_diff(tag, yaw_rad, overrides):
        lib[0]["poses"]["ik_pose"] = {"id": "ik_pose", "label": tag, "boneOverrides": overrides}
        lib_path.write_text(json.dumps(lib, indent=2))
        scene["placements"]["hero"]["transform"]["rot"][1] = yaw_rad
        scene_path.write_text(json.dumps(scene, indent=2))
        png = iter_dir / f"{tag}.png"
        run(["cargo", "run", "-q", "-p", "ragatta-cli", "--", "photo", "--library", str(lib_path), "--scene", str(scene_path), "--cut", "SHOT", "--out", str(png), "--width", "960", "--height", "404"])
        run([str(args.venv_py), "spikes/s013-pose-retarget/extract_rtmw3d.py", str(png), "--out-dir", str(iter_dir)])
        diff = json.loads(run([sys.executable, "spikes/s013-pose-retarget/retarget.py", "--diff", str(ref_json), str(ref_person), str(iter_dir / f"{tag}.rtmw3d.json"), "auto"]))
        return png, diff

    png1, diff1 = render_and_diff("iter1", ik["rootYawRad"], ik["boneOverrides"])
    print("Iter 1 diff:", json.dumps(diff1))

    # 4. Iter 2: damped closed-loop angular correction
    yaw2 = round(ik["rootYawRad"] + math.radians(0.5 * diff1["facingDeltaDeg"]), 4)
    ov2 = json.loads(json.dumps(ik["boneOverrides"]))
    if "head" in diff1["boneDeltas"] and "head" in ov2:
        ov2["head"][1] = round(ov2["head"][1] + 0.5 * diff1["boneDeltas"]["head"][1], 3)
    png2, diff2 = render_and_diff("iter2", yaw2, ov2)
    print("Iter 2 diff:", json.dumps(diff2))

    candidates = [("iter1", png1, diff1, ik["rootYawRad"], ik["boneOverrides"]), ("iter2", png2, diff2, yaw2, ov2)]
    comparable = [c for c in candidates if c[2].get("meanDistTh") is not None]
    if not comparable:
        print("ERROR: neither iteration produced comparable joint measurements", file=sys.stderr)
        sys.exit(1)

    def score_key(c):
        d = c[2]
        return (1 if d["viewport"]["headClipped"] else 0, d["meanDistTh"])

    best_tag, best_png, best_diff, best_yaw, best_ov = min(comparable, key=score_key)
    # Persist winning iteration to studio-library.json and studio-scene.json
    lib[0]["poses"]["ik_pose"] = {"id": "ik_pose", "label": best_tag, "boneOverrides": best_ov}
    lib_path.write_text(json.dumps(lib, indent=2))
    scene["placements"]["hero"]["transform"]["rot"][1] = best_yaw
    scene_path.write_text(json.dumps(scene, indent=2))
    print(f"Best: {best_tag} | meanDistTh={best_diff['meanDistTh']} | PCK@0.15th={best_diff['pck015Th']}%")

    # 5. Build 4-row comparison image (pass paths/titles via sys.argv)
    comp_script = """
import sys, cv2, numpy as np
w, h = 960, 404
out_path = sys.argv[1]
pairs = [(sys.argv[i], sys.argv[i + 1]) for i in range(2, len(sys.argv), 2)]
rows = []
for title, img_path in pairs:
    img = cv2.resize(cv2.imread(img_path), (w, h), interpolation=cv2.INTER_AREA)
    bar = np.full((34, w, 3), 24, dtype=np.uint8)
    cv2.putText(bar, title, (12, 23), cv2.FONT_HERSHEY_SIMPLEX, 0.62, (240, 240, 240), 2, cv2.LINE_AA)
    rows.append(np.vstack([bar, img]))
cv2.imwrite(out_path, np.vstack(rows))
"""
    comp_out = args.out_dir / f"{stem}-comparison.png"
    run([
        str(args.venv_py), "-c", comp_script, str(comp_out),
        f"1. Reference ({args.ref_image.name})", str(args.ref_image),
        "2. RTMW3D Overlay on Reference", str(ref_dir / f"{stem}.overlay.png"),
        f"3. Ragatta ({best_tag}: meanDist={best_diff['meanDistTh']}th, PCK={best_diff['pck015Th']}%)", str(best_png),
        "4. Closed-Loop RTMW3D Overlay on Ragatta Render", str(iter_dir / f"{best_tag}.overlay.png"),
    ])
    print("Wrote", comp_out)


if __name__ == "__main__":
    main()
