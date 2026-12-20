"""T-068 portable tests: canonical validation, missing joints, axis maps, bind reset, knee signs, twist limits, the
label-swap diff and (with a built ragatta-api) the MCP pose round trip with moving and frozen clips.

  python3 -m unittest discover -s spikes/s013-pose-retarget -v

Needs only numpy (fit_ik); no RTMW3D models, no GPU unless the MCP test finds a ragatta-api binary.
"""

import copy
import json
import math
import tempfile
import unittest
from pathlib import Path

import retarget
from mcp_client import ROOT, McpClient, calibration_library, find_server

try:
    import numpy as np

    import fit_ik
except ImportError:  # pragma: no cover
    np = fit_ik = None

RIGS = {"TEST-RIGGEDFIGURE": ("RiggedFigure.glb", "figure.map.json"), "TEST-CESIUMMAN": ("CesiumMan.glb", "cesium.map.json")}
EXAMPLE = json.loads((ROOT / "docs/spikes/pose.example.json").read_text())


def rig(asset_id, reset=True):
    glb, profile = RIGS[asset_id]
    return retarget.load_glb_skeleton(ROOT / "assets/test" / glb, reset_to_bind_pose=reset), json.loads((ROOT / "docs/spikes" / profile).read_text())["boneMap"]


def fixture_map(asset_id):
    return next(a for a in json.loads((ROOT / "assets/test/legacy-library.json").read_text()) if a["id"] == asset_id)["boneMap"]


class Canonical(unittest.TestCase):
    def test_profile_preserves_legacy_axis_mapping(self):
        mapped = {"node": "Skull", "sign": [-1, 1, -1]}
        asset = {"rigProfile": {"bones": {"head": {"nodeName": "Skull"}}}, "legacyMap": {"head": mapped}}
        self.assertEqual(retarget.asset_bone_map(asset)["head"], mapped)

    def test_the_example_is_valid_and_bad_poses_are_rejected(self):
        retarget.validate_canonical(EXAMPLE)
        for key, value in [("version", 2), ("standard", "smpl"), ("units", "rad"), ("eulerOrder", "ZYX"), ("facingDeg", float("nan"))]:
            with self.subTest(key=key), self.assertRaises(ValueError):
                retarget.validate_canonical({**EXAMPLE, key: value})
        for bones in [{"tail": [0, 0, 0]}, {"head": [0, 0]}, {"head": [0, float("inf"), 0]}, []]:
            with self.subTest(bones=bones), self.assertRaises(ValueError):
                retarget.validate_canonical({**EXAMPLE, "bones": bones})

    def test_every_canonical_joint_resolves_through_the_full_profiles(self):
        for asset_id in RIGS:
            skel, bone_map = rig(asset_id)
            self.assertEqual(retarget.missing_bones(skel, bone_map, EXAMPLE), [], asset_id)

    def test_incomplete_fixture_maps_report_missing_bones_explicitly(self):
        skel, _ = rig("TEST-RIGGEDFIGURE")
        missing = {m["bone"]: m["reason"] for m in retarget.missing_bones(skel, fixture_map("TEST-RIGGEDFIGURE"), EXAMPLE)}
        self.assertEqual(missing, {"spine": "missingBone", "chest": "missingBone", "neck": "missingBone", "head": "missingBone"})
        bad = {**rig("TEST-CESIUMMAN")[1], "head": "no_such_node"}
        self.assertEqual(retarget.missing_bones(rig("TEST-CESIUMMAN")[0], bad, EXAMPLE), [{"bone": "head", "ragattaBone": "head", "node": "no_such_node", "reason": "missingNode"}])

    def test_axis_permutation_and_sign_round_trip(self):
        axes, sign = [2, 0, 1], [-1.0, 1.0, -1.0]
        node = retarget.apply_bone_target([10.0, 20.0, 30.0], axes, sign)
        self.assertEqual(node, [-30.0, 10.0, -20.0])
        self.assertEqual(retarget.invert_bone_target(node, axes, sign), [10.0, 20.0, 30.0])

    def test_both_rigs_verify_with_and_without_bind_reset(self):
        for asset_id, (glb, _) in RIGS.items():
            for reset in (True, False):
                _, bone_map = rig(asset_id)
                _, errors = retarget.verify_rig(ROOT / "assets/test" / glb, bone_map, EXAMPLE, reset_to_bind_pose=reset)
                with self.subTest(rig=asset_id, reset=reset):
                    self.assertLess(max(e for _, e in errors), 1.0)

    def test_starter_semantic_pose_presets_validate_and_retarget(self):
        preset_files = sorted((ROOT / "assets/poses").glob("*.json"))
        self.assertGreaterEqual(len(preset_files), 5)
        self.assertTrue({"stand_idle", "stand_talk", "seated", "aim_pistol", "write_pad_knee"}.issubset({p.stem for p in preset_files}))
        for path in preset_files:
            pose = json.loads(path.read_text())
            retarget.validate_canonical(pose)
            for asset_id, (glb, _) in RIGS.items():
                skel, bone_map = rig(asset_id)
                with self.subTest(preset=path.stem, rig=asset_id):
                    self.assertEqual(retarget.missing_bones(skel, bone_map, pose), [])
                    _, errors = retarget.verify_rig(ROOT / "assets/test" / glb, bone_map, pose, reset_to_bind_pose=True)
                    self.assertLess(max(e for _, e in errors), 1.0)


