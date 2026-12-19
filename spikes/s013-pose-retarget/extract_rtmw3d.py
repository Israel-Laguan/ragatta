#!/usr/bin/env python3
"""S-013 spike: run rtmlib.Wholebody3d (RTMW3D) on reference images and dump 3D/2D keypoints + overlays."""

import argparse
import json
import sys
import time
from pathlib import Path

import cv2
from rtmlib import Wholebody3d, draw_skeleton


def region_mean(scores_row, start, end):
    vals = scores_row[start:end]
    return round(float(sum(vals) / len(vals)), 3) if len(vals) else 0.0


def extract_image(model, img_path, img, out_dir):
    t0 = time.perf_counter()
    keypoints, scores, keypoints_simcc, keypoints_2d = model(img)
    dt_ms = (time.perf_counter() - t0) * 1000.0

    n_people = len(keypoints)
    print(f"=== {img_path.name} ({img.shape[1]}x{img.shape[0]}) | {n_people} people | {dt_ms:.1f} ms ===")

    people = []
    for i in range(n_people):
        sc = scores[i]
        summary = {
            "personIndex": i,
            "bodyConf": region_mean(sc, 0, 17),
            "feetConf": region_mean(sc, 17, 23),
            "faceConf": region_mean(sc, 23, 91),
            "leftHandConf": region_mean(sc, 91, 112),
            "rightHandConf": region_mean(sc, 112, 133),
        }
        print(
            f"  person[{i}]: body={summary['bodyConf']:.2f} feet={summary['feetConf']:.2f} "
            f"face={summary['faceConf']:.2f} Lhand={summary['leftHandConf']:.2f} Rhand={summary['rightHandConf']:.2f}"
        )
        people.append(
            {
                **summary,
                "keypoints3d": keypoints[i].tolist(),
                "keypoints2d": keypoints_2d[i].tolist(),
                "scores": sc.tolist(),
            }
        )

    out_json = out_dir / f"{img_path.stem}.rtmw3d.json"
    out_json.write_text(
        json.dumps(
            {
                "image": img_path.name,
                "width": int(img.shape[1]),
                "height": int(img.shape[0]),
                "inferenceMs": round(dt_ms, 1),
                "people": people,
            },
            indent=2,
        )
    )

    vis = draw_skeleton(img.copy(), keypoints_2d, scores, kpt_thr=0.3) if people else img
    out_png = out_dir / f"{img_path.stem}.overlay.png"
    if not cv2.imwrite(str(out_png), vis):
        print(f"ERROR: failed to write {out_png}", file=sys.stderr)
        raise OSError(out_png)
    print(f"  wrote {out_json} and {out_png}")


def main():
    parser = argparse.ArgumentParser(description="Extract RTMW3D 133-keypoint 3D poses from images")
    parser.add_argument("images", nargs="+", type=Path, help="Input image path(s)")
    parser.add_argument("--out-dir", type=Path, required=True, help="Output directory for JSON and overlays")
    parser.add_argument("--mode", default="balanced", choices=["performance", "balanced", "lightweight"])
    args = parser.parse_args()

    seen_stems = {}
    for img_path in args.images:
        if img_path.stem in seen_stems:
            print(f"ERROR: duplicate image stem `{img_path.stem}` ({seen_stems[img_path.stem]} and {img_path})", file=sys.stderr)
            sys.exit(1)
        seen_stems[img_path.stem] = img_path

    args.out_dir.mkdir(parents=True, exist_ok=True)
    model = Wholebody3d(mode=args.mode, backend="onnxruntime", device="cpu")
    failed = False

    for img_path in args.images:
        img = cv2.imread(str(img_path))
        if img is None:
            print(f"ERROR: could not read {img_path}", file=sys.stderr)
            failed = True
            continue

        try:
            extract_image(model, img_path, img, args.out_dir)
        except OSError as exc:
            print(f"ERROR: failed to write extraction output for {img_path}: {exc}", file=sys.stderr)
            failed = True
            continue

    if failed:
        sys.exit(1)


if __name__ == "__main__":
    main()
