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


def build_camera_basis(cam_pos, cam_target):
    fwd = retarget.vec_norm(retarget.vec_sub(cam_target, cam_pos))
    right = retarget.vec_norm(retarget.vec_cross(fwd, (0.0, 1.0, 0.0)))
    up = retarget.vec_cross(right, fwd)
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


def forward_kinematics_joints(skel, bone_map, root_pos, root_yaw_rad, overrides_deg):
    """Evaluate world positions of key COCO-equivalent rig joints."""
    root_q = retarget.euler_xyz_deg_to_quat([0.0, math.degrees(root_yaw_rad), 0.0])
    root_mat = retarget.mat4_from_trs(root_pos, root_q, (1.0, 1.0, 1.0))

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

    cache = {}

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
            q = retarget.quat_mul(retarget.mat4_to_quat(m), local_override_q[idx])
            m = retarget.mat4_from_trs((m[12], m[13], m[14]), q, (1.0, 1.0, 1.0))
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

    # Nose = head_pos + 0.11m along head's +Z forward (SUIT faces +Z at rot_y=0)
    head_name, _, _ = retarget.parse_bone_target(bone_map["head"])
    head_m = world_mat(skel["name_to_idx"][head_name])
    head_fwd = retarget.quat_rotate(retarget.mat4_to_quat(head_m), (0.0, 0.0, 0.11))
    nose_pos = np.array([head_m[12] + head_fwd[0], head_m[13] + head_fwd[1], head_m[14] + head_fwd[2]])

    return {
        0: nose_pos,
        5: pos_of("upper_arm.L"),
        6: pos_of("upper_arm.R"),
        7: pos_of("forearm.L"),
        8: pos_of("forearm.R"),
        9: pos_of("hand.L") if "hand.L" in bone_map else child_pos_of("forearm.L"),
        10: pos_of("hand.R") if "hand.R" in bone_map else child_pos_of("forearm.R"),
        11: pos_of("thigh.L"),
        12: pos_of("thigh.R"),
    }


def fit_ik(skel, bone_map, root_pos, init_yaw, cam, person, min_conf=0.45):
    cam_pos, right, up, fwd = build_camera_basis(cam["pos"], cam["target"])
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

    # Depth-order signs from RTMW3D (more negative z = closer to camera)
    sh_dz_sign = -1.0 if k3[5][2] < k3[6][2] else 1.0  # -1 if L closer than R
    r_wr_closer = k3[10][2] < k3[6][2]

    # Parameter vector:
    # [0]=root_yaw_rad, [1..3]=spine_xyz, [4..6]=head_xyz, [7..9]=upper_arm.R, [10..12]=forearm.R
    # (occluded left arm stays in neutral standing pose if below min_conf)
    theta = np.zeros(13, dtype=float)
    theta[0] = init_yaw

    lb = np.array([-math.pi * 2, -25, -15, -20, -35, -75, -20, -140, -120, -140, -140, -140, -140], dtype=float)
    ub = np.array([math.pi * 2, 25, 15, 20, 35, 75, 20, 140, 120, 140, 140, 140, 140], dtype=float)

    l_arm_ok = sc[7] >= min_conf and sc[9] >= min_conf
    l_arm_fallback = retarget.canonical_to_named_pose(
        skel, bone_map, {"bones": {"leftUpperArm": [0.0, 0.0, -78.0], "leftLowerArm": [0.0, 0.0, 0.0]}}
    )

    def unpack(th):
        ov = {
            "spine": th[1:4].tolist(),
            "head": th[4:7].tolist(),
            "upper_arm.R": th[7:10].tolist(),
            "forearm.R": th[10:13].tolist(),
        }
        if not l_arm_ok:
            ov["upper_arm.L"] = l_arm_fallback.get("upper_arm.L", [0.0, 0.0, -78.0])
            ov["forearm.L"] = l_arm_fallback.get("forearm.L", [0.0, 0.0, 0.0])
        return float(th[0]), ov

    fit_joints = [0, 5, 6, 8, 10, 11, 12] + ([7, 9] if l_arm_ok else [])

    def residual(th):
        yaw, ov = unpack(th)
        j3 = forward_kinematics_joints(skel, bone_map, root_pos, yaw, ov)
        pts = np.stack([j3[idx] for idx in fit_joints], axis=0)
        uv, z_cam = project_points(pts, cam_pos, right, up, fwd, focal_mm, sensor_h_mm)
        idx_map = {j: i for i, j in enumerate(fit_joints)}
        g_cx = 0.5 * (uv[idx_map[5]] + uv[idx_map[6]])
        g_hx = 0.5 * (uv[idx_map[11]] + uv[idx_map[12]])
        g_th = max(1e-4, float(np.linalg.norm(g_cx - g_hx)))

        res = []
        for idx in fit_joints:
            w = float(sc[idx]) if sc[idx] >= min_conf else 0.0
            if w > 0.0:
                g_uv = (uv[idx_map[idx]] - g_cx) / g_th
                diff = (g_uv - target_2d[idx]) * w
                res.extend([diff[0], diff[1]])

        # Weak 3D depth-order prior
        dz_sh = z_cam[idx_map[5]] - z_cam[idx_map[6]]
        if dz_sh * sh_dz_sign < 0.05:
            res.append((dz_sh - sh_dz_sign * 0.15) * 0.4)
        if r_wr_closer:
            dz_wr = z_cam[idx_map[10]] - z_cam[idx_map[6]]
            if dz_wr > -0.05:
                res.append((dz_wr + 0.15) * 0.3)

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
    lam = 1e-2
    r = residual(theta)
    cost = float(np.dot(r, r))
    eps = np.array([1e-3] + [0.1] * 12, dtype=float)

    for _ in range(45):
        J = np.zeros((len(r), len(theta)), dtype=float)
        for j in range(len(theta)):
            th_p = theta.copy()
            th_p[j] += eps[j]
            J[:, j] = (residual(th_p) - r) / eps[j]
        A = J.T @ J + lam * np.eye(len(theta))
        g = J.T @ r
        step = -np.linalg.solve(A, g)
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

    yaw, ov = unpack(theta)
    for k in ov:
        ov[k] = [round(v, 3) for v in ov[k]]
    return {"rootYawRad": round(yaw, 4), "boneOverrides": ov, "finalCost": round(cost, 4)}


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
    asset = next(a for a in lib if a["id"] == args.asset_id)
    glb_path = (args.library.parent / asset["sourceUri"]).resolve()
    skel = retarget.load_glb_skeleton(glb_path, reset_to_bind_pose=bool(asset.get("resetToBindPose", False)))

    scene = json.loads(args.scene.read_text())
    cut = next(c for c in scene["cuts"] if c["id"] == args.cut)
    cam = cut["start"]["camera"]
    pl = cut["start"].get("placements", {}).get(args.placement, scene["placements"][args.placement])
    tf = pl.get("transform", scene["placements"][args.placement]["transform"])
    person = json.loads(args.rtmw3d.read_text())["people"][args.person]

    res = fit_ik(skel, asset["boneMap"], tf["pos"], tf["rot"][1], cam, person)
    print(json.dumps(res, indent=2))


if __name__ == "__main__":
    main()
