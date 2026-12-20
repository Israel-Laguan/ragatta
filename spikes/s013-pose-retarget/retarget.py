#!/usr/bin/env python3
"""S-013 two-stage pose pipeline (pure Python 3 stdlib):
  Stage 1: RTMW3D 133-kpt 3D JSON  ->  Canonical Humanoid Pose v1 (VRM 1.0 humanoid rotations)
  Stage 2: Canonical Humanoid Pose v1 -> Ragatta NamedPose boneOverrides (RiggedFigure / CesiumMan)
"""

import argparse
import json
import math
import struct
import sys
from pathlib import Path


# ---------------------------------------------------------------------------
# Minimal 3D math
# ---------------------------------------------------------------------------

def vec_add(a, b):
    return (a[0] + b[0], a[1] + b[1], a[2] + b[2])


def vec_sub(a, b):
    return (a[0] - b[0], a[1] - b[1], a[2] - b[2])


def vec_scale(a, s):
    return (a[0] * s, a[1] * s, a[2] * s)


def vec_dot(a, b):
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


def vec_cross(a, b):
    return (
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    )


def vec_len(v):
    return math.sqrt(vec_dot(v, v))


def vec_norm(v):
    l = vec_len(v)
    return (v[0] / l, v[1] / l, v[2] / l) if l > 1e-8 else (0.0, 0.0, 0.0)


def quat_mul(a, b):
    ax, ay, az, aw = a
    bx, by, bz, bw = b
    return (
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    )


def quat_conj(q):
    return (-q[0], -q[1], -q[2], q[3])


def quat_norm(q):
    l = math.sqrt(sum(c * c for c in q))
    return tuple(c / l for c in q) if l > 1e-12 else (0.0, 0.0, 0.0, 1.0)


def quat_rotate(q, v):
    r = quat_mul(quat_mul(q, (v[0], v[1], v[2], 0.0)), quat_conj(q))
    return (r[0], r[1], r[2])


def quat_from_two_vectors(u, v):
    u, v = vec_norm(u), vec_norm(v)
    if vec_len(u) < 1e-6 or vec_len(v) < 1e-6:
        return (0.0, 0.0, 0.0, 1.0)
    d = max(-1.0, min(1.0, vec_dot(u, v)))
    if d > 0.999999:
        return (0.0, 0.0, 0.0, 1.0)
    if d < -0.999999:
        axis = vec_cross((1.0, 0.0, 0.0), u)
        if vec_len(axis) < 1e-6:
            axis = vec_cross((0.0, 1.0, 0.0), u)
        axis = vec_norm(axis)
        return (axis[0], axis[1], axis[2], 0.0)
    c = vec_cross(u, v)
    return quat_norm((c[0], c[1], c[2], 1.0 + d))


def euler_xyz_deg_to_quat(deg):
    rx, ry, rz = (math.radians(deg[0]), math.radians(deg[1]), math.radians(deg[2]))
    qx = (math.sin(rx * 0.5), 0.0, 0.0, math.cos(rx * 0.5))
    qy = (0.0, math.sin(ry * 0.5), 0.0, math.cos(ry * 0.5))
    qz = (0.0, 0.0, math.sin(rz * 0.5), math.cos(rz * 0.5))
    return quat_norm(quat_mul(quat_mul(qx, qy), qz))


def quat_to_mat3(q):
    x, y, z, w = quat_norm(q)
    xx, yy, zz = x * x, y * y, z * z
    xy, xz, yz = x * y, x * z, y * z
    wx, wy, wz = w * x, w * y, w * z
    return [
        [1 - 2 * (yy + zz), 2 * (xy - wz), 2 * (xz + wy)],
        [2 * (xy + wz), 1 - 2 * (xx + zz), 2 * (yz - wx)],
        [2 * (xz - wy), 2 * (yz + wx), 1 - 2 * (xx + yy)],
    ]


def quat_to_euler_xyz_deg(q):
    m = quat_to_mat3(q)
    sy = max(-1.0, min(1.0, m[0][2]))
    ry = math.asin(sy)
    if abs(sy) < 0.99999:
        rx = math.atan2(-m[1][2], m[2][2])
        rz = math.atan2(-m[0][1], m[0][0])
    else:
        rx = math.atan2(m[2][1], m[1][1])
        rz = 0.0
    return [round(math.degrees(rx), 3), round(math.degrees(ry), 3), round(math.degrees(rz), 3)]


def mat4_identity():
    return [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]


def mat4_mul(a, b):
    out = [0.0] * 16
    for c in range(4):
        for r in range(4):
            out[c * 4 + r] = sum(a[k * 4 + r] * b[c * 4 + k] for k in range(4))
    return out


def mat4_from_trs(t, q, s):
    m = quat_to_mat3(q)
    return [
        m[0][0] * s[0], m[1][0] * s[0], m[2][0] * s[0], 0.0,
        m[0][1] * s[1], m[1][1] * s[1], m[2][1] * s[1], 0.0,
        m[0][2] * s[2], m[1][2] * s[2], m[2][2] * s[2], 0.0,
        t[0], t[1], t[2], 1.0,
    ]


