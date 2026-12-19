#!/usr/bin/env python3
"""T-068. Verify forward kinematics, match framing, then refine reference directions via MCP.

Render detections are diagnostics. The independent body measurement uses evaluated frame_report
landmarks on both rigs. Inspect the review strips for head orientation, silhouette and proportions
before accepting any numerical result. Usage: .venv-s013/bin/python spikes/s013-pose-retarget/closed_loop.py
"""

import argparse
import json
import math
import sys
from pathlib import Path

import numpy as np

import fit_ik
import landmarks
import retarget
import writing
from detection_cache import digest, extract
from mcp_client import LOCAL_RIGS, ROOT, McpClient, calibration_library

REFS = [ROOT / "renders/matrix-ref/shots/shot-10.png", ROOT / "renders/matrix-ref/every-0.5s/f-048.png"]
RIGS = ["TEST-RIGGEDFIGURE", "TEST-CESIUMMAN"]
W, H = 960, 404


def ref_torso_px(person):
    k = person["keypoints2d"]
    return max(1.0, math.hypot(0.5 * (k[5][0] + k[6][0] - k[11][0] - k[12][0]), 0.5 * (k[5][1] + k[6][1] - k[11][1] - k[12][1])))


def residuals(diff):
    """Largest facing and per-bone angular residuals (degrees) over the bones measured with confidence in both images.
    (None, None) when the detector found no confident joint on the render: nothing was measured."""
    if not diff["measuredJoints"] or diff["facingDeltaDeg"] is None:
        return None, None
    bones = max((abs(v) for d in diff["boneDeltas"].values() for v in d), default=None)
    return abs(diff["facingDeltaDeg"]), bones if diff.get("coverageComplete") else None


def strip(ref_overlay, rag_overlay, text, out):
    import cv2
    import numpy as np

    rows = []
    for title, path in (("reference", ref_overlay), ("ragatta", rag_overlay)):
        img = cv2.resize(cv2.imread(str(path)), (W, H), interpolation=cv2.INTER_AREA)
        bar = np.full((30, W, 3), 24, dtype=np.uint8)
        cv2.putText(bar, f"{title}: {text}" if title == "ragatta" else title, (10, 21), cv2.FONT_HERSHEY_SIMPLEX, 0.55, (240, 240, 240), 1, cv2.LINE_AA)
        rows.append(np.vstack([bar, img]))
    if not cv2.imwrite(str(out), np.vstack(rows)):
        raise OSError(out)


def viewport(doc, person):
    k = person["keypoints2d"]
    return (np.mean([k[5], k[6]], axis=0) / [doc["width"], doc["height"]], ref_torso_px(person) / doc["height"])


def frame_camera(points, center, fraction):
    """Dolly along Z, keeping the shoulder midpoint at the desired pixel. Account for posed hip depth."""
    shoulder = (points[5] + points[6]) / 2
    hip = (points[11] + points[12]) / 2
    slope = (center - 0.5) * [W / H, -1] * (24 / 50)
    offset = hip - shoulder
    distance = np.linalg.norm(offset[:2] + slope * offset[2]) * (50 / 24) / fraction + offset[2]
    x, y = shoulder[:2] - slope * distance
    return {"pos": [x, y, shoulder[2] + distance], "target": [x, y, shoulder[2]], "rollDeg": 0.0,
            "focalLengthMm": 50.0, "sensorHeightMm": 24.0}


def framing(actor, center, fraction):
    record = {k: actor.get(k) for k in ("headClipped", "headTopMargin", "headTopSource", "torsoHeightFraction", "visible")}
    pair = [(actor["landmarks"].get(name) or {}).get("screen") for name in ("upper_arm.L", "upper_arm.R")]
    shoulder = np.mean(pair, axis=0) if all(pair) else None
    error = math.dist(shoulder, center) if shoulder is not None else None
    size = record["torsoHeightFraction"]
    # The 20 cm bone estimate can miss an oversized skinned head. In a one-actor studio
    # the silhouette itself supplies a conservative upper bound on head clearance.
    top = (actor.get("bounds") or {}).get("top")
    record["silhouetteTop"] = top
    # Diagnostic only. The crown is the highest point in these poses, but a raised hand can change that.
    record["topToShoulderOverTorso"] = (
        float((shoulder[1] - top) / size) if shoulder is not None and top is not None and size else None
    )
    valid = bool(top is not None and top >= 0.04 and record["visible"] and record["headClipped"] is False and size and abs(size - fraction) <= 0.02
                 and error is not None and error <= 0.02)
    return dict(record, targetTorsoHeightFraction=fraction, shoulderError=error, valid=valid)


