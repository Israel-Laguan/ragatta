#!/usr/bin/env python3
"""T-068 closed-loop pose calibration through MCP (`ragatta-api --mcp-stdio`).

Per rig and reference image:
  1. RTMW3D on the reference (cached), foreground person, Canonical Humanoid Pose v1 (client-side).
  2. Frame a one-frame studio cut on the rig, then fit root yaw + bone overrides (fit_ik.py, mirrored-yaw candidates).
  3. Iterate: upsert_pose (scene-local named pose) + update_placement (root facing) -> capture_still -> frame_report ->
     RTMW3D on the still -> 17-joint diff. Correct by shifting the fit's 2D targets by the damped reference-minus-render joint
     offsets and refitting (plus a damped yaw bias from the facing delta); a worse step restarts from the best with half the gain.
  4. Stop when facing and every confidently measured bone are within --tol degrees and frame_report says headClipped == false.
  5. Re-apply the best iteration, save_session, open_session, and check the pose, facing and capture survive the reload.

Every iteration is logged to <run>/<rig>-<ref>/iterations.jsonl with a comparison strip for human review (--review pauses
after each one). Needs the repo venv (.venv-s013: numpy, opencv, rtmlib, onnxruntime) and a built ragatta-api.

  .venv-s013/bin/python spikes/s013-pose-retarget/closed_loop.py --review
"""

import argparse
import json
import math
import subprocess
import sys
from pathlib import Path

import fit_ik
import retarget
from mcp_client import ROOT, McpClient, calibration_library

HERE = Path(__file__).resolve().parent
REFS = [ROOT / "renders/matrix-ref/shots/shot-10.png", ROOT / "renders/matrix-ref/every-0.5s/f-048.png"]
RIGS = ["TEST-RIGGEDFIGURE", "TEST-CESIUMMAN"]
W, H = 960, 404


def extract(image, out_dir):
    out = Path(out_dir) / f"{Path(image).stem}.rtmw3d.json"
    if not out.exists():
        subprocess.check_call([sys.executable, str(HERE / "extract_rtmw3d.py"), str(image), "--out-dir", str(out_dir)], stdout=subprocess.DEVNULL)
    return json.loads(out.read_text())


def frame_camera(ref_doc, person, neck_y, torso_m, focal_mm=50.0, sensor_h_mm=24.0):
    """A camera that puts the rig's neck where the reference's is, with the same torso height fraction (head kept in frame)."""
    k, rw, rh = person["keypoints2d"], float(ref_doc["width"]), float(ref_doc["height"])
    neck_u, neck_v = 0.5 * (k[5][0] + k[6][0]) / rw, 0.5 * (k[5][1] + k[6][1]) / rh
    hip_u, hip_v = 0.5 * (k[11][0] + k[12][0]) / rw, 0.5 * (k[11][1] + k[12][1]) / rh
    th_frac = max(0.15, math.hypot((neck_u - hip_u) * rw / rh, neck_v - hip_v))
    head_m = 0.75 * torso_m  # neck to head top, roughly
    vis_h = torso_m / th_frac
    if neck_v > 0.08:
        vis_h = max(vis_h, head_m / (neck_v - 0.08))
    vis_w = vis_h * W / H
    tx, ty = -(neck_u - 0.5) * vis_w, neck_y + (neck_v - 0.5) * vis_h
    dist = vis_h / (2.0 * (sensor_h_mm * 0.5) / focal_mm)
    r = lambda v: round(v, 4)  # noqa: E731
    return {"pos": [r(tx), r(ty), r(dist)], "target": [r(tx), r(ty), 0.0], "rollDeg": 0.0, "focalLengthMm": focal_mm, "sensorHeightMm": sensor_h_mm}


def ref_torso_px(person):
    k = person["keypoints2d"]
    return max(1.0, math.hypot(0.5 * (k[5][0] + k[6][0] - k[11][0] - k[12][0]), 0.5 * (k[5][1] + k[6][1] - k[11][1] - k[12][1])))


def residuals(diff):
    """Largest facing and per-bone angular residuals (degrees) over the bones measured with confidence in both images.
    (None, None) when the detector found no confident joint on the render: nothing was measured."""
    if not diff["measuredJoints"]:
        return None, None
    bones = max((abs(v) for d in diff["boneDeltas"].values() for v in d), default=None)
    return abs(diff["facingDeltaDeg"]), bones


