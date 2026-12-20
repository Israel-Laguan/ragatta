#!/usr/bin/env python3
"""S-013 camera-aware 2D+3D IK pose fitter (NumPy + retarget.py).

Optimizes root_yaw + boneOverrides directly on the target glTF rig so its
2D camera projection matches RTMW3D's 2D keypoints (normalized by torso height)
while respecting RTMW3D's 3D depth ordering and anatomical priors.
"""

import argparse
import json
import math
from pathlib import Path

import numpy as np
import retarget
import landmarks
import writing


def build_camera_basis(cam_pos, cam_target, roll_deg=0.0):
    fwd = retarget.vec_norm(retarget.vec_sub(cam_target, cam_pos))
    right = retarget.vec_norm(retarget.vec_cross(fwd, (0.0, 1.0, 0.0)))
    up = retarget.vec_cross(right, fwd)
    if abs(roll_deg) > 1e-6:
        r = math.radians(-roll_deg)
        c, s = math.cos(r), math.sin(r)
        right_rot = retarget.vec_add(retarget.vec_scale(right, c), retarget.vec_scale(up, s))
        up_rot = retarget.vec_sub(retarget.vec_scale(up, c), retarget.vec_scale(right, s))
        right, up = right_rot, up_rot
    return np.array(cam_pos, dtype=float), np.array(right), np.array(up), np.array(fwd)


def project_points(pts_world, cam_pos, right, up, fwd, focal_mm, sensor_h_mm=24.0):
    rel = pts_world - cam_pos
    x = rel @ right
    y = rel @ up
    z = np.maximum(0.1, rel @ fwd)
    f = focal_mm / sensor_h_mm
    u = (x / z) * f
    v = -(y / z) * f  # +v down in image space
    return np.stack([u, v], axis=-1), z


