"""Tests for sketchfab_dl against a local fake Sketchfab API. Run: python3 -m unittest -v tools/sketchfab/test_sketchfab_dl.py"""

import argparse
import http.server
import io
import json
import os
import tempfile
import threading
import unittest
import zipfile
from pathlib import Path
from unittest import mock

import sys

sys.path.insert(0, str(Path(__file__).resolve().parent))
import sketchfab_dl as dl  # noqa: E402

UID = "d4553cc2008242849214e4cbf8ad8551"
GOOD = "good-token"


def make_zip(entries):
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w") as z:
        for name, data in entries.items():
            z.writestr(name, data)
    return buf.getvalue()


class FakeSketchfab(http.server.BaseHTTPRequestHandler):
    meta = {}
    archive = b""
    seen_auth = []
    seen_paths = []
    extra_models = {}   # uid -> detail dict, for search results other than UID
    search_hits = []    # list of {"uid", "name", "faceCount", "animationCount"}

    def log_message(self, *a):
        pass

    def _json(self, code, obj):
        body = json.dumps(obj).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        auth = self.headers.get("Authorization")
        FakeSketchfab.seen_auth.append(auth)
        FakeSketchfab.seen_paths.append(self.path)
        base = f"http://127.0.0.1:{self.server.server_address[1]}"
        if self.path.startswith("/v3/search"):
            return self._json(200, {"results": FakeSketchfab.search_hits, "next": None})
        if self.path == f"/v3/models/{UID}":
            return self._json(200, FakeSketchfab.meta)
        if self.path.startswith("/v3/models/") and self.path.count("/") == 3:
            uid = self.path.rsplit("/", 1)[1]
            if uid in FakeSketchfab.extra_models:
                return self._json(200, FakeSketchfab.extra_models[uid])
            return self._json(404, {"detail": "not found"})
        if self.path == f"/v3/models/{UID}/download":
            if auth != f"Token {GOOD}":
                return self._json(401, {"detail": "Invalid token."})
            return self._json(200, {"gltf": {"url": base + "/files/archive.zip", "size": len(FakeSketchfab.archive), "expires": 300}})
        if self.path == "/files/archive.zip":
            self.send_response(200)
            self.send_header("Content-Length", str(len(FakeSketchfab.archive)))
            self.end_headers()
            self.wfile.write(FakeSketchfab.archive)
            return
        self._json(404, {"detail": "not found"})


class Base(unittest.TestCase):
    def setUp(self):
        self.server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), FakeSketchfab)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()
        self.base = f"http://127.0.0.1:{self.server.server_address[1]}/v3"
        self.tmp = tempfile.TemporaryDirectory()
        self.out = Path(self.tmp.name) / "out"
        FakeSketchfab.seen_auth = []
        FakeSketchfab.seen_paths = []
        FakeSketchfab.extra_models = {}
        FakeSketchfab.search_hits = []
        FakeSketchfab.archive = make_zip({"scene.gltf": "{}", "scene.bin": "bin", "textures/base.jpeg": "img"})
        FakeSketchfab.meta = {
            "name": "Classroom",
            "uid": UID,
            "slug": "classroom",
            "viewerUrl": f"https://sketchfab.com/3d-models/classroom-{UID}",
            "isDownloadable": True,
            "license": {"slug": "by", "label": "CC Attribution"},
            "user": {"username": "titi_156", "displayName": "Titi", "profileUrl": "https://sketchfab.com/titi_156"},
        }

    def tearDown(self):
        self.server.shutdown()
        self.server.server_close()
        self.tmp.cleanup()

    def args(self, **kw):
        base = dict(model=UID, out=str(self.out), dry_run=False, force=False, allow_license=None)
        base.update(kw)
        return argparse.Namespace(**base)

    def run_tool(self, token, **kw):
        return dl.run(self.args(**kw), base=self.base, token_override=token)


class Search(Base):
    def add(self, uid, name, slug, anims=0, faces=1000, downloadable=True):
        FakeSketchfab.search_hits.append({"uid": uid, "name": name, "faceCount": faces, "animationCount": anims})
        FakeSketchfab.extra_models[uid] = {
            "name": name, "uid": uid, "viewerUrl": f"https://sketchfab.com/3d-models/{uid}",
            "isDownloadable": downloadable, "animationCount": anims, "faceCount": faces,
            "license": {"slug": slug, "label": slug}, "user": {"username": "someone"},
        }

    def capture(self, query, **kw):
        base = dict(query=query, license="by,cc0", animated=False, max_faces=None, count=12)
        base.update(kw)
        out = io.StringIO()
        with mock.patch("sys.stdout", out):
            rc = dl.search(argparse.Namespace(**base), base=self.base, token_override=None)
        return rc, out.getvalue()

    def test_keeps_only_allowed_licenses(self):
        self.add("a" * 32, "Keep CC-BY", "by")
        self.add("b" * 32, "Keep CC0", "cc0")
        self.add("c" * 32, "Drop NC", "by-nc")
        rc, text = self.capture("rigged")
        self.assertEqual(rc, dl.EXIT_OK)
        self.assertIn("Keep CC-BY", text)
        self.assertIn("Keep CC0", text)
        self.assertNotIn("Drop NC", text)
        self.assertIn("2 of 3 results", text)

    def test_drops_models_that_are_not_downloadable(self):
        self.add("d" * 32, "Locked", "by", downloadable=False)
        _, text = self.capture("x")
        self.assertNotIn("Locked", text)

    def test_filters_are_sent_to_the_api(self):
        self.capture("rigged human", animated=True, max_faces=30000)
        search_paths = [p for p in FakeSketchfab.seen_paths if p.startswith("/v3/search")]
        self.assertEqual(len(search_paths), 1)
        self.assertIn("animated=true", search_paths[0])
        self.assertIn("max_face_count=30000", search_paths[0])
        self.assertIn("downloadable=true", search_paths[0])

    def test_license_flag_widens_the_filter(self):
        self.add("e" * 32, "Share-alike model", "by-sa")
        _, narrow = self.capture("x")
        self.assertNotIn("Share-alike model", narrow)
        _, wide = self.capture("x", license="by,cc0,by-sa")
        self.assertIn("Share-alike model", wide)