def mat4_to_quat(m):
    sx = vec_len((m[0], m[1], m[2])) or 1.0
    sy = vec_len((m[4], m[5], m[6])) or 1.0
    sz = vec_len((m[8], m[9], m[10])) or 1.0
    r00, r10, r20 = m[0] / sx, m[1] / sx, m[2] / sx
    r01, r11, r21 = m[4] / sy, m[5] / sy, m[6] / sy
    r02, r12, r22 = m[8] / sz, m[9] / sz, m[10] / sz
    tr = r00 + r11 + r22
    if tr > 0:
        s = math.sqrt(tr + 1.0) * 2.0
        return quat_norm(((r21 - r12) / s, (r02 - r20) / s, (r10 - r01) / s, 0.25 * s))
    elif r00 > r11 and r00 > r22:
        s = math.sqrt(1.0 + r00 - r11 - r22) * 2.0
        return quat_norm((0.25 * s, (r01 + r10) / s, (r02 + r20) / s, (r21 - r12) / s))
    elif r11 > r22:
        s = math.sqrt(1.0 + r11 - r00 - r22) * 2.0
        return quat_norm(((r01 + r10) / s, 0.25 * s, (r12 + r21) / s, (r02 - r20) / s))
    else:
        s = math.sqrt(1.0 + r22 - r00 - r11) * 2.0
        return quat_norm(((r02 + r20) / s, (r12 + r21) / s, 0.25 * s, (r10 - r01) / s))


def mat4_inverse(m):
    aug = [[m[c * 4 + r] for c in range(4)] + [1.0 if r == i else 0.0 for i in range(4)] for r in range(4)]
    for col in range(4):
        piv = max(range(col, 4), key=lambda r: abs(aug[r][col]))
        aug[col], aug[piv] = aug[piv], aug[col]
        div = aug[col][col]
        if abs(div) < 1e-12:
            return mat4_identity()
        aug[col] = [v / div for v in aug[col]]
        for r in range(4):
            if r != col:
                f = aug[r][col]
                aug[r] = [aug[r][k] - f * aug[col][k] for k in range(8)]
    out = [0.0] * 16
    for r in range(4):
        for c in range(4):
            out[c * 4 + r] = aug[r][4 + c]
    return out


# ---------------------------------------------------------------------------
# Stage 1: RTMW3D 133-kpt 3D -> Canonical Humanoid Pose v1 (VRM 1.0)
# ---------------------------------------------------------------------------

# Standard VRM 1.0 T-pose bone directions (in subject space: +X left, +Y up, +Z forward)
VRM_TPOSE_DIRS = {
    "spine": (0.0, 1.0, 0.0),
    "chest": (0.0, 1.0, 0.0),
    "neck": (0.0, 1.0, 0.0),
    "head": (0.0, 1.0, 0.0),
    "leftUpperArm": (1.0, 0.0, 0.0),
    "leftLowerArm": (1.0, 0.0, 0.0),
    "rightUpperArm": (-1.0, 0.0, 0.0),
    "rightLowerArm": (-1.0, 0.0, 0.0),
    "leftUpperLeg": (0.0, -1.0, 0.0),
    "leftLowerLeg": (0.0, -1.0, 0.0),
    "rightUpperLeg": (0.0, -1.0, 0.0),
    "rightLowerLeg": (0.0, -1.0, 0.0),
}