def forward_kinematics_joints(skel, bone_map, root_pos, root_yaw_rad, overrides_deg, root_scale=(1.0, 1.0, 1.0), world_out=None):
    """Evaluate world positions of key COCO-equivalent rig joints."""
    root_q = retarget.euler_xyz_deg_to_quat([0.0, math.degrees(root_yaw_rad), 0.0])
    root_mat = retarget.mat4_from_trs(root_pos, root_q, root_scale)

    # Map node_idx -> resolved local override quat
    local_override_q = {}
    for rag_bone, deg in overrides_deg.items():
        if rag_bone not in bone_map:
            continue
        node_name, axes, sign = retarget.parse_bone_target(bone_map[rag_bone])
        if node_name not in skel["name_to_idx"]:
            continue
        j_idx = skel["name_to_idx"][node_name]
        node_deg = retarget.apply_bone_target(deg, axes, sign)
        local_override_q[j_idx] = retarget.euler_xyz_deg_to_quat(node_deg)

    cache = {} if world_out is None else world_out

    def node_local(idx):
        if idx in skel["bind_locals"]:
            m = skel["bind_locals"][idx]
        else:
            n = skel["nodes"][idx]
            if "matrix" in n:
                m = list(n["matrix"])
            else:
                m = retarget.mat4_from_trs(
                    n.get("translation", [0.0, 0.0, 0.0]),
                    n.get("rotation", [0.0, 0.0, 0.0, 1.0]),
                    n.get("scale", [1.0, 1.0, 1.0]),
                )
        if idx in local_override_q:
            sx = retarget.vec_len((m[0], m[1], m[2])) or 1.0
            sy = retarget.vec_len((m[4], m[5], m[6])) or 1.0
            sz = retarget.vec_len((m[8], m[9], m[10])) or 1.0
            q = retarget.quat_mul(retarget.mat4_to_quat(m), local_override_q[idx])
            m = retarget.mat4_from_trs((m[12], m[13], m[14]), q, (sx, sy, sz))
        return m

    def world_mat(idx):
        if idx in cache:
            return cache[idx]
        m = node_local(idx)
        p = skel["parents"].get(idx)
        w = retarget.mat4_mul(world_mat(p), m) if p is not None else retarget.mat4_mul(root_mat, m)
        cache[idx] = w
        return w

    def pos_of(rag_bone):
        node_name, _, _ = retarget.parse_bone_target(bone_map[rag_bone])
        m = world_mat(skel["name_to_idx"][node_name])
        return np.array([m[12], m[13], m[14]], dtype=float)

    def child_pos_of(rag_bone):
        node_name, _, _ = retarget.parse_bone_target(bone_map[rag_bone])
        j_idx = skel["name_to_idx"][node_name]
        kids = skel["nodes"][j_idx].get("children", [])
        if not kids:
            return pos_of(rag_bone)
        m = world_mat(kids[0])
        return np.array([m[12], m[13], m[14]], dtype=float)

    # Nose & ears = head_pos + asset-space offsets (the model faces +Z) turned by the head's rotation away from its bind pose,
    # so they do not depend on how the rig's head bone axes are oriented.
    head_name, _, _ = retarget.parse_bone_target(bone_map["head"])
    head_idx = skel["name_to_idx"][head_name]
    head_m = world_mat(head_idx)
    head_q = retarget.mat4_to_quat(head_m)
    bind_q = retarget.mat4_to_quat(skel["bind_globals"][head_idx]) if head_idx in skel["bind_globals"] else (0.0, 0.0, 0.0, 1.0)
    q_asset_head = retarget.quat_mul(retarget.quat_mul(retarget.quat_conj(root_q), head_q), retarget.quat_conj(bind_q))

    def facial_offset(local_off):
        v_asset = retarget.quat_rotate(q_asset_head, local_off)
        v_scaled = (v_asset[0] * root_scale[0], v_asset[1] * root_scale[1], v_asset[2] * root_scale[2])
        return retarget.quat_rotate(root_q, v_scaled)

    head_fwd = facial_offset((0.0, 0.0, 0.12))
    ear_l_off = facial_offset((0.08, 0.03, 0.0))
    ear_r_off = facial_offset((-0.08, 0.03, 0.0))
    nose_pos = np.array([head_m[12] + head_fwd[0], head_m[13] + head_fwd[1], head_m[14] + head_fwd[2]])
    ear_l_pos = np.array([head_m[12] + ear_l_off[0], head_m[13] + ear_l_off[1], head_m[14] + ear_l_off[2]])
    ear_r_pos = np.array([head_m[12] + ear_r_off[0], head_m[13] + ear_r_off[1], head_m[14] + ear_r_off[2]])

    return {
        0: nose_pos,
        3: ear_l_pos,
        4: ear_r_pos,
        5: pos_of("upper_arm.L"),
        6: pos_of("upper_arm.R"),
        7: pos_of("forearm.L"),
        8: pos_of("forearm.R"),
        9: pos_of("hand.L") if "hand.L" in bone_map else child_pos_of("forearm.L"),
        10: pos_of("hand.R") if "hand.R" in bone_map else child_pos_of("forearm.R"),
        11: pos_of("thigh.L"),
        12: pos_of("thigh.R"),
        13: pos_of("shin.L"),
        14: pos_of("shin.R"),
        15: child_pos_of("shin.L"),
        16: child_pos_of("shin.R"),
    }


# Bones forward_kinematics_joints reads (hands fall back to the forearm's child joint).
REQUIRED_BONES = ["head", "upper_arm.L", "upper_arm.R", "forearm.L", "forearm.R", "thigh.L", "thigh.R", "shin.L", "shin.R"]


def check_rig(skel, bone_map):
    """Raises ValueError naming every required bone the rig cannot resolve (`missingBone` / `missingNode`)."""
    missing = []
    for bone in REQUIRED_BONES:
        if bone not in bone_map:
            missing.append(f"{bone}: missingBone")
        elif retarget.parse_bone_target(bone_map[bone])[0] not in skel["name_to_idx"]:
            missing.append(f"{bone}: missingNode")
    if missing:
        raise ValueError("rig cannot be fitted: " + ", ".join(missing))


