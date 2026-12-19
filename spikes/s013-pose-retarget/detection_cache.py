"""Content addressed extraction. Neither a reused iteration number nor a missing overlay is a cache hit."""

import hashlib
import json
from functools import lru_cache
from importlib.metadata import version
from pathlib import Path


def digest(path):
    with Path(path).open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


@lru_cache(maxsize=1)
def detector(mode):
    from rtmlib import Wholebody3d
    import extract_rtmw3d

    config = dict(mode=mode, backend="onnxruntime", device="cpu")
    model = Wholebody3d(**config)
    config.update(extractor=digest(extract_rtmw3d.__file__), detector=digest(model.det_model.onnx_model),
                  pose=digest(model.pose_model.onnx_model), versions={name: version(name) for name in
                  ("rtmlib", "onnxruntime", "numpy", "opencv-python-headless")})
    return model, config


def cached(image, out_dir, config, run):
    image = Path(image)
    key = hashlib.sha256(json.dumps([digest(image), config], sort_keys=True).encode()).hexdigest()
    folder = Path(out_dir) / key
    doc = folder / f"{image.stem}.rtmw3d.json"
    overlay = folder / f"{image.stem}.overlay.png"
    if doc.is_file() and overlay.is_file():
        try:
            return json.loads(doc.read_text()), overlay
        except json.JSONDecodeError:
            pass
    folder.mkdir(parents=True, exist_ok=True)
    overlay.unlink(missing_ok=True)
    run(image, folder)
    return json.loads(doc.read_text()), overlay


def extract(image, out_dir, mode="balanced"):
    import cv2
    from extract_rtmw3d import extract_image

    model, config = detector(mode)

    def run(path, folder):
        img = cv2.imread(str(path))
        if img is None:
            raise ValueError(f"unreadable image: {path}")
        extract_image(model, path, img, folder)

    return cached(image, out_dir, config, run)