def rtmw3d_to_canonical(person: dict, min_conf: float = 0.45) -> dict:
    """Convert one RTMW3D person (COCO-WholeBody-133 3D) to Canonical Humanoid Pose v1."""
    kpts = person["keypoints3d"]
    scores = person["scores"]

    # Estimate metre-per-pixel scale from shoulder width (5,6) or torso height
    l_sh_px, r_sh_px = kpts[5], kpts[6]
    l_hip_px, r_hip_px = kpts[11], kpts[12]
    pelvis_px = vec_scale(vec_add(l_hip_px[:3], r_hip_px[:3]), 0.5)
    sh_width_px = math.hypot(l_sh_px[0] - r_sh_px[0], l_sh_px[1] - r_sh_px[1])
    scale_xy = 0.38 / max(sh_width_px, 20.0)

    def pt(idx):
        p = kpts[idx]
        # rtmlib Wholebody3d: +X right in image, +Y down in image, +Z away from camera
        return (
            (p[0] - pelvis_px[0]) * scale_xy,
            -(p[1] - pelvis_px[1]) * scale_xy,
            -(p[2] - pelvis_px[2]) * 0.5,
        )

    def ok(*indices):
        return all(scores[i] >= min_conf for i in indices)

    # Torso & facing (use pt() so facing_deg and unyaw share the same depth scale)
    facing_deg = 0.0
    measured = set()
    torso = ok(5, 6, 11, 12) and vec_len(vec_sub(vec_add(pt(5), pt(6)), vec_add(pt(11), pt(12)))) > 1e-6
    torso = torso and math.hypot(pt(5)[0] - pt(6)[0], pt(5)[2] - pt(6)[2]) > 1e-6
    if torso:
        sh_vec = vec_sub(pt(5), pt(6))
        facing_deg = round(math.degrees(math.atan2(-sh_vec[2], sh_vec[0])), 2)

    # Rotate world points into subject-facing frame (-facing_deg around Y)
    unyaw = euler_xyz_deg_to_quat([0.0, -facing_deg, 0.0])

    def spt(idx):
        return quat_rotate(unyaw, pt(idx))

    bones = {}
    q_spine = (0.0, 0.0, 0.0, 1.0)
    hip_thr = max(min_conf, 0.65)
    if torso and scores[11] >= hip_thr and scores[12] >= hip_thr:
        pelvis_c = vec_scale(vec_add(spt(11), spt(12)), 0.5)
        sh_c = vec_scale(vec_add(spt(5), spt(6)), 0.5)
        torso_dir = vec_norm(vec_sub(sh_c, pelvis_c))
        q_spine = quat_from_two_vectors(VRM_TPOSE_DIRS["spine"], torso_dir)
        bones["spine"] = quat_to_euler_xyz_deg(q_spine)

    if ok(0, 3, 4):  # nose, left_ear, right_ear
        ear_mid = vec_scale(vec_add(spt(3), spt(4)), 0.5)
        head_fwd = vec_norm(vec_sub(spt(0), ear_mid))
        head_fwd_local = quat_rotate(quat_conj(q_spine), head_fwd)
        # Compute full-range yaw from XZ (+Y right-handed), and pitch from eyes-to-ears
        yaw_rad = math.atan2(head_fwd_local[0], head_fwd_local[2])
        if ok(1, 2):
            eye_mid = vec_scale(vec_add(spt(1), spt(2)), 0.5)
            eye_vec = vec_norm(vec_sub(eye_mid, ear_mid))
            pitch_rad = -math.asin(max(-0.5, min(0.5, eye_vec[1]))) * 0.5
        else:
            pitch_rad = -math.asin(max(-0.5, min(0.5, head_fwd_local[1]))) * 0.3
        bones["head"] = [round(math.degrees(pitch_rad), 3), round(math.degrees(yaw_rad), 3), 0.0]

    measured.update(bones)
    limb_specs = [
        ("leftUpperArm", "leftLowerArm", 5, 7, 9, True),
        ("rightUpperArm", "rightLowerArm", 6, 8, 10, True),
        ("leftUpperLeg", "leftLowerLeg", 11, 13, 15, False),
        ("rightUpperLeg", "rightLowerLeg", 12, 14, 16, False),
    ]
    for upper_name, lower_name, i0, i1, i2, is_arm in limb_specs:
        if ok(i0, i1):
            d_upper = vec_norm(vec_sub(spt(i1), spt(i0)))
            if is_arm:
                d_upper = quat_rotate(quat_conj(q_spine), d_upper)
            q_upper = quat_from_two_vectors(VRM_TPOSE_DIRS[upper_name], d_upper)
            bones[upper_name] = quat_to_euler_xyz_deg(q_upper)
            if vec_len(d_upper) > 0:
                measured.add(upper_name)
            if ok(i2):
                d_lower = vec_norm(vec_sub(spt(i2), spt(i1)))
                if is_arm:
                    d_lower = quat_rotate(quat_conj(q_spine), d_lower)
                # Local rotation of lower limb relative to upper limb
                d_lower_local = quat_rotate(quat_conj(q_upper), d_lower)
                q_lower = quat_from_two_vectors(VRM_TPOSE_DIRS[lower_name], d_lower_local)
                bones[lower_name] = quat_to_euler_xyz_deg(q_lower)
                if upper_name in measured and vec_len(d_lower) > 0:
                    measured.add(lower_name)
        elif is_arm:
            # Neutral standing fallback for occluded arms (hang naturally at sides)
            bones[upper_name] = [0.0, 0.0, -78.0] if upper_name == "leftUpperArm" else [0.0, 0.0, 78.0]
            bones[lower_name] = [0.0, 0.0, 0.0]

    return {
        "version": 1,
        "standard": "vrm-1.0-humanoid",
        "units": "deg",
        "eulerOrder": "XYZ",
        "facingDeg": facing_deg,
        "bones": bones,
        "source": {
            "extractor": "rtmw3d",
            "facingMeasured": torso,
            "measuredBones": sorted(measured) if torso else [],
            "layout": "coco-wholebody-133",
            "personIndex": person.get("personIndex", 0),
            "bodyConf": person.get("bodyConf", 0.0),
        },
    }


# ---------------------------------------------------------------------------
# Stage 2: Canonical Humanoid Pose v1 -> Ragatta NamedPose boneOverrides
# ---------------------------------------------------------------------------

VRM_TO_RAGATTA = {
    "hips": "pelvis",
    "spine": "spine",
    "chest": "chest",
    "neck": "neck",
    "head": "head",
    "leftUpperArm": "upper_arm.L",
    "leftLowerArm": "forearm.L",
    "leftHand": "hand.L",
    "rightUpperArm": "upper_arm.R",
    "rightLowerArm": "forearm.R",
    "rightHand": "hand.R",
    "leftUpperLeg": "thigh.L",
    "leftLowerLeg": "shin.L",
    "leftFoot": "foot.L",
    "rightUpperLeg": "thigh.R",
    "rightLowerLeg": "shin.R",
    "rightFoot": "foot.R",
}

VRM_HIERARCHY = [
    ("spine", None),
    ("chest", "spine"),
    ("neck", "chest"),
    ("head", "neck"),
    ("leftUpperArm", "chest"),
    ("leftLowerArm", "leftUpperArm"),
    ("rightUpperArm", "chest"),
    ("rightLowerArm", "rightUpperArm"),
    ("leftUpperLeg", None),
    ("leftLowerLeg", "leftUpperLeg"),
    ("rightUpperLeg", None),
    ("rightLowerLeg", "rightUpperLeg"),
]