def flexion_axis(skel, bone_map, bone, start, end):
    """Signed canonical axis that most strongly moves the child toward +Z in bind."""
    def depth(angle):
        j = forward_kinematics_joints(skel, bone_map, [0, 0, 0], 0.0, {bone: angle})
        return j[end][2] - j[start][2]

    changes = [depth(axis) - depth(-axis) for axis in 30.0 * np.eye(3)]
    i = int(np.argmax(np.abs(changes)))
    return np.eye(3)[i] * np.sign(changes[i])


def detect_knee_sign(skel, bone_map, shin_bone, knee_idx, ankle_idx):
    """+1 or -1: the sign of shin X rotation that bends this rig's knee backward (ankle towards -Z, behind the knee)."""
    j_p = forward_kinematics_joints(skel, bone_map, [0, 0, 0], 0.0, {shin_bone: [30.0, 0.0, 0.0]})
    j_m = forward_kinematics_joints(skel, bone_map, [0, 0, 0], 0.0, {shin_bone: [-30.0, 0.0, 0.0]})
    dz_p = j_p[ankle_idx][2] - j_p[knee_idx][2]
    dz_m = j_m[ankle_idx][2] - j_m[knee_idx][2]
    return 1.0 if dz_p < dz_m else -1.0


def mirrored_yaw(yaw, fwd):
    """The facing that projects to nearly the same 2D silhouette: reflect the facing (+Z turned by yaw) through the image plane."""
    d = np.array([math.sin(yaw), 0.0, math.cos(yaw)])
    f = np.array([fwd[0], 0.0, fwd[2]])
    f = f / max(1e-9, float(np.linalg.norm(f)))
    m = d - 2.0 * float(d @ f) * f
    return math.atan2(m[0], m[2])