@unittest.skipIf(np is None, "numpy not installed")
class Fit(unittest.TestCase):
    CAM = {"pos": [0.0, 1.0, 4.0], "target": [0.0, 1.0, 0.0], "rollDeg": 0.0, "focalLengthMm": 50.0, "sensorHeightMm": 24.0}

    def person(self, asset_id, overrides, yaw=0.0):
        """A synthetic RTMW3D person: the rig's FK joints projected through CAM (pixels), camera depth as z, full confidence."""
        skel, bone_map = rig(asset_id)
        joints = fit_ik.forward_kinematics_joints(skel, bone_map, [0, 0, 0], yaw, overrides)
        basis = fit_ik.build_camera_basis(self.CAM["pos"], self.CAM["target"])
        pts = np.stack([joints.get(i, joints[0]) for i in range(17)])
        uv, z = fit_ik.project_points(pts, *basis, self.CAM["focalLengthMm"])
        k2 = [[float(u * 400 + 480), float(v * 400 + 202)] for u, v in uv] + [[0.0, 0.0]] * 116
        k3 = [[a[0], a[1], float(d)] for a, d in zip(k2, z)] + [[0.0, 0.0, 0.0]] * 116
        scores = [1.0 if i in joints else 0.0 for i in range(17)] + [0.0] * 116
        return {"personIndex": 0, "bodyConf": 1.0, "faceConf": 1.0, "keypoints2d": k2, "keypoints3d": k3, "scores": scores}

    def test_knee_signs_bend_backward_on_both_rigs(self):
        for asset_id in RIGS:
            skel, bone_map = rig(asset_id)
            for shin, knee, ankle in (("shin.L", 13, 15), ("shin.R", 14, 16)):
                sign = fit_ik.detect_knee_sign(skel, bone_map, shin, knee, ankle)
                j = fit_ik.forward_kinematics_joints(skel, bone_map, [0, 0, 0], 0.0, {shin: [sign * 60.0, 0.0, 0.0]})
                with self.subTest(rig=asset_id, shin=shin):
                    self.assertLess(j[ankle][2], j[knee][2] - 0.05, "the ankle goes behind the knee")

    def test_the_fit_keeps_spine_twist_within_15_degrees_and_reports_mirror_candidates(self):
        skel, bone_map = rig("TEST-CESIUMMAN")
        target = self.person("TEST-CESIUMMAN", {"spine": [0.0, 40.0, 0.0], "upper_arm.L": [0.0, 0.0, -60.0]}, yaw=0.3)
        fit = fit_ik.fit_ik(skel, bone_map, [0, 0, 0], 0.0, self.CAM, target)
        self.assertLessEqual(abs(fit["boneOverrides"]["spine"][1]), 15.0 + 1e-6)
        self.assertIn(fit["mirror"]["chosen"], ("primary", "mirrored"))
        self.assertLessEqual(fit["finalCost"], min(fit["mirror"]["primary"], fit["mirror"]["mirrored"]) + 1e-4)

    def test_a_fixture_map_without_a_head_fails_with_missing_bones(self):
        skel, _ = rig("TEST-RIGGEDFIGURE")
        with self.assertRaisesRegex(ValueError, "head: missingBone"):
            fit_ik.fit_ik(skel, fixture_map("TEST-RIGGEDFIGURE"), [0, 0, 0], 0.0, self.CAM, self.person("TEST-RIGGEDFIGURE", {}))

    def test_mirrored_yaw_reflects_facing_through_the_image_plane(self):
        fwd = (0.0, 0.0, -1.0)
        self.assertAlmostEqual(fit_ik.mirrored_yaw(0.3, fwd), math.pi - 0.3, places=6)
        self.assertAlmostEqual(fit_ik.mirrored_yaw(math.pi / 2, fwd), math.pi / 2, places=6, msg="a side view is its own mirror")

    def test_the_diff_recovers_a_render_whose_left_and_right_labels_are_swapped(self):
        ref = self.person("TEST-CESIUMMAN", {"upper_arm.L": [0.0, 0.0, -60.0], "forearm.R": [0.0, 30.0, 0.0]})
        doc = {"width": 960, "height": 404, "people": [ref]}
        swapped = {**doc, "people": [retarget.swap_lr(ref)]}
        plain = retarget.pose_diff(doc, "0", swapped, "0")
        fixed = retarget.pose_diff(doc, "0", swapped, "0", allow_swap=True)
        self.assertLess(plain["pck015Th"], 100.0)
        self.assertEqual((fixed["pck015Th"], fixed["renderLabelsSwapped"], fixed["meanDistTh"]), (100.0, True, 0.0))
        self.assertEqual(retarget.swap_lr(retarget.swap_lr(ref)), ref)