def strip(ref_overlay, rag_overlay, text, out):
    import cv2
    import numpy as np

    rows = []
    for title, path in (("reference", ref_overlay), ("ragatta", rag_overlay)):
        img = cv2.resize(cv2.imread(str(path)), (W, H), interpolation=cv2.INTER_AREA)
        bar = np.full((30, W, 3), 24, dtype=np.uint8)
        cv2.putText(bar, f"{title}: {text}" if title == "ragatta" else title, (10, 21), cv2.FONT_HERSHEY_SIMPLEX, 0.55, (240, 240, 240), 1, cv2.LINE_AA)
        rows.append(np.vstack([bar, img]))
    cv2.imwrite(str(out), np.vstack(rows))


def calibrate(rig, ref_image, lib_path, run_dir, args):
    out = run_dir / f"{rig}-{ref_image.stem}"
    out.mkdir(parents=True, exist_ok=True)
    ref_doc = extract(ref_image, run_dir / "reference")
    person = retarget.pick_foreground(ref_doc)
    canonical = retarget.validate_canonical(retarget.rtmw3d_to_canonical(person))
    (out / "reference.canonical.json").write_text(json.dumps(canonical, indent=2))

    asset = next(a for a in json.loads(lib_path.read_text()) if a["id"] == rig)
    skel = retarget.load_glb_skeleton(Path(asset["sourceUri"]), reset_to_bind_pose=bool(asset.get("resetToBindPose")))
    bind = fit_ik.forward_kinematics_joints(skel, asset["boneMap"], [0, 0, 0], 0.0, {})
    neck = 0.5 * (bind[5] + bind[6])
    torso_m = float(math.dist(neck, 0.5 * (bind[11] + bind[12])))
    cam = frame_camera(ref_doc, person, float(neck[1]), torso_m)
    scene = {
        "schemaVersion": 1, "id": "s013-calibration", "name": f"T-068 {rig} vs {ref_image.stem}",
        "placements": {"actor": {"id": "actor", "assetId": rig}},
        "lights": {"key": {"id": "key", "kind": "directional", "pos": [2.0, 4.0, 3.0], "colorHex": "#ffffff", "intensity": 2.5}},
        "cuts": [{"id": "SHOT", "order": 1, "name": "Shot", "durationFrames": 1, "deterministicSeed": 1, "start": {"camera": cam}, "end": {"camera": cam}}],
    }
    fit = fit_ik.fit_ik(skel, asset["boneMap"], [0, 0, 0], 0.0, cam, person)
    yaw, ov = fit["rootYawRad"], fit["boneOverrides"]
    log = open(out / "iterations.jsonl", "w")

    with McpClient(lib_path, out / "mcp", software=args.software) as mcp:
        mcp.call("load_scene", {"scene": scene})

        def apply(yaw, ov):
            mcp.call("upsert_pose", {"id": rig, "pose_id": "calib", "label": "T-068 calibration", "bone_overrides": ov, "replace": True})
            mcp.call("update_placement", {"id": "actor", "pose_or_anim": "calib", "transform": {"pos": [0, 0, 0], "rot": [0, yaw, 0], "scale": [1, 1, 1]}})

        def shoot(tag):
            still = mcp.call("capture_still", {"cut_id": "SHOT", "anchor": "start", "width": W, "height": H, "out_path": f"{tag}.png", "path_only": True})
            report = mcp.call("frame_report", {"cut_id": "SHOT", "anchor": "start", "width": W, "height": H})
            actor = next(p for p in report["placements"] if p["id"] == "actor")
            return still, {k: actor.get(k) for k in ("headClipped", "headTopMargin", "torsoHeightFraction")}

        best, gain, prev, target, bias = None, args.gain, None, person, 0.0
        for i in range(1, args.max_iter + 1):
            apply(yaw, ov)
            still, framing = shoot(f"iter-{i}")
            diff = retarget.pose_diff(ref_doc, str(person["personIndex"]), extract(still["path"], out), "auto", allow_swap=True)
            facing, bone = residuals(diff)
            score = (framing["headClipped"] is not False, math.inf if facing is None else max(facing, bone or 0.0))
            row = {"iteration": i, "rootYawRad": round(yaw, 4), "boneOverrides": ov, "gain": gain, "framing": framing, "sha256": still["sha256"],
                   "facingResidualDeg": facing, "maxBoneResidualDeg": bone, "fit": fit if i == 1 else None,
                   **{k: diff[k] for k in ("renderLabelsSwapped", "measuredJoints", "pck015Th", "meanDistTh", "swToThRef", "swToThRag", "boneDeltas")}}
            log.write(json.dumps(row) + "\n")
            log.flush()
            text = f"it{i} PCK {diff['pck015Th']}% n={diff['measuredJoints']} facing {facing if facing is None else round(facing, 1)} bone {bone if bone is None else round(bone, 1)} clipped {framing['headClipped']}"
            strip(run_dir / "reference" / f"{ref_image.stem}.overlay.png", out / f"iter-{i}.overlay.png", text, out / f"iter-{i}-review.png")
            print(f"[{rig} {ref_image.stem}] {text}", flush=True)
            if best is None or score < best[0]:
                best = (score, i, yaw, json.loads(json.dumps(ov)), still["sha256"], diff, framing, target, bias)
            if bone is not None and not score[0] and score[1] < args.tol:
                break
            if args.review and input("  Enter: next iteration | s: stop > ").strip().lower() == "s":
                break
            # Damped step from the best so far: shift the fit's 2D targets by the reference-minus-render offsets and refit, so the
            # rig-aware IK maps image error to bone rotations; facing gets a damped yaw bias. A worse step halves the gain.
            if prev is not None and score >= prev:
                gain *= 0.5
            prev = score
            base_target, base_bias, bdiff = best[7], best[8], best[5]
            target = json.loads(json.dumps(base_target))
            th_px = ref_torso_px(person)
            for idx, (dx, dy) in bdiff["jointOffsetsTh"].items():
                target["keypoints2d"][int(idx)][0] += gain * dx * th_px
                target["keypoints2d"][int(idx)][1] += gain * dy * th_px
            bias = base_bias + math.radians(gain * bdiff["facingDeltaDeg"])
            fit = fit_ik.fit_ik(skel, asset["boneMap"], [0, 0, 0], best[2] - base_bias, cam, target)
            yaw, ov = fit["rootYawRad"] + bias, fit["boneOverrides"]

        # Persist the best and check it survives save + reopen.
        _, it, yaw, ov, sha, diff, framing, _, _ = best
        apply(yaw, ov)
        name = f"t068-{rig.lower()}-{ref_image.stem}"
        mcp.call("save_session", {"name": name})
        mcp.call("open_session", {"name": name, "strict": True})
        reopened = mcp.call("get_scene")["scene"]
        pose = reopened["poseOverrides"][rig]["calib"]["boneOverrides"]
        same_pose = all(math.isclose(pose[b][k], ov[b][k], abs_tol=1e-3) for b in ov for k in range(3))
        same_yaw = math.isclose(reopened["placements"]["actor"]["transform"]["rot"][1], yaw, abs_tol=1e-4)
        again, _ = shoot("reopened")
    persisted = same_pose and same_yaw and again["sha256"] == sha
    facing, bone = residuals(diff)
    converged = bone is not None and facing is not None and framing["headClipped"] is False and max(facing, bone) < args.tol
    summary = {"rig": rig, "reference": ref_image.name, "bestIteration": it, "converged": converged, "persistedAfterReload": persisted,
               "pck015Th": diff["pck015Th"], "renderLabelsSwapped": diff["renderLabelsSwapped"], "measuredJoints": diff["measuredJoints"], "meanDistTh": diff["meanDistTh"],
               "swToTh": [diff["swToThRef"], diff["swToThRag"]], "facingResidualDeg": facing, "maxBoneResidualDeg": bone, "framing": framing,
               "mirror": fit["mirror"], "session": name}
    (out / "summary.json").write_text(json.dumps(summary, indent=2))
    return summary