def fit_ik(skel, bone_map, root_pos, init_yaw, cam, person, min_conf=0.45, root_scale=(1.0, 1.0, 1.0), direction_targets=None, direction_weight=1.0, writing_on_knee=False):
    check_rig(skel, bone_map)
    cam_pos, right, up, fwd = build_camera_basis(cam["pos"], cam["target"], cam.get("rollDeg", 0.0))
    focal_mm = cam.get("focalLengthMm", 42.0)
    sensor_h_mm = cam.get("sensorHeightMm", 24.0)

    k2 = person["keypoints2d"]
    k3 = person["keypoints3d"]
    sc = person["scores"]

    # Normalize target 2D keypoints by torso height
    rcx = 0.5 * (k2[5][0] + k2[6][0])
    rcy = 0.5 * (k2[5][1] + k2[6][1])
    rhx = 0.5 * (k2[11][0] + k2[12][0])
    rhy = 0.5 * (k2[11][1] + k2[12][1])
    r_th = max(1.0, math.hypot(rcx - rhx, rcy - rhy))

    target_2d = {idx: np.array([(k2[idx][0] - rcx) / r_th, (k2[idx][1] - rcy) / r_th]) for idx in [0, 5, 6, 7, 8, 9, 10, 11, 12]}

    # Occlusion-based +/-yaw disambiguation: more visible side is closer to camera
    left_vis = sc[3] + sc[5] + sc[7]
    right_vis = sc[4] + sc[6] + sc[8]
    if abs(left_vis - right_vis) > 0.15:
        sh_dz_sign = -1.0 if left_vis > right_vis else 1.0
    else:
        sh_dz_sign = -1.0 if k3[5][2] < k3[6][2] else 1.0
    r_wr_closer = sc[10] >= min_conf and k3[10][2] < k3[6][2]

    # Parameter vector:
    # [0]=root_yaw_rad, [1..3]=spine, [4..6]=head, [7..9]=upper_arm.R, [10..12]=forearm.R,
    # [13..15]=upper_arm.L, [16..18]=forearm.L, [19..21]=thigh.L, [22..24]=thigh.R, [25]=shin.L_x, [26]=shin.R_x
    theta = np.zeros(27, dtype=float)
    theta[0] = init_yaw

    lb = np.array(
        [-math.pi * 2, -25, -15, -20, -55, -75, -20] + [-140, -120, -140] * 4 + [-110, -45, -45] * 2 + [0.0, 0.0],
        dtype=float,
    )
    ub = np.array(
        [math.pi * 2, 25, 15, 20, 55, 75, 20] + [140, 120, 140] * 4 + [110, 45, 45] * 2 + [135.0, 135.0],
        dtype=float,
    )

    # Auto-detect backward (-Z) knee-bend X sign for this rig
    knee_sign_l = detect_knee_sign(skel, bone_map, "shin.L", 13, 15)
    knee_sign_r = detect_knee_sign(skel, bone_map, "shin.R", 14, 16)

    l_arm_ok = sc[5] >= min_conf and sc[7] >= min_conf
    r_arm_ok = sc[6] >= min_conf and sc[8] >= min_conf
    l_leg_ok = sc[13] >= min_conf
    r_leg_ok = sc[14] >= min_conf
    l_ank_ok = sc[15] >= 0.35 and l_leg_ok
    r_ank_ok = sc[16] >= 0.35 and r_leg_ok

    if writing_on_knee:
        if not all(sc[i] >= min_conf for i in (5, 6, 7, 8, 9, 10, 11, 12, 14)):
            raise ValueError("writing guidance needs confident arms, hips and right knee")
        # The occluded left leg can be mislabeled as a second raised knee.
        l_leg_ok, l_ank_ok, r_ank_ok = True, False, True
        hip_axis = flexion_axis(skel, bone_map, "thigh.R", 12, 14)
        knee_axis = -flexion_axis(skel, bone_map, "shin.R", 14, 16)
        theta[22:25] = hip_axis * 90
        lb[22:25] = -45 - 65 * abs(hip_axis)
        ub[22:25] = -lb[22:25]
        theta[26] = 90.0

    l_arm_fallback = retarget.canonical_to_named_pose(
        skel, bone_map, {"bones": {"leftUpperArm": [0.0, 0.0, -78.0], "leftLowerArm": [0.0, 0.0, 0.0]}}
    )
    r_arm_fallback = retarget.canonical_to_named_pose(
        skel, bone_map, {"bones": {"rightUpperArm": [0.0, 0.0, 78.0], "rightLowerArm": [0.0, 0.0, 0.0]}}
    )

    def unpack(th):
        ov = {"spine": th[1:4].tolist(), "head": th[4:7].tolist()}
        if r_arm_ok:
            ov["upper_arm.R"] = th[7:10].tolist()
            ov["forearm.R"] = th[10:13].tolist()
        else:
            ov["upper_arm.R"] = r_arm_fallback.get("upper_arm.R", [0.0, 0.0, 78.0])
            ov["forearm.R"] = r_arm_fallback.get("forearm.R", [0.0, 0.0, 0.0])
        if l_arm_ok:
            ov["upper_arm.L"] = th[13:16].tolist()
            ov["forearm.L"] = th[16:19].tolist()
        else:
            ov["upper_arm.L"] = l_arm_fallback.get("upper_arm.L", [0.0, 0.0, -78.0])
            ov["forearm.L"] = l_arm_fallback.get("forearm.L", [0.0, 0.0, 0.0])
        if l_leg_ok:
            ov["thigh.L"] = th[19:22].tolist()
        if r_leg_ok:
            ov["thigh.R"] = th[22:25].tolist()
        if l_ank_ok:
            ov["shin.L"] = [knee_sign_l * float(th[25]), 0.0, 0.0]
        if writing_on_knee:
            ov["shin.R"] = (knee_axis * th[26]).tolist()
        elif r_ank_ok:
            ov["shin.R"] = [knee_sign_r * float(th[26]), 0.0, 0.0]
        return float(th[0]), ov

    fit_joints = (
        [0, 5, 6, 11, 12]
        + ([3] if sc[3] >= min_conf else [])
        + ([4] if sc[4] >= min_conf else [])
        + ([8, 10] if r_arm_ok else [])
        + ([7, 9] if l_arm_ok else [])
        + ([13] if l_leg_ok and not writing_on_knee else [])
        + ([14] if r_leg_ok else [])
        + ([15] if l_ank_ok else [])
        + ([16] if r_ank_ok and not writing_on_knee else [])
    )
    for idx in fit_joints:
        if idx not in target_2d:
            target_2d[idx] = np.array([(k2[idx][0] - rcx) / r_th, (k2[idx][1] - rcy) / r_th])

    def residual(th):
        yaw, ov = unpack(th)
        j3 = forward_kinematics_joints(skel, bone_map, root_pos, yaw, ov, root_scale=root_scale)
        pts = np.stack([j3[idx] for idx in fit_joints], axis=0)
        uv, z_cam = project_points(pts, cam_pos, right, up, fwd, focal_mm, sensor_h_mm)
        idx_map = {j: i for i, j in enumerate(fit_joints)}
        g_cx = 0.5 * (uv[idx_map[5]] + uv[idx_map[6]])
        g_hx = 0.5 * (uv[idx_map[11]] + uv[idx_map[12]])
        g_th = max(1e-4, float(np.linalg.norm(g_cx - g_hx)))

        res = []
        for idx in fit_joints:
            thr = 0.35 if idx in (13, 14, 15, 16) else min_conf
            w = float(sc[idx]) if sc[idx] >= thr else 0.0
            if w > 0.0:
                g_uv = (uv[idx_map[idx]] - g_cx) / g_th
                diff = (g_uv - target_2d[idx]) * w
                res.extend([diff[0], diff[1]])

        if writing_on_knee:
            projected = {i: (uv[idx_map[i]] - g_cx) / g_th for i in (9, 10, 14)}
            res.extend(writing.residual(j3, projected, target_2d))
        elif direction_targets:
            actual = landmarks.directions(j3, direction_targets)
            for name, wanted in direction_targets.items():
                res.extend((actual[name] - wanted) * direction_weight)

        # Weak 3D depth-order prior (fixed residual length for Jacobian stability)
        dz_sh = z_cam[idx_map[5]] - z_cam[idx_map[6]]
        res.append((dz_sh - sh_dz_sign * 0.15) * 0.4 if not writing_on_knee and dz_sh * sh_dz_sign < 0.05 else 0.0)
        if not writing_on_knee and r_arm_ok and r_wr_closer:
            dz_wr = z_cam[idx_map[10]] - z_cam[idx_map[6]]
            res.append((dz_wr + 0.15) * 0.3 if dz_wr > -0.05 else 0.0)
        else:
            res.append(0.0)

        # Mild regularization
        res.extend((th[1:] * 0.002).tolist())
        return np.array(res, dtype=float)

    # Coarse-to-fine global root_yaw search (8 angles) before Gauss-Newton
    best_th = theta.copy()
    best_c = float("inf")
    for k in range(8):
        cand = theta.copy()
        cand[0] = init_yaw + k * (math.pi / 4.0)
        rc = residual(cand)
        cc = float(np.dot(rc, rc))
        if cc < best_c:
            best_c = cc
            best_th = cand
    theta = best_th

    # Damped Gauss-Newton (Levenberg-Marquardt)
    eps = np.array([1e-3] + [0.1] * 26, dtype=float)

    def refine(theta):
        lam = 1e-2
        r = residual(theta)
        cost = float(np.dot(r, r))
        for _ in range(45):
            J = np.zeros((len(r), len(theta)), dtype=float)
            for j in range(len(theta)):
                th_p = theta.copy()
                th_p[j] += eps[j]
                J[:, j] = (residual(th_p) - r) / eps[j]
            A = J.T @ J + lam * np.eye(len(theta))
            g = J.T @ r
            step = -np.linalg.solve(A, g)
            # Re-solve on free axes if the unconstrained step tries to push farther past a limit.
            fixed = ((theta <= lb) & (step < 0)) | ((theta >= ub) & (step > 0))
            if fixed.any():
                step[fixed] = 0
                step[~fixed] = -np.linalg.solve(A[~fixed][:, ~fixed], g[~fixed])
            th_new = np.clip(theta + step, lb, ub)
            r_new = residual(th_new)
            c_new = float(np.dot(r_new, r_new))
            if c_new < cost:
                theta, r, cost = th_new, r_new, c_new
                lam = max(1e-4, lam * 0.5)
                if np.linalg.norm(step) < 1e-4:
                    break
            else:
                lam = min(1e2, lam * 2.0)
        return theta, cost

    # Mirrored-yaw candidate: front/back flips project alike, so refine both and keep the lower cost. The residual carries the
    # visibility (occluded side is farther) and RTMW3D depth-order priors that break the tie.
    theta, cost = refine(theta)
    mirror = theta.copy()
    mirror[0] = mirrored_yaw(theta[0], fwd)
    mirror_theta, mirror_cost = refine(mirror)
    costs = {"primary": round(cost, 4), "mirrored": round(mirror_cost, 4), "mirroredYawRad": round(float(mirror_theta[0]), 4)}
    chosen = "mirrored" if mirror_cost < cost else "primary"
    if chosen == "mirrored":
        theta, cost = mirror_theta, mirror_cost

    yaw, ov = unpack(theta)
    if writing_on_knee:
        world = {}
        forward_kinematics_joints(skel, bone_map, root_pos, yaw, ov, root_scale, world)
        ov.update(writing.grip(skel, bone_map, world))
    for k in ov:
        ov[k] = [round(v, 3) for v in ov[k]]
    return {"rootYawRad": round(yaw, 4), "boneOverrides": ov, "finalCost": round(cost, 4), "mirror": {"chosen": chosen, **costs}}