def score(row):
    angles = row["body"]["anglesDeg"]
    covered = {"facing", "torso"}.issubset(angles) and retarget.has_limb_coverage(angles)
    maximum = max(angles.values()) if covered and all(math.isfinite(v) for v in angles.values()) else math.inf
    return (not row["body"]["fkVerified"], not row["framing"]["valid"], maximum)


def within_tolerance(row, tol):
    bad_fk, bad_frame, maximum = score(row)
    return not bad_fk and not bad_frame and maximum < tol


def summarize(best, rig, ref_image, name, persisted, tolerance):
    return dict(best, rig=rig, reference=ref_image.name, bestIteration=best["iteration"], session=name,
                converged=within_tolerance(best, tolerance) and persisted, persistedAfterReload=persisted)


def calibrate(rig, ref_image, lib_path, run_dir, args):
    out = run_dir / f"{rig}-{ref_image.stem}"
    out.mkdir(parents=True, exist_ok=True)
    ref_doc, ref_overlay = extract(ref_image, run_dir / "reference")
    person = retarget.pick_foreground(ref_doc) if ref_doc.get("people") else None
    reference = landmarks.reference_directions(person) if person else {}
    if not retarget.has_limb_coverage(reference):
        return {"rig": rig, "reference": ref_image.name, "converged": False, "persistedAfterReload": False,
                "reason": "no reference person" if not person else "insufficient torso or limb measurements"}
    canonical = retarget.validate_canonical(retarget.rtmw3d_to_canonical(person))
    (out / "reference.canonical.json").write_text(json.dumps(canonical, indent=2))
    center, fraction = viewport(ref_doc, person)
    asset = next(a for a in json.loads(lib_path.read_text()) if a["id"] == rig)
    skel = retarget.load_glb_skeleton(Path(asset["sourceUri"]), reset_to_bind_pose=bool(asset.get("resetToBindPose")))
    bones = asset["boneMap"]
    fit_ik.check_rig(skel, bones)

    def predict(yaw, overrides):
        return fit_ik.forward_kinematics_joints(skel, bones, [0, 0, 0], yaw, overrides)

    bind = predict(0, {})
    cam = frame_camera(bind, center, fraction)
    scene = {
        "schemaVersion": 1, "id": "s013-calibration", "name": f"T-068 {rig} vs {ref_image.stem}",
        "placements": {"actor": {"id": "actor", "assetId": rig}},
        "lights": {"key": {"id": "key", "kind": "directional", "pos": [2.0, 4.0, 3.0], "colorHex": "#ffffff", "intensity": 2.5}},
        "cuts": [{"id": "SHOT", "order": 1, "name": "Shot", "durationFrames": 1, "deterministicSeed": 1, "start": {"camera": cam}, "end": {"camera": cam}}],
    }
    selection = dict(cut_id="SHOT", anchor="start", width=W, height=H)
    with McpClient(lib_path, out / "mcp", software=args.software) as mcp, (out / "iterations.jsonl").open("w") as log:
        mcp.call("load_scene", {"scene": scene})

        def report():
            data = mcp.call("frame_report", dict(selection, include_body_landmarks=True))
            return next(p for p in data["placements"] if p["id"] == "actor")

        def set_camera(camera):
            mcp.call("set_camera", dict(pos=camera["pos"], target=camera["target"], focal_length_mm=50, sensor_height_mm=24, roll_deg=0))
            for anchor in ("start", "end"):
                mcp.call("save_camera_to_cut", dict(id="SHOT", anchor=anchor))

        def apply(fit, camera):
            mcp.call("upsert_pose", {"id": rig, "pose_id": "calib", "label": "T-068 calibration", "bone_overrides": fit["boneOverrides"], "replace": True})
            mcp.call("update_placement", {"id": "actor", "pose_or_anim": "calib", "transform": {"pos": [0, 0, 0], "rot": [0, fit["rootYawRad"], 0], "scale": [1, 1, 1]}})
            set_camera(camera)

        def capture(tag):
            still = mcp.call("capture_still", dict(selection, out_path=f"{tag}.png", path_only=True))
            import cv2
            image = cv2.imread(still["path"])
            if (image is None or image.shape[:2] != (H, W) or digest(still["path"]) != still["sha256"]
                    or (still["width"], still["height"]) != (W, H)):
                raise ValueError(f"invalid capture metadata: {tag}")
            return still

        def clear_head(points, actor):
            # Preserve shoulder position first. If the rig proportions make the reference
            # crop impossible, report the remaining torso error instead of accepting it.
            camera = frame_camera(points, center, fraction)
            size = fraction
            aim = center.copy()
            for _ in range(6):
                top = (actor.get("bounds") or {}).get("top")
                if top is None or actor.get("headTopMargin") is None:
                    break
                margin = min(top, actor["headTopMargin"])
                if margin >= 0.04:
                    break
                aim[1] = center[1] + 0.017
                size *= max(0.85, (aim[1] - 0.048) / (aim[1] - margin))
                camera = frame_camera(points, aim, size)
                set_camera(camera)
                actor = report()
            return camera, actor

        initial = report()
        parity = landmarks.compare(initial, bind, reference)
        if not parity["fkVerified"]:
            return {"rig": rig, "reference": ref_image.name, "converged": False, "persistedAfterReload": False,
                    "reason": "bind pose does not match renderer", "body": parity}
        cam, _ = clear_head(bind, initial)
        best = None
        for i in range(1, args.max_iter + 1):
            # Increase angular weight only after confirming that both evaluations use the same skeleton.
            weight = args.gain * 2 ** min(i - 1, 8)
            fit = fit_ik.fit_ik(skel, bones, [0, 0, 0], best["rootYawRad"] if best else 0, cam, person,
                                direction_targets=reference, direction_weight=weight, writing_on_knee=args.writing_on_knee)
            predicted = predict(fit["rootYawRad"], fit["boneOverrides"])
            cam = frame_camera(predicted, center, fraction)
            apply(fit, cam)
            cam, actor = clear_head(predicted, report())
            frame = framing(actor, center, fraction)
            body = landmarks.compare(actor, predicted, reference)
            still = capture(f"iter-{i}")
            detected, overlay = extract(still["path"], out / "detections")
            diff = retarget.pose_diff(ref_doc, str(person["personIndex"]), detected, "auto", allow_swap=True)
            facing, bone = residuals(diff)
            row = dict(iteration=i, refPerson=person["personIndex"], fit=fit, rootYawRad=fit["rootYawRad"], boneOverrides=fit["boneOverrides"], camera=cam,
                       mirror=fit["mirror"], framing=frame, sha256=still["sha256"], body=body, directionWeight=weight,
                       detector=dict(diff, facingResidualDeg=facing, maxBoneResidualDeg=bone),
                       facingResidualDeg=body["facingResidualDeg"], maxBoneResidualDeg=body["maxBoneResidualDeg"],
                       measuredJoints=diff["measuredJoints"], pck015Th=diff["pck015Th"], meanDistTh=diff["meanDistTh"],
                       renderLabelsSwapped=diff["renderLabelsSwapped"], swToTh=[diff["swToThRef"], diff["swToThRag"]])
            if args.writing_on_knee:
                row["guidance"] = "writing-on-knee"
                row["directionWeight"] = 0
            log.write(json.dumps(row, allow_nan=False) + "\n")
            log.flush()
            text = f"it{i} body {score(row)[2]:.2f} deg, detector n={diff['measuredJoints']}, framing {frame['valid']}"
            strip(ref_overlay, overlay, text, out / f"iter-{i}-review.png")
            print(f"[{rig} {ref_image.stem}] {text}", flush=True)
            if best is None or score(row) < score(best):
                best = row
            if within_tolerance(best, args.tol) or not body["fkVerified"]:
                break
            if args.review and input("  Enter: next iteration | s: stop > ").strip().lower() == "s":
                break
            cam = best["camera"]

        apply(best["fit"], best["camera"])
        name = f"t068-{rig.lower()}-{ref_image.stem}"
        mcp.call("save_session", {"name": name})
        mcp.call("open_session", {"name": name, "strict": True})
        reopened = mcp.call("get_scene")["scene"]
        placement = reopened["placements"]["actor"]
        pose = reopened["poseOverrides"][rig]["calib"]["boneOverrides"]
        same_pose = pose.keys() == best["boneOverrides"].keys() and all(np.allclose(pose[b], v, atol=1e-3) for b, v in best["boneOverrides"].items())
        same_yaw = math.isclose(placement["transform"]["rot"][1], best["rootYawRad"], abs_tol=1e-4)
        same_camera = all(np.allclose(reopened["cuts"][0][anchor]["camera"][k], v, atol=1e-5)
                          for anchor in ("start", "end") for k, v in best["camera"].items())
        again = capture("reopened")
        same_frame = framing(report(), center, fraction) == best["framing"]
        persisted = same_pose and same_yaw and same_camera and same_frame and placement["poseOrAnim"] == "calib" and again["sha256"] == best["sha256"]
        if args.writing_on_knee:
            reopened["placements"].update(writing.props(report()))
            mcp.call("load_scene", {"scene": reopened})
            capture("writing-review")
    return summarize(best, rig, ref_image, name, persisted, args.tol)