class EnvFile(unittest.TestCase):
    def test_reads_key_from_dotenv_style_file(self):
        with tempfile.TemporaryDirectory() as d:
            f = Path(d) / ".env"
            f.write_text("# comment\nOTHER=1\nSKETCHFAB_API_TOKEN='abc123'\n")
            self.assertEqual(dl.read_env_file(f, "SKETCHFAB_API_TOKEN"), "abc123")
            self.assertIsNone(dl.read_env_file(Path(d) / "missing", "SKETCHFAB_API_TOKEN"))

    def test_project_env_is_used_when_env_var_absent(self):
        with tempfile.TemporaryDirectory() as d:
            f = Path(d) / ".env"
            f.write_text("SKETCHFAB_API_TOKEN=from-dotenv\n")
            with mock.patch.dict(os.environ, {}, clear=True), mock.patch.object(dl, "PROJECT_ENV", f):
                self.assertEqual(dl.read_token(), "from-dotenv")


class ParseUid(unittest.TestCase):
    def test_accepts_url_and_bare_uid(self):
        self.assertEqual(dl.parse_uid(f"https://sketchfab.com/3d-models/classroom-{UID}/"), UID)
        self.assertEqual(dl.parse_uid(UID.upper()), UID)

    def test_rejects_text_without_uid(self):
        with self.assertRaises(dl.ToolError):
            dl.parse_uid("https://sketchfab.com/3d-models/classroom")


class Download(Base):
    def test_dry_run_needs_no_token_and_downloads_nothing(self):
        self.assertEqual(self.run_tool(None, dry_run=True), dl.EXIT_OK)
        self.assertFalse(self.out.exists())

    def test_download_without_token_is_an_auth_error(self):
        with self.assertRaises(dl.ToolError) as cm:
            self.run_tool(None)
        self.assertEqual(cm.exception.code, dl.EXIT_AUTH)

    def test_bad_token_is_rejected_by_api(self):
        with self.assertRaises(dl.ToolError) as cm:
            self.run_tool("wrong")
        self.assertEqual(cm.exception.code, dl.EXIT_AUTH)

    def test_good_token_sends_token_scheme_and_saves_with_attribution(self):
        self.assertEqual(self.run_tool(GOOD), dl.EXIT_OK)
        self.assertIn(f"Token {GOOD}", FakeSketchfab.seen_auth)
        folder = self.out / f"Classroom-{UID[:8]}"
        self.assertTrue((folder / "scene.gltf").exists())
        self.assertTrue((folder / "textures" / "base.jpeg").exists())
        record = json.loads((folder / "ATTRIBUTION.json").read_text())
        self.assertEqual(record["author"], "Titi")
        self.assertEqual(record["licenseSlug"], "by")
        self.assertEqual(len(record["archiveSha256"]), 64)
        self.assertIn("provided by Sketchfab", (folder / "ATTRIBUTION.txt").read_text())

    def test_existing_folder_needs_force(self):
        self.run_tool(GOOD)
        with self.assertRaises(dl.ToolError):
            self.run_tool(GOOD)
        self.assertEqual(self.run_tool(GOOD, force=True), dl.EXIT_OK)

    def test_non_commercial_license_is_refused_by_default(self):
        FakeSketchfab.meta["license"] = {"slug": "by-nc", "label": "CC Attribution-NonCommercial"}
        with self.assertRaises(dl.ToolError) as cm:
            self.run_tool(GOOD)
        self.assertEqual(cm.exception.code, dl.EXIT_REFUSED)
        self.assertFalse(self.out.exists())

    def test_allow_license_widens_the_set(self):
        FakeSketchfab.meta["license"] = {"slug": "by-sa", "label": "CC Attribution-ShareAlike"}
        with self.assertRaises(dl.ToolError):
            self.run_tool(GOOD)
        self.assertEqual(self.run_tool(GOOD, allow_license=["by-sa"]), dl.EXIT_OK)

    def test_not_downloadable_is_refused(self):
        FakeSketchfab.meta["isDownloadable"] = False
        with self.assertRaises(dl.ToolError) as cm:
            self.run_tool(GOOD)
        self.assertEqual(cm.exception.code, dl.EXIT_REFUSED)

    def test_zip_slip_is_refused(self):
        FakeSketchfab.archive = make_zip({"../escape.txt": "x"})
        with self.assertRaises(dl.ToolError) as cm:
            self.run_tool(GOOD)
        self.assertIn("unsafe path", str(cm.exception))
        self.assertFalse((self.out.parent / "escape.txt").exists())


class Token(unittest.TestCase):
    def test_env_wins_over_file(self):
        with mock.patch.dict(os.environ, {"SKETCHFAB_API_TOKEN": "from-env"}):
            self.assertEqual(dl.read_token(), "from-env")


if __name__ == "__main__":
    unittest.main()