def load_glb_skeleton(glb_path: Path, reset_to_bind_pose: bool = True):
    if glb_path.suffix.lower() == ".gltf":
        gltf = json.loads(glb_path.read_text())
        bin_data = (glb_path.parent / gltf["buffers"][0]["uri"]).read_bytes()
    else:
        with open(glb_path, "rb") as f:
            magic, _ver, _length = struct.unpack("<III", f.read(12))
            assert magic == 0x46546C67, f"Not a GLB: {glb_path}"
            jlen, jtype = struct.unpack("<II", f.read(8))
            assert jtype == 0x4E4F534A
            gltf = json.loads(f.read(jlen).decode("utf-8"))
            blen, btype = struct.unpack("<II", f.read(8))
            assert btype == 0x004E4942
            bin_data = f.read(blen)

    nodes = gltf["nodes"]
    parents = {c: idx for idx, n in enumerate(nodes) for c in n.get("children", [])}

    def node_local_mat(idx):
        n = nodes[idx]
        if "matrix" in n:
            return list(n["matrix"])
        return mat4_from_trs(
            n.get("translation", [0.0, 0.0, 0.0]),
            n.get("rotation", [0.0, 0.0, 0.0, 1.0]),
            n.get("scale", [1.0, 1.0, 1.0]),
        )

    skin = gltf["skins"][0]
    joints = skin["joints"]
    joint_set = set(joints)

    def raw_global(idx):
        m = node_local_mat(idx)
        while idx in parents:
            idx = parents[idx]
            m = mat4_mul(node_local_mat(idx), m)
        return m

    def root_of(j):
        cur, top = j, j
        while cur in parents:
            cur = parents[cur]
            if cur in joint_set:
                top = cur
        return top

    use_ibm = reset_to_bind_pose and "inverseBindMatrices" in skin
    bind_globals = {}
    if use_ibm:
        acc = gltf["accessors"][skin["inverseBindMatrices"]]
        bv = gltf["bufferViews"][acc["bufferView"]]
        offset = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
        ibms = [list(struct.unpack_from("<16f", bin_data, offset + i * 64)) for i in range(len(joints))]
        for j, ibm in zip(joints, ibms):
            root = root_of(j)
            frame = raw_global(parents[root]) if root in parents else mat4_identity()
            bind_globals[j] = mat4_mul(frame, mat4_inverse(ibm))
    else:
        for j in joints:
            bind_globals[j] = raw_global(j)

    def resolved_global(idx):
        if idx in bind_globals:
            return bind_globals[idx]
        m = node_local_mat(idx)
        return mat4_mul(resolved_global(parents[idx]), m) if idx in parents else m

    bind_locals = {}
    for j in joints:
        if use_ibm:
            p_glob = resolved_global(parents[j]) if j in parents else mat4_identity()
            bind_locals[j] = mat4_mul(mat4_inverse(p_glob), bind_globals[j])
        else:
            bind_locals[j] = node_local_mat(j)

    name_to_idx = {n.get("name"): i for i, n in enumerate(nodes) if n.get("name")}
    return {
        "nodes": nodes,
        "parents": parents,
        "joints": joints,
        "name_to_idx": name_to_idx,
        "bind_globals": bind_globals,
        "bind_locals": bind_locals,
        "node_local_mat": node_local_mat,
        "resolved_global": resolved_global,
    }


def parse_bone_target(entry):
    if isinstance(entry, str):
        return entry, [0, 1, 2], [1.0, 1.0, 1.0]
    return entry["node"], entry.get("axes", [0, 1, 2]), entry.get("sign", [1.0, 1.0, 1.0])


def invert_bone_target(node_deg, axes, sign):
    canonical = [0.0, 0.0, 0.0]
    for i in range(3):
        canonical[axes[i]] = node_deg[i] * sign[i]
    return [round(c, 3) for c in canonical]


def apply_bone_target(canonical_deg, axes, sign):
    return [canonical_deg[axes[i]] * sign[i] for i in range(3)]


def rig_tpose_offset(skel, j_idx, vrm_bone):
    """Rotation that aligns the rig's bind-pose bone direction to the VRM T-pose direction."""
    if vrm_bone == "head" or vrm_bone not in VRM_TPOSE_DIRS:
        return (0.0, 0.0, 0.0, 1.0)
    kids = [c for c in skel["nodes"][j_idx].get("children", []) if c in skel["bind_globals"]]
    if not kids:
        return (0.0, 0.0, 0.0, 1.0)
    c_idx = kids[0]
    jp = (skel["bind_globals"][j_idx][12], skel["bind_globals"][j_idx][13], skel["bind_globals"][j_idx][14])
    cp = (skel["bind_globals"][c_idx][12], skel["bind_globals"][c_idx][13], skel["bind_globals"][c_idx][14])
    bind_dir_world = vec_norm(vec_sub(cp, jp))
    return quat_from_two_vectors(bind_dir_world, VRM_TPOSE_DIRS[vrm_bone])


def validate_canonical(pose):
    """Raises ValueError unless `pose` is Canonical Humanoid Pose v1 (docs/spikes/013-pose.md)."""
    if not isinstance(pose, dict):
        raise ValueError("canonical pose must be an object")
    expect = {"version": 1, "standard": "vrm-1.0-humanoid", "units": "deg", "eulerOrder": "XYZ"}
    for key, want in expect.items():
        if pose.get(key) != want:
            raise ValueError(f"canonical pose: `{key}` must be {want!r}, got {pose.get(key)!r}")
    if "facingDeg" in pose and not (isinstance(pose["facingDeg"], (int, float)) and math.isfinite(pose["facingDeg"])):
        raise ValueError("canonical pose: facingDeg must be a finite number")
    bones = pose.get("bones")
    if not isinstance(bones, dict):
        raise ValueError("canonical pose: `bones` must be an object")
    for name, rot in bones.items():
        if name not in VRM_TO_RAGATTA:
            raise ValueError(f"canonical pose: unknown VRM bone `{name}`")
        if not (isinstance(rot, list) and len(rot) == 3 and all(isinstance(v, (int, float)) and math.isfinite(v) for v in rot)):
            raise ValueError(f"canonical pose: bone `{name}` needs three finite degrees")
    return pose