def main():
    ap = argparse.ArgumentParser(description="T-068 closed-loop pose calibration through MCP")
    ap.add_argument("--rig", action="append", choices=[*RIGS, *LOCAL_RIGS], help="default: both bundled test rigs. Other rigs require local assets")
    ap.add_argument("--ref", action="append", type=Path, help="default: shot-10.png and f-048.png")
    ap.add_argument("--run-dir", type=Path, default=ROOT / "renders/s013-calibration")
    ap.add_argument("--max-iter", type=int, default=6)
    ap.add_argument("--gain", type=float, default=0.5, help="initial weight of the angular fit, doubled for up to eight refinements")
    ap.add_argument("--tol", type=float, default=5.0, help="target angular residual (degrees)")
    ap.add_argument("--review", action="store_true", help="pause for a human after each iteration (strips in the run dir)")
    ap.add_argument("--writing-on-knee", action="store_true", help="author a screen-left writer with the right foot raised, for a single --ref")
    ap.add_argument("--software", action="store_true", help="render on the CPU (no GPU)")
    args = ap.parse_args()
    if args.writing_on_knee and len(args.ref or []) != 1:
        ap.error("--writing-on-knee needs one explicit --ref")
    if args.max_iter < 1 or not all(math.isfinite(v) and v > 0 for v in (args.tol, args.gain)):
        ap.error("max-iter, tol and gain must be positive")
    lib = calibration_library(args.run_dir / "calibration-library.json", args.rig)
    if args.writing_on_knee:
        library = json.loads(lib.read_text())
        library.append(dict(id="WRITING-BOX", name="Writing prop", kind="Prop", sourceUri="builtin:box"))
        lib.write_text(json.dumps(library, indent=2))
    results = []
    for rig in args.rig or RIGS:
        for ref in args.ref or REFS:
            result = calibrate(rig, ref.resolve(), lib, args.run_dir, args)
            results.append(result)
            (args.run_dir / f"{rig}-{ref.stem}" / "summary.json").write_text(json.dumps(result, indent=2))
            print(rig, ref.name, result.get("reason", result["converged"]))
    (args.run_dir / "summary.json").write_text(json.dumps(results, indent=2))
    sys.exit(0 if all(r["converged"] and r["persistedAfterReload"] for r in results) else 1)


if __name__ == "__main__":
    main()
