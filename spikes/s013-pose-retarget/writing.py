"""Optional action priors for a screen-left writer propping the right foot up.

These are authoring constraints, separate from the detector's 3D directions.
Coordinates are camera aligned (+Z toward camera), as in closed_loop.
"""
import numpy as np

from landmarks import unit


def residual(joints, projected, target):
    j = joints
    shoulder = (j[5] + j[6]) / 2
    hip = (j[11] + j[12]) / 2
    torso = np.linalg.norm(shoulder - hip)
    # Keep the wrists together at the pad, with the pen hand above the support.
    gap = projected[9] - projected[10]
    errors = list(4 * (gap - (target[9] - target[10])))
    for idx in (9, 10, 14):
        errors.extend(2 * (projected[idx] - target[idx]))
    errors.append(2 * ((j[9][2] - j[10][2]) / torso - 0.12))
    pad = (j[9] + j[10]) / 2
    errors.append((pad[2] - hip[2]) / torso)
    # Stand upright with a slight forward lean over the thigh.
    errors.extend(2 * (unit(shoulder - hip) - [-0.08, 0.997, 0]))
    errors.append(2 * ((j[9][1] - j[14][1]) / torso - 0.18))
    # Near shoulder and elbow must be closer than the far side. Fit the amount
    # of turn from apparent shoulder width, without using the reversed Z labels.
    errors.append(min(0, (j[5][2] - j[6][2]) / torso - 0.45))
    for elbow, arm in [(7, 5), (8, 6)]:
        errors.append((j[elbow][2] - j[arm][2]) / torso)
    errors.extend(unit(j[13] - j[11]) - [0, -1, 0])
    errors.extend(unit(j[15] - j[13]) - [0, -1, 0])
    errors.extend(2 * (unit(j[14] - j[12]) - [-1, 0, 0]))
    errors.extend(unit(j[16] - j[14]) - [0.2, -0.98, 0])
    # Aim the head down at the working area. Allow the eyes to supply part
    # of the downward gaze and keep the ear line close to level.
    ears = (j[3] + j[4]) / 2
    forward = unit(j[0] - ears)
    look = unit(pad - ears)
    errors.extend(forward - unit(look + [-0.45, 0, 0]))
    errors.append(unit(j[3] - j[4])[1])
    return errors


def palm_basis(fingers, across):
    """Orthonormal frame from the wrist-to-knuckle and pinky-to-index directions."""
    normal = unit(np.cross(fingers, across))
    return np.column_stack((unit(fingers), np.cross(normal, unit(fingers)), normal))


def grip(skel, bones, world):
    """Turn the palms and curl the four long fingers on rigs with named knuckles."""
    import retarget as rt

    def bind(i):
        return np.array(skel["resolved_global"](i)).reshape(4, 4).T

    def angles(matrix):
        transform = np.eye(4)
        transform[:3, :3] = matrix
        return rt.quat_to_euler_xyz_deg(rt.mat4_to_quat(transform.T.flatten()))

    result = {}
    for side in ("L", "R"):
        key = "hand." + side
        if key not in bones:
            continue
        name, axes, signs = rt.parse_bone_target(bones[key])
        wrist = skel["name_to_idx"][name]
        children = skel["nodes"][wrist].get("children", [])
        fingers = []
        for n, label in enumerate(("index", "middle", "ring", "pinky"), 1):
            for i in children:
                child = skel["nodes"][i].get("name", "").lower()
                if label in child or child.endswith(f"finger{n}"):
                    fingers.append(i)
                    break
        if len(fingers) != 4:
            continue
        index, middle, _, pinky = [bind(i)[:3, 3] for i in fingers]
        across = index - pinky
        local = palm_basis(middle - bind(wrist)[:3, 3], across)
        target = (palm_basis([-1, 0.12, -0.2], [0, 0.25, 1]) if side == "L"
                  else palm_basis([-1, -0.15, 0.4], [0, 0.8, 0.45]))
        rotation = np.array(world[wrist]).reshape(4, 4).T[:3, :3]
        delta = np.linalg.inv(rotation) @ target @ local.T @ bind(wrist)[:3, :3]
        result[key] = rt.invert_bone_target(angles(delta), axes, signs)
        for finger in fingers:
            for curl in ([-6, 24, 20] if side == "L" else [30, 62, 38]):
                node = skel["nodes"][finger]
                axis = unit(bind(finger)[:3, :3].T @ across)
                half = np.radians(curl if side == "R" else -curl) / 2
                result[node["name"]] = rt.quat_to_euler_xyz_deg([*(axis * np.sin(half)), np.cos(half)])
                if len(node.get("children", [])) != 1:
                    break
                finger = node["children"][0]
    return result


def props(actor):
    """Static scale cues for a separate review still, excluded from the calibration."""
    left, right = [np.array(actor["landmarks"]["hand." + side]["world"]) for side in "LR"]

    def box(name, pos, rot, scale, color):
        return dict(id=name, assetId="WRITING-BOX", transform=dict(pos=pos.tolist(), rot=rot, scale=scale),
                    materialOverrides={"color": color})

    center = left + [-0.09, 0.035, -0.04]
    return {
        "pad": box("pad", center, [0, -0.25, -0.12], [0.16, 0.014, 0.11], "#f3efdc"),
        "pen": box("pen", center + [0, 0.014, 0], [0, 0, -0.15], [0.009, 0.15, 0.009], "#20405d"),
    }
