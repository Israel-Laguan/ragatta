#!/usr/bin/env python3
"""T-068 detector and gate audit tool (read-and-measure only)."""

import argparse
import json
import math
import sys
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))

import detection_cache
import fit_ik
import landmarks
import retarget

COCO17_NAMES = [
    "nose", "eyeL", "eyeR", "earL", "earR",
    "shL", "shR", "elL", "elR", "wrL", "wrR",
    "hipL", "hipR", "knL", "knR", "anL", "anR",
]

DEFAULT_FRAMES = [
    ROOT / "renders/matrix-ref/every-0.5s/f-048.png",
    ROOT / "renders/matrix-ref/every-0.5s/f-049.png",
    ROOT / "renders/matrix-ref/every-0.5s/f-050.png",
]


def ensure_unique_stems(images):
    stems = [Path(image).stem for image in images]
    duplicates = sorted({stem for stem in stems if stems.count(stem) > 1})
    if duplicates:
        raise ValueError(f"duplicate image stems: {', '.join(duplicates)}")


def draw_labeled_overlay(img, kpts2d, scores, out_path, thr=0.3, selected_index=0):
    import cv2
    from rtmlib import draw_skeleton

    vis = draw_skeleton(img.copy(), np.asarray(kpts2d), np.asarray(scores), kpt_thr=thr) if len(kpts2d) else img.copy()
    if len(kpts2d):
        if not 0 <= selected_index < len(kpts2d):
            raise IndexError(f"selected person {selected_index} outside {len(kpts2d)} detections")
        # Label the selected person's body keypoints 0..16 without reordering detections.
        for j in range(min(17, len(kpts2d[selected_index]))):
            x, y = int(round(kpts2d[selected_index][j][0])), int(round(kpts2d[selected_index][j][1]))
            sc = float(scores[selected_index][j])
            color = (0, 255, 0) if sc >= 0.45 else (0, 200, 255) if sc >= thr else (0, 0, 255)
            cv2.circle(vis, (x, y), 3, color, -1)
            cv2.putText(vis, f"{j}:{sc:.2f}", (x + 3, y - 3), cv2.FONT_HERSHEY_SIMPLEX, 0.32, color, 1, cv2.LINE_AA)
    if not cv2.imwrite(str(out_path), vis):
        raise OSError(f"failed to write audit overlay: {out_path}")


def unflip_swap_person(person, width):
    """Unflip horizontally mirrored keypoints (x -> width - x) and swap L/R."""
    p = json.loads(json.dumps(person))
    for key in ("keypoints2d", "keypoints3d"):
        if key in p:
            for pt in p[key]:
                pt[0] = float(width) - float(pt[0])
    return retarget.swap_lr(p)


def facing_from_depth_factor(kpts3d, depth_scale):
    """Compute facingDeg using the same formula as retarget.rtmw3d_to_canonical with variable depth_scale."""
    l_sh, r_sh = kpts3d[5], kpts3d[6]
    sh_width_px = math.hypot(l_sh[0] - r_sh[0], l_sh[1] - r_sh[1])
    scale_xy = 0.38 / max(sh_width_px, 20.0)
    dx = (l_sh[0] - r_sh[0]) * scale_xy
    dz = -(l_sh[2] - r_sh[2]) * depth_scale
    return round(math.degrees(math.atan2(-dz, dx)), 2)


def foreshortening_yaw_deg(sw_th_obs, sw_th_frontal):
    """Scale-free |yaw| in degrees from shoulder-width / torso-height foreshortening."""
    ratio = max(0.0, min(1.0, sw_th_obs / max(sw_th_frontal, 1e-6)))
    return round(math.degrees(math.acos(ratio)), 2)


def bind_sw_th_for_rig(lib_path, rig_id):
    lib = json.loads(Path(lib_path).read_text())
    asset = next(a for a in lib if a["id"] == rig_id)
    glb = ROOT / asset["sourceUri"] if not Path(asset["sourceUri"]).is_absolute() else Path(asset["sourceUri"])
    skel = retarget.load_glb_skeleton(glb, reset_to_bind_pose=bool(asset.get("resetToBindPose")))
    fit_ik.check_rig(skel, asset["boneMap"])
    joints = fit_ik.forward_kinematics_joints(skel, asset["boneMap"], [0, 0, 0], 0.0, {})
    sh_w = math.dist(joints[5], joints[6])
    sh_mid = (joints[5] + joints[6]) * 0.5
    hip_mid = (joints[11] + joints[12]) * 0.5
    th = math.dist(sh_mid, hip_mid)
    return round(sh_w / max(th, 1e-6), 4)