@unittest.skipIf(find_server() is None, "no ragatta-api binary (cargo build -p ragatta-api)")
class McpRoundTrip(unittest.TestCase):
    def test_named_poses_persist_and_clip_layering_moves_or_freezes(self):
        with tempfile.TemporaryDirectory() as tmp:
            lib = calibration_library(Path(tmp) / "library.json")
            self.assertEqual(json.loads(lib.read_text())[1]["boneMap"]["head"], "Skeleton_neck_joint_2")
            self.assertEqual(fixture_map("TEST-CESIUMMAN"), {}, "the test fixture keeps its incomplete map")
            skel, bone_map = rig("TEST-CESIUMMAN")
            ov = retarget.canonical_to_named_pose(skel, bone_map, EXAMPLE)
            cam = {"pos": [0, 1, 4], "target": [0, 1, 0], "focalLengthMm": 35.0}
            scene = {"schemaVersion": 1, "id": "t068", "name": "T-068", "placements": {"actor": {"id": "actor", "assetId": "TEST-CESIUMMAN"}},
                     "cuts": [{"id": "SHOT", "order": 1, "name": "Shot", "durationFrames": 24, "deterministicSeed": 1, "start": {"camera": cam}, "end": {"camera": cam}}]}
            with McpClient(lib, tmp) as mcp:
                mcp.call("load_scene", {"scene": scene})
                mcp.call("upsert_pose", {"id": "TEST-CESIUMMAN", "pose_id": "calib", "bone_overrides": ov, "replace": True})
                mcp.call("update_placement", {"id": "actor", "pose_or_anim": "calib", "transform": {"pos": [0, 0, 0], "rot": [0, 0.5, 0], "scale": [1, 1, 1]}})
                report = mcp.call("frame_report", {"cut_id": "SHOT", "frame": 0, "width": 160, "height": 120})
                actor = next(p for p in report["placements"] if p["id"] == "actor")
                self.assertIn("headClipped", actor)
                before = mcp.call("get_scene")["scene"]["poseOverrides"]["TEST-CESIUMMAN"]["calib"]
                mcp.call("save_session", {"name": "t068"})
                mcp.call("open_session", {"name": "t068", "strict": True})
                saved = mcp.call("get_scene")["scene"]
                pose = saved["poseOverrides"]["TEST-CESIUMMAN"]["calib"]
                self.assertEqual(saved["schemaVersion"], 2)
                self.assertEqual(pose, before)
                self.assertEqual(len(pose["rotations"]) + len(pose.get("nodeRotations", {})), len(ov))
                self.assertAlmostEqual(saved["placements"]["actor"]["transform"]["rot"][1], 0.5, places=5)

                def hand(frame):
                    r = mcp.call("frame_report", {"cut_id": "SHOT", "frame": frame, "width": 160, "height": 120})
                    return next(p for p in r["placements"] if p["id"] == "actor")["landmarks"]["hand.L"]["world"]

                for pose_id, sample, moves in (("moving", None, True), ("frozen", 0.5, False)):
                    args = {"id": "TEST-CESIUMMAN", "pose_id": pose_id, "source_clip": "clip0", "bone_overrides": {"head": [0, 20, 0]}, "replace": True}
                    if sample is not None:
                        args["sample_time_sec"] = sample
                    mcp.call("upsert_pose", args)
                    mcp.call("update_placement", {"id": "actor", "pose_or_anim": pose_id})
                    with self.subTest(pose=pose_id):
                        self.assertEqual(hand(0) != hand(12), moves)
                bad = copy.deepcopy(ov)
                bad["head"] = [float("nan")] * 3
                before = mcp.call("get_scene")
                with self.assertRaises(Exception):
                    mcp.call("upsert_pose", {"id": "TEST-CESIUMMAN", "pose_id": "calib", "bone_overrides": {"head": "x"}})
                self.assertEqual(mcp.call("get_scene"), before, "a rejected edit changes nothing")


if __name__ == "__main__":
    unittest.main()