def main():
    ap = argparse.ArgumentParser(description="T-068 closed-loop pose calibration through MCP")
    ap.add_argument("--rig", action="append", choices=RIGS, help="default: both test rigs")
    ap.add_argument("--ref", action="append", type=Path, help="default: shot-10.png and f-048.png")
    ap.add_argument("--run-dir", type=Path, default=ROOT / "renders/s013-calibration")
    ap.add_argument("--max-iter", type=int, default=6)
    ap.add_argument("--gain", type=float, default=0.5)
    ap.add_argument("--tol", type=float, default=5.0, help="target angular residual (degrees)")
    ap.add_argument("--review", action="store_true", help="pause for a human after each iteration (strips in the run dir)")
    ap.add_argument("--software", action="store_true", help="render on the CPU (no GPU)")
    args = ap.parse_args()
    lib = calibration_library(args.run_dir / "calibration-library.json")
    results = [calibrate(rig, ref.resolve(), lib, args.run_dir, args) for rig in args.rig or RIGS for ref in args.ref or REFS]
    (args.run_dir / "summary.json").write_text(json.dumps(results, indent=2))
    for r in results:
        print(json.dumps(r))
    sys.exit(0 if all(r["converged"] and r["persistedAfterReload"] for r in results) else 1)


if __name__ == "__main__":
    main()