def asset_bone_map(asset):
    nodes = {k: v["nodeName"] for k, v in asset.get("rigProfile", {}).get("bones", {}).items()}
    nodes.update(asset.get("boneMap", {}))
    nodes.update(asset.get("legacyMap", {}))
    return nodes


def missing_bones(skel, bone_map, canonical_pose):
    """Canonical joints the rig cannot drive: no `boneMap` entry, or a mapped node the glTF does not have."""
    out = []
    for vrm_bone in canonical_pose["bones"]:
        rag_bone = VRM_TO_RAGATTA[vrm_bone]
        entry = bone_map.get(rag_bone)
        if entry is None:
            out.append({"bone": vrm_bone, "ragattaBone": rag_bone, "reason": "missingBone"})
        elif parse_bone_target(entry)[0] not in skel["name_to_idx"]:
            out.append({"bone": vrm_bone, "ragattaBone": rag_bone, "node": parse_bone_target(entry)[0], "reason": "missingNode"})
    return out


def canonical_to_named_pose(skel, bone_map, canonical_pose):
    """Retarget VRM 1.0 Canonical Humanoid Pose v1 onto a calibrated glTF rig."""
    bones_deg = canonical_pose["bones"]

    # Compute target world rotation for each VRM bone by accumulating VRM hierarchy
    vrm_world_rots = {}
    for vrm_bone, vrm_parent in VRM_HIERARCHY:
        p_rot = vrm_world_rots.get(vrm_parent, (0.0, 0.0, 0.0, 1.0)) if vrm_parent else (0.0, 0.0, 0.0, 1.0)
        local_rot = euler_xyz_deg_to_quat(bones_deg.get(vrm_bone, [0.0, 0.0, 0.0]))
        vrm_world_rots[vrm_bone] = quat_norm(quat_mul(p_rot, local_rot))

    cur_locals = dict(skel["bind_locals"])
    overrides = {}

    def current_global(idx):
        m = cur_locals[idx] if idx in cur_locals else skel["node_local_mat"](idx)
        p = skel["parents"].get(idx)
        return mat4_mul(current_global(p), m) if p is not None else m

    for vrm_bone, _ in VRM_HIERARCHY:
        if vrm_bone not in bones_deg:
            continue
        rag_bone = VRM_TO_RAGATTA.get(vrm_bone)
        if not rag_bone or rag_bone not in bone_map:
            continue
        node_name, axes, sign = parse_bone_target(bone_map[rag_bone])
        if node_name not in skel["name_to_idx"]:
            continue
        j_idx = skel["name_to_idx"][node_name]

        vrm_world_q = vrm_world_rots[vrm_bone]
        q_tpose_from_bind = rig_tpose_offset(skel, j_idx, vrm_bone)
        bind_world_q = mat4_to_quat(skel["bind_globals"][j_idx])
        desired_world_q = quat_norm(quat_mul(vrm_world_q, quat_mul(q_tpose_from_bind, bind_world_q)))

        p_idx = skel["parents"].get(j_idx)
        p_mat = current_global(p_idx) if p_idx is not None else mat4_identity()
        parent_world_q = mat4_to_quat(p_mat)

        desired_local_q = quat_norm(quat_mul(quat_conj(parent_world_q), desired_world_q))
        base_local_q = mat4_to_quat(skel["bind_locals"][j_idx])
        delta_local_q = quat_norm(quat_mul(quat_conj(base_local_q), desired_local_q))

        node_deg = quat_to_euler_xyz_deg(delta_local_q)
        overrides[rag_bone] = invert_bone_target(node_deg, axes, sign)

        new_local_rot = quat_mul(base_local_q, euler_xyz_deg_to_quat(node_deg))
        bl = skel["bind_locals"][j_idx]
        cur_locals[j_idx] = mat4_from_trs((bl[12], bl[13], bl[14]), new_local_rot, (1.0, 1.0, 1.0))

    return overrides