def main():
    parser = argparse.ArgumentParser(description="S-013 camera-aware 2D+3D IK pose fitter")
    parser.add_argument("--rtmw3d", type=Path, required=True)
    parser.add_argument("--person", type=int, default=1)
    parser.add_argument("--library", type=Path, required=True)
    parser.add_argument("--asset-id", type=str, required=True)
    parser.add_argument("--scene", type=Path, required=True)
    parser.add_argument("--cut", type=str, required=True)
    parser.add_argument("--placement", type=str, default="agent")
    args = parser.parse_args()

    lib = json.loads(args.library.read_text())
    asset = next(a for a in (lib["assets"] if isinstance(lib, dict) else lib) if a["id"] == args.asset_id)
    glb_path = (args.library.parent / asset["sourceUri"]).resolve()
    skel = retarget.load_glb_skeleton(glb_path, reset_to_bind_pose=bool(asset.get("resetToBindPose", False)))

    scene = json.loads(args.scene.read_text())
    cut = next(c for c in scene["cuts"] if c["id"] == args.cut)
    cam = cut["start"]["camera"]
    pl = cut["start"].get("placements", {}).get(args.placement, scene["placements"][args.placement])
    tf = pl.get("transform", scene["placements"][args.placement]["transform"])
    people = json.loads(args.rtmw3d.read_text()).get("people", [])
    if not 0 <= args.person < len(people):
        parser.error("no detection for the requested person")
    person = people[args.person]

    unit_s = float(asset.get("unitScale", 1.0))
    pl_s = tf.get("scale", [1.0, 1.0, 1.0])
    eff_scale = (pl_s[0] * unit_s, pl_s[1] * unit_s, pl_s[2] * unit_s)
    res = fit_ik(skel, retarget.asset_bone_map(asset), tf["pos"], tf["rot"][1], cam, person, root_scale=eff_scale)
    print(json.dumps(res, indent=2))


if __name__ == "__main__":
    main()
