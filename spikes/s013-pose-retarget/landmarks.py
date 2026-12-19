"""T-068. Compare the camera-aligned studio rig with independently measured reference directions."""

import math

import numpy as np

import retarget

BODY = dict(enumerate("upper_arm.L upper_arm.R forearm.L forearm.R hand.L hand.R thigh.L thigh.R shin.L shin.R foot.L foot.R".split(), 5))
SEGMENTS = {
    "leftUpperArm": (5, 7), "rightUpperArm": (6, 8), "leftLowerArm": (7, 9), "rightLowerArm": (8, 10),
    "leftUpperLeg": (11, 13), "rightUpperLeg": (12, 14), "leftLowerLeg": (13, 15), "rightLowerLeg": (14, 16),
}


def unit(vector):
    length = np.linalg.norm(vector)
    return vector / length if length > 1e-7 else np.zeros(3)


def directions(points, bones):
    """The calibration camera looks along -Z. Measure facing in XZ and limbs in 3D, without Euler ambiguities."""
    shoulders = points[5] - points[6]
    torso = points[5] + points[6] - points[11] - points[12]
    result = {"facing": unit(shoulders * [1, 0, 1]), "torso": unit(torso)}
    for bone in bones:
        if bone in SEGMENTS:
            a, b = SEGMENTS[bone]
            result[bone] = unit(points[b] - points[a])
    return result


def reference_directions(person):
    source = retarget.rtmw3d_to_canonical(person)["source"]
    if not source["facingMeasured"]:
        return {}
    # Same pixel and normalized-depth conversion as the canonical extractor.
    k = np.asarray(person["keypoints3d"])
    scale = 0.38 / max(20.0, math.dist(k[5, :2], k[6, :2]))
    return directions(k[:, :3] * [scale, -scale, -0.5], source["measuredBones"])


def compare(actor, predicted, reference):
    """FK parity and target alignment are independent. A missing rendered joint cannot pass either gate."""
    observed = {i: np.array(item["world"]) for i, name in BODY.items() if (item := actor["landmarks"].get(name))}
    errors = {BODY[i]: math.dist(p, predicted[i]) for i, p in observed.items()}
    result = {"missing": [BODY[i] for i in BODY.keys() - observed.keys()], "worldErrorM": errors,
              "fkVerified": len(errors) == len(BODY) and max(errors.values()) < 0.001,
              "facingResidualDeg": None, "maxBoneResidualDeg": None, "anglesDeg": {}}
    if result["missing"] or not {"facing", "torso"}.issubset(reference) or not retarget.has_limb_coverage(reference):
        return result
    actual = directions(observed, reference)
    angles = {key: math.degrees(math.acos(np.clip(np.dot(target, actual[key]), -1, 1))) for key, target in reference.items()}
    result.update(anglesDeg=angles, facingResidualDeg=angles["facing"], maxBoneResidualDeg=max(v for k, v in angles.items() if k != "facing"))
    return result
