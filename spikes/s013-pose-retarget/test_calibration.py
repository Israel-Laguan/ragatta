"""Portable calibration gate regressions. No model, renderer or local images required."""
import copy
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import numpy as np

import closed_loop as loop
import detection_cache
import landmarks
import mcp_client
import retarget


def person(indices):
    points = [[i % 2 * 50, 15 * i, 0.0] for i in range(17)]
    return {"personIndex": 0, "keypoints2d": [p[:2] for p in points], "keypoints3d": points,
            "scores": [float(i in indices) for i in range(17)]}


def diff(a, b):
    return retarget.pose_diff({"people": [a]}, "0", {"people": [b]}, "auto", allow_swap=True)


class Coverage(unittest.TestCase):
    def test_local_rig_is_opt_in_and_preserves_source_profile(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            out = root / "run/library.json"
            mcp_client.calibration_library(out)
            self.assertEqual([a["id"] for a in json.loads(out.read_text())], loop.RIGS)
            source = root / "spikes/s011-matrix-stress/library.json"
            source.parent.mkdir(parents=True)
            thigh = {"node": "Upper_Leg_L_063", "axes": [2, 1, 0]}
            asset = {"id": "SUIT", "sourceUri": "../../local.gltf", "boneMap": {"thigh.L": thigh}}
            source.write_text(json.dumps([asset]))
            with patch.object(mcp_client, "ROOT", root):
                with self.assertRaisesRegex(FileNotFoundError, "SUIT needs the local model"):
                    mcp_client.calibration_library(out, ["SUIT"])
                (root / "local.gltf").touch()
                mcp_client.calibration_library(out, ["SUIT"])
            [selected] = json.loads(out.read_text())
            self.assertEqual(selected["sourceUri"], str((root / "local.gltf").resolve()))
            self.assertEqual(selected["boneMap"]["thigh.L"], thigh)
            self.assertEqual(selected["boneMap"]["hand.L"], "Hand_L_029")
            self.assertEqual(json.loads(source.read_text()), [asset])

    def test_nose_only_and_empty_render_cannot_measure_a_pose(self):
        nose = person([0])
        result = diff(nose, nose)
        self.assertEqual(result["measuredJoints"], 1)
        self.assertEqual(result["boneDeltas"], {})
        self.assertEqual(loop.residuals(result), (None, None))
        empty = retarget.pose_diff({"people": [nose]}, "0", {"people": []}, "auto", allow_swap=True)
        self.assertEqual(loop.residuals(empty), (None, None))
        self.assertIsNone(empty["pck015Th"])
        self.assertFalse(empty["coverageComplete"])

    def test_empty_reference_returns_a_failed_result_without_starting_mcp(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(loop, "extract", return_value=({"people": []}, None)):
            result = loop.calibrate("rig", Path("empty.png"), None, Path(tmp), None)
            self.assertFalse(result["converged"])
            self.assertEqual(result["reason"], "no reference person")

    def test_fallback_limbs_remain_authorable_but_never_measured(self):
        full = person(range(17))
        self.assertEqual(loop.residuals(diff(full, full)), (0, 0))
        torso = person([5, 6, 11, 12])
        self.assertIn("leftUpperArm", retarget.rtmw3d_to_canonical(torso)["bones"])
        for a, b in [(full, torso), (torso, full), (torso, torso)]:
            result = diff(a, b)
            self.assertEqual(set(result["boneDeltas"]), {"spine"})
            self.assertIsNone(loop.residuals(result)[1])
        partial = person(set(range(17)) - {7})
        self.assertNotIn("leftLowerArm", diff(full, partial)["boneDeltas"])
        self.assertFalse(diff(full, partial)["coverageComplete"])
        self.assertEqual(loop.residuals(diff(full, person(set(range(17)) - {11}))), (None, None))

    def test_independent_fk_detects_a_bad_transform_and_missing_bones(self):
        points = {i: np.array([i % 2, 0.1 * i, 0.0]) for i in landmarks.BODY}
        reference = landmarks.directions(points, landmarks.SEGMENTS)
        actor = {"landmarks": {name: {"world": points[i].tolist()} for i, name in landmarks.BODY.items()}}
        measured = landmarks.compare(actor, points, reference)
        self.assertTrue(measured["fkVerified"])
        self.assertAlmostEqual(measured["maxBoneResidualDeg"], 0, places=5)
        actor["landmarks"]["forearm.L"]["world"][0] += 0.2
        self.assertFalse(landmarks.compare(actor, points, reference)["fkVerified"])
        actor["landmarks"]["forearm.L"] = None
        self.assertIsNone(landmarks.compare(actor, points, reference)["maxBoneResidualDeg"])

    def test_head_estimate_cannot_overrule_clipped_silhouette_or_wrong_scale(self):
        actor = {"headClipped": False, "bounds": {"top": 0.0}, "visible": True, "torsoHeightFraction": 0.4,
                 "landmarks": {name: {"screen": [0.5, 0.4]} for name in ("upper_arm.L", "upper_arm.R")}}
        def valid():
            return loop.framing(actor, [0.5, 0.4], 0.4)["valid"]
        self.assertFalse(valid())
        actor["bounds"]["top"] = 0.05
        self.assertTrue(valid())
        self.assertAlmostEqual(loop.framing(actor, [0.5, 0.4], 0.4)["topToShoulderOverTorso"], 0.875)
        actor["torsoHeightFraction"] = 0.3
        self.assertFalse(valid())

    def test_best_iteration_keeps_its_mirror_framing_and_persistence_gate(self):
        first = {"iteration": 1, "body": {"fkVerified": True, "anglesDeg": {"facing": 0, "torso": 1, "rightUpperArm": 1, "leftUpperArm": 4}},
                 "framing": {"valid": True, "torsoHeightFraction": 0.4}, "mirror": {"chosen": "primary"}}
        last = copy.deepcopy(first)
        last.update(iteration=2, mirror={"chosen": "mirrored"}, framing={"valid": False})
        best = min([first, last], key=loop.score)
        result = loop.summarize(best, "rig", Path("ref.png"), "saved", True, 5)
        self.assertEqual(result["mirror"], first["mirror"])
        self.assertEqual(result["framing"], first["framing"])
        self.assertTrue(result["converged"])
        self.assertFalse(loop.summarize(best, "rig", Path("ref.png"), "saved", False, 5)["converged"])
        self.assertFalse(loop.within_tolerance(first, 4))
        first["body"]["anglesDeg"] = {"facing": 0, "torso": 0, "leftUpperArm": 0}
        self.assertFalse(loop.within_tolerance(first, 5))
        first["body"]["anglesDeg"] = {}
        self.assertFalse(loop.within_tolerance(first, 5))

    def test_cache_reuse_replacement_and_missing_overlay(self):
        calls = []
        def run(image, folder):
            calls.append(image)
            (folder / "frame.rtmw3d.json").write_text(json.dumps({"people": [], "run": len(calls)}))
            (folder / "frame.overlay.png").write_bytes(image.read_bytes())

        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "frame.png"
            def extract(config):
                return detection_cache.cached(path, tmp, config, run)
            path.write_bytes(b"original")
            doc, _ = extract({"mode": "balanced"})
            self.assertEqual(extract({"mode": "balanced"})[0], doc)
            path.write_bytes(b"rerendered")
            self.assertEqual(extract({"mode": "balanced"})[0]["run"], 2)
            doc, overlay = extract({"mode": "lightweight"})
            self.assertEqual(doc["run"], 3)
            overlay.unlink()
            self.assertEqual(extract({"mode": "lightweight"})[0]["run"], 4)