def verify_rig(glb_path: Path, bone_map: dict, canonical_pose: dict, reset_to_bind_pose: bool = True):
    skel = load_glb_skeleton(glb_path, reset_to_bind_pose=reset_to_bind_pose)
    overrides = canonical_to_named_pose(skel, bone_map, canonical_pose)

    # Compute expected VRM world rotations
    vrm_world_rots = {}
    for vrm_bone, vrm_parent in VRM_HIERARCHY:
        p_rot = vrm_world_rots.get(vrm_parent, (0.0, 0.0, 0.0, 1.0)) if vrm_parent else (0.0, 0.0, 0.0, 1.0)
        local_rot = euler_xyz_deg_to_quat(canonical_pose["bones"].get(vrm_bone, [0.0, 0.0, 0.0]))
        vrm_world_rots[vrm_bone] = quat_norm(quat_mul(p_rot, local_rot))

    # Forward kinematics using exact Ragatta runtime rules and full hierarchy propagation
    cur_locals = dict(skel["bind_locals"])

    def current_global(idx):
        m = cur_locals[idx] if idx in cur_locals else skel["node_local_mat"](idx)
        p = skel["parents"].get(idx)
        return mat4_mul(current_global(p), m) if p is not None else m

    errors = []
    for vrm_bone, _ in VRM_HIERARCHY:
        rag_bone = VRM_TO_RAGATTA.get(vrm_bone)
        if not rag_bone or rag_bone not in overrides:
            continue
        node_name, axes, sign = parse_bone_target(bone_map[rag_bone])
        j_idx = skel["name_to_idx"][node_name]
        node_deg = apply_bone_target(overrides[rag_bone], axes, sign)
        bl = skel["bind_locals"][j_idx]
        new_local_rot = quat_mul(mat4_to_quat(bl), euler_xyz_deg_to_quat(node_deg))
        cur_locals[j_idx] = mat4_from_trs((bl[12], bl[13], bl[14]), new_local_rot, (1.0, 1.0, 1.0))

        actual_world_q = mat4_to_quat(current_global(j_idx))
        q_tpose_from_bind = rig_tpose_offset(skel, j_idx, vrm_bone)
        expected_world_q = quat_norm(quat_mul(vrm_world_rots[vrm_bone], quat_mul(q_tpose_from_bind, mat4_to_quat(skel["bind_globals"][j_idx]))))
        dot = abs(sum(a * b for a, b in zip(actual_world_q, expected_world_q)))
        err_deg = math.degrees(2.0 * math.acos(min(1.0, dot)))
        errors.append((rag_bone, err_deg))

    return overrides, errors


def pick_foreground(doc, idx_str="auto"):
    """`idx_str` as an index, or `auto`: the largest, most confident person (shoulder width x confidence)."""
    if idx_str != "auto":
        return doc["people"][int(idx_str)]

    def score_p(p):
        k = p["keypoints2d"]
        sw = math.hypot(k[5][0] - k[6][0], k[5][1] - k[6][1])
        return (p.get("bodyConf", 0.0) + p.get("faceConf", 0.0)) * max(1.0, sw)

    return max(doc["people"], key=score_p)


COCO_LR = [(1, 2), (3, 4), (5, 6), (7, 8), (9, 10), (11, 12), (13, 14), (15, 16)]


def swap_lr(person):
    """The same detection with left and right body labels exchanged."""
    p = dict(person)
    for key in ("keypoints2d", "keypoints3d", "scores"):
        v = list(person[key])
        for a, b in COCO_LR:
            v[a], v[b] = v[b], v[a]
        p[key] = v
    return p


def has_limb_coverage(bones):
    """A single visible limb or just the torso is insufficient for a whole-body comparison."""
    return sum(name.endswith(("UpperArm", "UpperLeg")) for name in bones) >= 2


def pose_diff(ref_doc, ref_i, rag_doc, rag_i, allow_swap=False):
    """17-joint COCO comparison of a reference and a render (RTMW3D docs): canonical bone deltas, PCK@0.15th, sw/th.

    allow_swap: also score the render with left/right labels exchanged and keep the closer match (`renderLabelsSwapped`).
    RTMW3D cannot tell front from back on a faceless figure (the test rigs), which flips facing by 180 deg and mirrors limbs.
    """
    if not ref_doc.get("people") or not rag_doc.get("people"):
        return {"refPerson": None, "ragPerson": None, "measuredJoints": 0, "facingDeltaDeg": None,
                "boneDeltas": {}, "jointOffsetsTh": {}, "renderLabelsSwapped": False, "pck015Th": None,
                "meanDistTh": None, "swToThRef": None, "swToThRag": None, "viewport": None, "coverageComplete": False}
    ref_p = pick_foreground(ref_doc, ref_i)
    rag_p = pick_foreground(rag_doc, rag_i)
    out = _diff_people(ref_doc, ref_p, rag_doc, rag_p)
    if allow_swap:
        swapped = _diff_people(ref_doc, ref_p, rag_doc, swap_lr(rag_p))
        better = swapped["meanDistTh"] is not None and (out["meanDistTh"] is None or swapped["meanDistTh"] < out["meanDistTh"])
        out = swapped if better else out
        out["renderLabelsSwapped"] = better
    return out