def cmd_rtmw3d(args):
    import cv2

    ensure_unique_stems(args.images)
    out = args.out_dir / "rtmw3d"
    out.mkdir(parents=True, exist_ok=True)
    model, config = detection_cache.detector("balanced")
    report = {"config": config, "frames": {}}

    for img_path in args.images:
        doc, overlay = detection_cache.extract(img_path, out / "cache", mode="balanced")
        img = cv2.imread(str(img_path))
        if not doc.get("people"):
            draw_labeled_overlay(img, [], [], out / f"{img_path.stem}.labeled.png")
            report["frames"][img_path.stem] = {"fgIndex": None, "numPeople": 0, "measurementsAvailable": False}
            continue
        p0 = retarget.pick_foreground(doc, "auto")
        fg_idx = p0["personIndex"]
        body_scores = {COCO17_NAMES[j]: round(float(p0["scores"][j]), 3) for j in range(17)}

        baseline_path = ROOT / "renders/m6-officer-review" / f"{img_path.stem}.rtmw3d.json"
        max_diff_2d = None
        max_diff_3d = None
        if baseline_path.is_file():
            base = json.loads(baseline_path.read_text())
            if fg_idx < len(base.get("people", [])):
                bp0 = base["people"][fg_idx]
                max_diff_2d = float(np.max(np.abs(np.array(p0["keypoints2d"]) - np.array(bp0["keypoints2d"]))))
                max_diff_3d = float(np.max(np.abs(np.array(p0["keypoints3d"]) - np.array(bp0["keypoints3d"]))))

        draw_labeled_overlay(img, [p["keypoints2d"] for p in doc["people"]], [p["scores"] for p in doc["people"]], out / f"{img_path.stem}.labeled.png", selected_index=fg_idx)
        report["frames"][img_path.stem] = {
            "fgIndex": fg_idx,
            "numPeople": len(doc["people"]),
            "bodyConf": p0["bodyConf"],
            "feetConf": p0["feetConf"],
            "faceConf": p0["faceConf"],
            "leftHandConf": p0["leftHandConf"],
            "rightHandConf": p0["rightHandConf"],
            "bodyScores": body_scores,
            "maxAbsDiffVsBaseline2d": max_diff_2d,
            "maxAbsDiffVsBaseline3d": max_diff_3d,
        }

    (out / "rtmw3d_report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))


def cmd_flip(args):
    import cv2

    ensure_unique_stems(args.images)
    out = args.out_dir / "flip"
    out.mkdir(parents=True, exist_ok=True)
    model, _ = detection_cache.detector("balanced")
    report = {}

    for img_path in args.images:
        img = cv2.imread(str(img_path))
        h, w = img.shape[:2]
        orig_doc, _ = detection_cache.extract(img_path, args.out_dir / "rtmw3d/cache", mode="balanced")
        if not orig_doc.get("people"):
            report[img_path.stem] = {"measurementsAvailable": False, "reason": "original detector returned no people"}
            continue
        orig_p = retarget.pick_foreground(orig_doc, "auto")

        flipped = cv2.flip(img, 1)
        k3, sc, _, k2 = model(flipped)
        flip_people = [
            {
                "personIndex": i,
                "keypoints3d": k3[i].tolist(),
                "keypoints2d": k2[i].tolist(),
                "scores": sc[i].tolist(),
                "bodyConf": float(np.mean(sc[i][:17])),
            }
            for i in range(len(k3))
        ]
        if not flip_people:
            report[img_path.stem] = {"measurementsAvailable": False, "reason": "mirrored detector returned no people"}
            continue
        # Pick person with closest hip/shoulder center after unflipping
        best_p = None
        best_dist = 1e9
        orig_sh = np.mean([orig_p["keypoints2d"][5], orig_p["keypoints2d"][6]], axis=0)
        for fp in flip_people:
            cand = unflip_swap_person(fp, w)
            cand_sh = np.mean([cand["keypoints2d"][5], cand["keypoints2d"][6]], axis=0)
            d = float(np.linalg.norm(cand_sh - orig_sh))
            if d < best_dist:
                best_dist = d
                best_p = cand

        disp = {}
        for j, name in enumerate(COCO17_NAMES):
            d = math.dist(orig_p["keypoints2d"][j], best_p["keypoints2d"][j])
            disp[name] = round(d, 1)

        draw_labeled_overlay(img, [best_p["keypoints2d"]], [best_p["scores"]], out / f"{img_path.stem}.unflipped.png")
        report[img_path.stem] = {
            "displacementPx": disp,
            "origKneeL": [round(v, 1) for v in orig_p["keypoints2d"][13]] + [round(orig_p["scores"][13], 2)],
            "origKneeR": [round(v, 1) for v in orig_p["keypoints2d"][14]] + [round(orig_p["scores"][14], 2)],
            "flipKneeL": [round(v, 1) for v in best_p["keypoints2d"][13]] + [round(best_p["scores"][13], 2)],
            "flipKneeR": [round(v, 1) for v in best_p["keypoints2d"][14]] + [round(best_p["scores"][14], 2)],
            "origShoulderZ": {"L": round(orig_p["keypoints3d"][5][2], 3), "R": round(orig_p["keypoints3d"][6][2], 3)},
            "flipShoulderZ": {"L": round(best_p["keypoints3d"][5][2], 3), "R": round(best_p["keypoints3d"][6][2], 3)},
        }

    (out / "flip_report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))


def cmd_bbox(args):
    import cv2

    ensure_unique_stems(args.images)
    out = args.out_dir / "bbox"
    out.mkdir(parents=True, exist_ok=True)
    model, _ = detection_cache.detector("balanced")
    report = {}

    for img_path in args.images:
        img = cv2.imread(str(img_path))
        h, w = img.shape[:2]
        yolox_boxes = model.det_model(img)
        frame_res = {}
        # Keep the supplied manual officer box independent of detector output.
        manual_box = np.array([240.0, 15.0, 510.0, float(h - 1)], dtype=np.float32)
        variants = {"manual_officer": manual_box}
        if len(yolox_boxes):
            # Pick the officer box (largest area / center-right)
            officer_box = max(yolox_boxes, key=lambda b: (b[2] - b[0]) * (b[3] - b[1]))
            padded_box = np.array([officer_box[0], max(0.0, officer_box[1] - 10.0), officer_box[2], float(h - 1)], dtype=np.float32)
            variants = {"yolox": officer_box, "padded_bottom": padded_box, **variants}
        else:
            frame_res = {name: {"measurementsAvailable": False, "reason": "detector returned no boxes"}
                         for name in ("yolox", "padded_bottom")}
        for vname, box in variants.items():
            k3, sc, _, k2 = model.pose_model(img, bboxes=[box])
            if len(k2) == 0:
                frame_res[vname] = {"measurementsAvailable": False, "reason": "pose detector returned no people"}
                draw_labeled_overlay(img, [], [], out / f"{img_path.stem}.{vname}.png")
                continue
            draw_labeled_overlay(img, k2, sc, out / f"{img_path.stem}.{vname}.png")
            frame_res[vname] = {
                "bbox": [round(float(x), 1) for x in box],
                "knL": [round(float(k2[0][13][0]), 1), round(float(k2[0][13][1]), 1), round(float(sc[0][13]), 2)],
                "knR": [round(float(k2[0][14][0]), 1), round(float(k2[0][14][1]), 1), round(float(sc[0][14]), 2)],
                "anL": [round(float(k2[0][15][0]), 1), round(float(k2[0][15][1]), 1), round(float(sc[0][15]), 2)],
                "anR": [round(float(k2[0][16][0]), 1), round(float(k2[0][16][1]), 1), round(float(sc[0][16]), 2)],
            }
        report[img_path.stem] = frame_res

    (out / "bbox_report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))


def cmd_facing(args):
    ensure_unique_stems(args.images)
    out = args.out_dir / "facing"
    out.mkdir(parents=True, exist_ok=True)
    lib_path = ROOT / "renders/m6-write-final/calibration-library.json"
    bind_ratios = {rig: bind_sw_th_for_rig(lib_path, rig) for rig in ("SUIT", "ROCKETBOX", "CHAR-SKETCHFAB-B")}

    report = {"bindSwTh": bind_ratios, "frames": {}}
    for img_path in args.images:
        doc, _ = detection_cache.extract(img_path, args.out_dir / "rtmw3d/cache", mode="balanced")
        if not doc.get("people"):
            report["frames"][img_path.stem] = {"measurementsAvailable": False, "reason": "detector returned no people"}
            continue
        p0 = retarget.pick_foreground(doc, "auto")
        k2 = p0["keypoints2d"]
        k3 = p0["keypoints3d"]
        sc = p0["scores"]
        sh_px = math.hypot(k2[5][0] - k2[6][0], k2[5][1] - k2[6][1])
        th_px = math.hypot(0.5 * (k2[5][0] + k2[6][0] - k2[11][0] - k2[12][0]), 0.5 * (k2[5][1] + k2[6][1] - k2[11][1] - k2[12][1]))
        sw_th_obs = round(sh_px / max(th_px, 1.0), 4)
        sweep = {str(df): facing_from_depth_factor(k3, df) for df in (0.5, 1.0, 2.0, 4.0)}
        foreshort = {rig: foreshortening_yaw_deg(sw_th_obs, r) for rig, r in bind_ratios.items()}
        report["frames"][img_path.stem] = {
            "swToTh": sw_th_obs,
            "depthSweepDeg": sweep,
            "foreshorteningAbsYawDeg": foreshort,
            "earScores": {"L": round(sc[3], 3), "R": round(sc[4], 3)},
            "shoulderZ": {"L": round(k3[5][2], 3), "R": round(k3[6][2], 3)},
        }

    (out / "facing_report.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))


def cmd_regate(args):
    out = args.out_dir / "regate"
    out.mkdir(parents=True, exist_ok=True)

    runs = [
        ("m6-write-final", "ROCKETBOX", ROOT / "renders/m6-write-final/ROCKETBOX-f-048/summary.json"),
        ("m6-write-final", "SUIT", ROOT / "renders/m6-write-final/SUIT-f-048/summary.json"),
        ("m6-write-final", "CHAR-SKETCHFAB-B", ROOT / "renders/m6-write-final/CHAR-SKETCHFAB-B-f-048/summary.json"),
        ("m6-proportions", "SUIT", ROOT / "renders/m6-proportions/SUIT-f-048/summary.json"),
        ("m6-proportions", "CHAR-SKETCHFAB-B", ROOT / "renders/m6-proportions/CHAR-SKETCHFAB-B-f-048/summary.json"),
        ("m6-rocketbox", "ROCKETBOX", ROOT / "renders/m6-rocketbox/ROCKETBOX-f-048/summary.json"),
    ]

    ref_doc = json.loads((ROOT / "renders/m6-officer-review/f-048.rtmw3d.json").read_text())
    ref_p = retarget.pick_foreground(ref_doc, "auto")
    orig_ref = landmarks.reference_directions(ref_p)

    # Foreshortening yaw (~49 deg, midpoint of rig range)
    yaw_rad = math.radians(49.0)
    ref_pos_yaw = dict(orig_ref, facing=np.array([math.cos(yaw_rad), 0.0, math.sin(yaw_rad)]))
    ref_neg_yaw = dict(orig_ref, facing=np.array([math.cos(yaw_rad), 0.0, -math.sin(yaw_rad)]))

    lib_cache = {}
    results = []
    for group, rig, sum_path in runs:
        if not sum_path.is_file():
            continue
        summary = json.loads(sum_path.read_text())
        lib_file = sum_path.parents[1] / "calibration-library.json"
        if str(lib_file) not in lib_cache:
            lib_cache[str(lib_file)] = json.loads(lib_file.read_text())
        asset = next(a for a in lib_cache[str(lib_file)] if a["id"] == rig)
        glb = ROOT / asset["sourceUri"] if not Path(asset["sourceUri"]).is_absolute() else Path(asset["sourceUri"])
        skel = retarget.load_glb_skeleton(glb, reset_to_bind_pose=bool(asset.get("resetToBindPose")))
        fit_ik.check_rig(skel, asset["boneMap"])
        predicted = fit_ik.forward_kinematics_joints(skel, asset["boneMap"], [0, 0, 0], summary["fit"]["rootYawRad"], summary["fit"]["boneOverrides"])
        actor_stub = {"landmarks": {landmarks.BODY[i]: {"world": predicted[i].tolist()} for i in landmarks.BODY}}

        res_orig = landmarks.compare(actor_stub, predicted, orig_ref)
        saved_angles = summary["body"]["anglesDeg"]
        max_sanity_diff = max(abs(res_orig["anglesDeg"][k] - saved_angles[k]) for k in saved_angles)

        res_pos = landmarks.compare(actor_stub, predicted, ref_pos_yaw)
        res_neg = landmarks.compare(actor_stub, predicted, ref_neg_yaw)

        results.append({
            "group": group,
            "rig": rig,
            "sanityMaxDiffDeg": round(max_sanity_diff, 4),
            "origFacingDeg": round(res_orig["facingResidualDeg"], 2),
            "origMaxBoneDeg": round(res_orig["maxBoneResidualDeg"], 2),
            "foreshortPosFacingDeg": round(res_pos["facingResidualDeg"], 2),
            "foreshortNegFacingDeg": round(res_neg["facingResidualDeg"], 2),
        })

    (out / "regate_report.json").write_text(json.dumps(results, indent=2) + "\n")
    print(json.dumps(results, indent=2))


def main():
    ap = argparse.ArgumentParser(description="T-068 detector and gate audit")
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("rtmw3d", "flip", "bbox", "facing", "regate"):
        sp = sub.add_parser(name)
        sp.add_argument("--out-dir", type=Path, default=ROOT / "renders/t068-audit")
        sp.add_argument("images", nargs="*", type=Path, default=DEFAULT_FRAMES)
    args = ap.parse_args()
    if not args.images:
        args.images = DEFAULT_FRAMES
    {"rtmw3d": cmd_rtmw3d, "flip": cmd_flip, "bbox": cmd_bbox, "facing": cmd_facing, "regate": cmd_regate}[args.cmd](args)


if __name__ == "__main__":
    main()