def _diff_people(ref_doc, ref_p, rag_doc, rag_p):
    ref_c = rtmw3d_to_canonical(ref_p)
    rag_c = rtmw3d_to_canonical(rag_p)

    bone_deltas = {}
    required = set(ref_c["source"]["measuredBones"])
    for b in sorted(required.intersection(rag_c["source"]["measuredBones"])):
        bone_deltas[b] = [round((a - c + 180) % 360 - 180, 2) for a, c in zip(ref_c["bones"][b], rag_c["bones"][b])]
    torso = ref_c["source"]["facingMeasured"] and rag_c["source"]["facingMeasured"]

    def norm2(p):
        k = p["keypoints2d"]
        cx = 0.5 * (k[5][0] + k[6][0])
        cy = 0.5 * (k[5][1] + k[6][1])
        hx = 0.5 * (k[11][0] + k[12][0])
        hy = 0.5 * (k[11][1] + k[12][1])
        th = max(1.0, math.hypot(cx - hx, cy - hy))
        sw = math.hypot(k[5][0] - k[6][0], k[5][1] - k[6][1])
        return {idx: ((k[idx][0] - cx) / th, (k[idx][1] - cy) / th) for idx in range(17)}, sw / th

    r2, r_sw_th = norm2(ref_p)
    g2, g_sw_th = norm2(rag_p)
    dists, offsets = [], {}
    for idx in range(17):
        thr = 0.35 if idx >= 13 else 0.45
        if ref_p["scores"][idx] >= thr and rag_p["scores"][idx] >= thr:
            dists.append(math.hypot(r2[idx][0] - g2[idx][0], r2[idx][1] - g2[idx][1]))
            offsets[idx] = [round(r2[idx][0] - g2[idx][0], 4), round(r2[idx][1] - g2[idx][1], 4)]
    mean_d = round(sum(dists) / len(dists), 4) if dists else None
    pck = round(sum(1 for d in dists if d <= 0.15) / len(dists) * 100.0, 1) if dists else None
    facing_delta = ((ref_c["facingDeg"] - rag_c["facingDeg"] + 180.0) % 360.0) - 180.0

    def vp_info(doc, p):
        w = max(1.0, float(doc.get("width", 960)))
        h = max(1.0, float(doc.get("height", 404)))
        k = p["keypoints2d"]
        cx = 0.5 * (k[5][0] + k[6][0])
        cy = 0.5 * (k[5][1] + k[6][1])
        hx = 0.5 * (k[11][0] + k[12][0])
        hy = 0.5 * (k[11][1] + k[12][1])
        th = max(1.0, math.hypot(cx - hx, cy - hy))
        top_y = min(k[i][1] for i in range(5))
        return cx / w, cy / h, th / h, top_y / h

    ru, rv, r_th_f, _ = vp_info(ref_doc, ref_p)
    gu, gv, g_th_f, g_top_f = vp_info(rag_doc, rag_p)

    out = {
        "refPerson": ref_p["personIndex"],
        "ragPerson": rag_p["personIndex"],
        "facingDeltaDeg": round(facing_delta, 2) if torso else None,
        "coverageComplete": torso and required.issubset(bone_deltas) and has_limb_coverage(required),
        "swToThRef": round(r_sw_th, 3),
        "swToThRag": round(g_sw_th, 3),
        "measuredJoints": len(dists),
        "meanDistTh": mean_d,
        "pck015Th": pck,
        "viewport": {
            "headClipped": g_top_f < 0.04,
            "headTopFracRag": round(g_top_f, 3),
            "scaleRatio": round(g_th_f / max(1e-4, r_th_f), 3),
            "screenCenterErr": round(math.hypot(ru - gu, rv - gv), 3),
        },
        "boneDeltas": bone_deltas,
        # Reference minus render, per confidently measured joint, in torso heights (each image normalised to its own torso).
        "jointOffsetsTh": offsets,
    }
    return out


def main():
    parser = argparse.ArgumentParser(description="S-013 two-stage pose retargeting")
    parser.add_argument("--from-rtmw3d", type=Path, help="Convert RTMW3D JSON to Canonical Humanoid Pose v1")
    parser.add_argument("--person", type=int, default=0, help="Person index in RTMW3D JSON")
    parser.add_argument("--min-conf", type=float, default=0.45, help="Minimum keypoint confidence for Stage 1")
    parser.add_argument("--pose", type=Path, help="Canonical Humanoid Pose v1 JSON for Stage 2")
    parser.add_argument("--library", type=Path, help="Library JSON path for --asset-id lookup")
    parser.add_argument("--asset-id", type=str, help="Asset ID in --library to retarget")
    parser.add_argument("--compare", nargs=4, metavar=("REF_JSON", "REF_IDX", "RAG_JSON", "RAG_IDX"), help="Compare 2D normalized keypoint distance")
    parser.add_argument("--diff", nargs=4, metavar=("REF_JSON", "REF_IDX", "RAG_JSON", "RAG_IDX"), help="Compute canonical pose angular diff + 2D metrics as JSON")
    parser.add_argument("--verify", action="store_true", help="Verify < 1.0 deg error on target rigs")
    args = parser.parse_args()

    root = Path(__file__).resolve().parents[2]

    if args.diff:
        ref_j, ref_i, rag_j, rag_i = args.diff
        out = pose_diff(json.loads(Path(ref_j).read_text()), ref_i, json.loads(Path(rag_j).read_text()), rag_i)
        print(json.dumps(out, indent=2))
        return

    if args.compare:
        ref_j, ref_i, rag_j, rag_i = args.compare
        ref_doc = json.loads(Path(ref_j).read_text())
        rag_doc = json.loads(Path(rag_j).read_text())
        if not ref_doc.get("people") or not rag_doc.get("people"):
            print("No person detected in one or both images. PCK and angular residuals unavailable.")
            return
        ref_p = pick_foreground(ref_doc, ref_i)
        if rag_i == "auto":
            w_img = rag_doc.get("width", 960)
            cands = [p for p in rag_doc["people"] if p["keypoints2d"][0][0] > 0.35 * w_img]
            rag_p = max(cands or rag_doc["people"], key=lambda p: p.get("bodyConf", 0.0) + p.get("faceConf", 0.0))
            print(f"Auto-selected rag_person={rag_p['personIndex']} (body={rag_p['bodyConf']:.2f}, face={rag_p['faceConf']:.2f})")
        else:
            rag_p = rag_doc["people"][int(rag_i)]
        coco_body = [
            (0, "nose"), (1, "eye.L"), (2, "eye.R"), (3, "ear.L"), (4, "ear.R"),
            (5, "shoulder.L"), (6, "shoulder.R"), (7, "elbow.L"), (8, "elbow.R"),
            (9, "wrist.L"), (10, "wrist.R"), (11, "hip.L"), (12, "hip.R"),
            (13, "knee.L"), (14, "knee.R"), (15, "ankle.L"), (16, "ankle.R"),
        ]
        def norm2(p):
            k = p["keypoints2d"]
            cx = 0.5 * (k[5][0] + k[6][0])
            cy = 0.5 * (k[5][1] + k[6][1])
            hx = 0.5 * (k[11][0] + k[12][0])
            hy = 0.5 * (k[11][1] + k[12][1])
            th = max(1.0, math.hypot(cx - hx, cy - hy))
            sw = math.hypot(k[5][0] - k[6][0], k[5][1] - k[6][1])
            return {idx: ((k[idx][0] - cx) / th, (k[idx][1] - cy) / th) for idx, _ in coco_body}, sw / th
        r2, r_sw_th = norm2(ref_p)
        g2, g_sw_th = norm2(rag_p)
        print(f"Torso-foreshortening ratio (sw/th): ref={r_sw_th:.3f}  ragatta={g_sw_th:.3f}")
        print("%-12s %-18s %-18s %10s %8s %8s" % ("Joint", "Ref (x,y)", "Rag (x,y)", "Dist (th)", "RefConf", "RagConf"))
        dists = []
        for idx, name in coco_body:
            rx, ry = r2[idx]
            gx, gy = g2[idx]
            d = math.hypot(rx - gx, ry - gy)
            rc, gc = ref_p["scores"][idx], rag_p["scores"][idx]
            thr = 0.35 if idx >= 13 else 0.45
            if rc >= thr and gc >= thr:
                dists.append(d)
            print(f"{name:12s} ({rx:+.2f}, {ry:+.2f})     ({gx:+.2f}, {gy:+.2f})     {d:10.3f} {rc:8.2f} {gc:8.2f}")
        if dists:
            mean_d = sum(dists) / len(dists)
            pck = sum(1 for d in dists if d <= 0.15) / len(dists) * 100.0
            print(f"\nHigh-conf joints ({len(dists)}): mean dist = {mean_d:.3f} th | PCK@0.15th = {pck:.1f}%")
        else:
            print("\nHigh-conf joints (0): mean dist = N/A | PCK@0.15th = N/A")
        return

    if args.from_rtmw3d:
        data = json.loads(args.from_rtmw3d.read_text())
        if not 0 <= args.person < len(data.get("people", [])):
            parser.error("no detection for the requested person")
        canonical = rtmw3d_to_canonical(data["people"][args.person], min_conf=args.min_conf)
        print(json.dumps(canonical, indent=2))
        return

    pose_path = args.pose or (root / "docs/spikes/pose.example.json")
    canonical = validate_canonical(json.loads(pose_path.read_text()))

    if args.library and args.asset_id:
        lib = json.loads(args.library.read_text())
        asset = next(a for a in (lib["assets"] if isinstance(lib, dict) else lib) if a["id"] == args.asset_id)
        glb_path = (args.library.parent / asset["sourceUri"]).resolve()
        bone_map = asset_bone_map(asset)
        reset_to_bind = bool(asset.get("resetToBindPose", False))
        skel = load_glb_skeleton(glb_path, reset_to_bind_pose=reset_to_bind)
        overrides = canonical_to_named_pose(skel, bone_map, canonical)
        missing = missing_bones(skel, bone_map, canonical)
        if args.verify:
            _, errors = verify_rig(glb_path, bone_map, canonical, reset_to_bind_pose=reset_to_bind)
            max_err = max((e for _, e in errors), default=0.0)
            print(f"=== {args.asset_id} (resetToBindPose={reset_to_bind}, {len(overrides)} bones, max_err={max_err:.4f} deg) ===")
            if max_err > 1.0:
                sys.exit(1)
        print(json.dumps({"assetId": args.asset_id, "boneOverrides": overrides, "missing": missing}, indent=2))
        return

    rigs = [
        ("TEST-RIGGEDFIGURE", root / "assets/test/RiggedFigure.glb", root / "docs/spikes/figure.map.json"),
        ("TEST-CESIUMMAN", root / "assets/test/CesiumMan.glb", root / "docs/spikes/cesium.map.json"),
    ]

    if args.verify:
        max_err = 0.0
        for label, glb_path, map_path in rigs:
            bone_map = json.loads(map_path.read_text())["boneMap"]
            overrides, errors = verify_rig(glb_path, bone_map, canonical)
            print(f"=== {label} ({len(overrides)} bones) ===")
            for bone, err in errors:
                print(f"  {bone:12s}  err={err:.4f} deg  override={overrides[bone]}")
                max_err = max(max_err, err)
        print(f"Max angular error: {max_err:.4f} deg")
        if max_err > 1.0:
            sys.exit(1)
    else:
        for label, glb_path, map_path in rigs:
            skel = load_glb_skeleton(glb_path)
            bone_map = json.loads(map_path.read_text())["boneMap"]
            overrides = canonical_to_named_pose(skel, bone_map, canonical)
            print(json.dumps({"assetId": label, "boneOverrides": overrides}, indent=2))


if __name__ == "__main__":
    main()
