#!/usr/bin/env python3
"""Download one Sketchfab model from the terminal.

Uses a personal Sketchfab API token (not an app integration, no OAuth flow).
Create the token at https://sketchfab.com/settings/password, then either:
  export SKETCHFAB_API_TOKEN=...
or save it to ~/.config/ragatta/sketchfab_token (chmod 600).

The token is read from, in order: $SKETCHFAB_API_TOKEN, the project's .env file
(SKETCHFAB_API_TOKEN=...), then ~/.config/ragatta/sketchfab_token.

Examples:
  tools/sketchfab/sketchfab_dl.py search "rigged human" --animated --max-faces 30000
  tools/sketchfab/sketchfab_dl.py --dry-run https://sketchfab.com/3d-models/classroom-d4553cc2008242849214e4cbf8ad8551
  tools/sketchfab/sketchfab_dl.py 35762c5a787e40c8b1daae410c1429de --out input/sketchfab

Only models that are downloadable and carry an allowed license are fetched.
Default allowed licenses: cc0, by (CC Attribution). Pass --allow-license to widen.
Every download gets ATTRIBUTION.json and ATTRIBUTION.txt next to the files.
"""

import argparse
import datetime
import hashlib
import json
import os
import re
import stat
import sys
import tempfile
import urllib.error
import urllib.parse
import urllib.request
import zipfile
from pathlib import Path

API_BASE = os.environ.get("SKETCHFAB_API_BASE", "https://api.sketchfab.com/v3")
TOKEN_FILE = Path.home() / ".config" / "ragatta" / "sketchfab_token"
PROJECT_ENV = Path(__file__).resolve().parents[2] / ".env"
DEFAULT_LICENSES = {"cc0", "by"}
USER_AGENT = "ragatta-sketchfab-dl/0.1"
UID_RE = re.compile(r"([0-9a-f]{32})")

EXIT_OK, EXIT_ERROR, EXIT_REFUSED, EXIT_AUTH = 0, 1, 2, 3


class ToolError(Exception):
    def __init__(self, message, code=EXIT_ERROR):
        super().__init__(message)
        self.code = code


def parse_uid(text):
    """Accepts a bare 32-hex UID or any sketchfab.com URL that ends in one."""
    m = UID_RE.search(text.strip().rstrip("/").lower())
    if not m:
        raise ToolError(f"no model UID found in: {text}")
    return m.group(1)


def read_env_file(path, key):
    """Reads KEY=VALUE from a dotenv-style file. Quotes are stripped. Returns None if absent."""
    if not path.is_file():
        return None
    for line in path.read_text().splitlines():
        name, sep, value = line.partition("=")
        if sep and name.strip() == key:
            return value.strip().strip("'\"") or None
    return None


def read_token():
    token = os.environ.get("SKETCHFAB_API_TOKEN", "").strip()
    if token:
        return token
    token = read_env_file(PROJECT_ENV, "SKETCHFAB_API_TOKEN")
    if token:
        return token
    if TOKEN_FILE.exists():
        mode = stat.S_IMODE(TOKEN_FILE.stat().st_mode)
        if mode & 0o077:
            print(f"warning: {TOKEN_FILE} is readable by others; run chmod 600", file=sys.stderr)
        return TOKEN_FILE.read_text().strip()
    return None


def api_get(path, token, *, base=API_BASE):
    headers = {"User-Agent": USER_AGENT}
    if token:
        headers["Authorization"] = f"Token {token}"
    req = urllib.request.Request(base + path, headers=headers)
    try:
        with urllib.request.urlopen(req, timeout=60) as resp:
            return json.load(resp)
    except urllib.error.HTTPError as e:
        if e.code in (401, 403):
            raise ToolError(
                "Sketchfab rejected the request (401/403). Check SKETCHFAB_API_TOKEN in .env "
                "(or the environment), or ~/.config/ragatta/sketchfab_token.",
                EXIT_AUTH,
            )
        if e.code == 404:
            raise ToolError(f"model not found: {path}")
        raise ToolError(f"Sketchfab API error {e.code} for {path}")
    except urllib.error.URLError as e:
        raise ToolError(f"network error: {e.reason}")


def check_model(meta, allowed):
    """Returns the license slug, or raises ToolError with a refusal reason."""
    lic = meta.get("license") or {}
    slug = lic.get("slug")
    if not meta.get("isDownloadable"):
        raise ToolError("this model is not downloadable (the author disabled downloads)", EXIT_REFUSED)
    if slug not in allowed:
        raise ToolError(
            f"license '{lic.get('label') or slug}' is not in the allowed set {sorted(allowed)}; "
            "re-run with --allow-license if the project may use it",
            EXIT_REFUSED,
        )
    return slug


def safe_extract(zip_path, dest):
    """Extracts a ZIP while refusing absolute paths and '..' escapes."""
    dest = dest.resolve()
    with zipfile.ZipFile(zip_path) as z:
        for member in z.infolist():
            target = (dest / member.filename).resolve()
            if not str(target).startswith(str(dest) + os.sep) and target != dest:
                raise ToolError(f"unsafe path in archive: {member.filename}")
        z.extractall(dest)


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def fetch_archive(url, dest_path):
    """Streams the temporary glTF link to disk. Links expire in ~5 minutes, so no caching."""
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    try:
        with urllib.request.urlopen(req, timeout=300) as resp, open(dest_path, "wb") as out:
            total = int(resp.headers.get("Content-Length") or 0)
            done = 0
            while chunk := resp.read(1 << 20):
                out.write(chunk)
                done += len(chunk)
                if total:
                    print(f"\r  {done / 1e6:.1f} / {total / 1e6:.1f} MB", end="", file=sys.stderr)
            print(file=sys.stderr)
    except urllib.error.URLError as e:
        raise ToolError(f"download failed: {e}")


def write_attribution(dest, meta, uid, archive_sha):
    author = meta.get("user") or {}
    lic = meta.get("license") or {}
    record = {
        "source": "Sketchfab",
        "modelName": meta.get("name"),
        "modelUid": uid,
        "modelUrl": meta.get("viewerUrl"),
        "author": author.get("displayName") or author.get("username"),
        "authorUsername": author.get("username"),
        "authorProfile": author.get("profileUrl"),
        "license": lic.get("label"),
        "licenseSlug": lic.get("slug"),
        "archiveSha256": archive_sha,
        "downloadedAt": datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds"),
    }
    (dest / "ATTRIBUTION.json").write_text(json.dumps(record, indent=2, ensure_ascii=False) + "\n")
    (dest / "ATTRIBUTION.txt").write_text(
        f"{record['modelName']} by {record['author']}\n"
        f"License: {record['license']}\n"
        f"Model: {record['modelUrl']}\n"
        "Downloadable models are provided by Sketchfab (https://sketchfab.com).\n"
    )


def run(args, *, base=API_BASE, token_override=None):
    uid = parse_uid(args.model)
    token = token_override if token_override is not None else read_token()
    allowed = DEFAULT_LICENSES | set(args.allow_license or [])

    meta = api_get(f"/models/{uid}", token, base=base)
    lic = (meta.get("license") or {}).get("label") or "unknown"
    author = (meta.get("user") or {}).get("displayName") or (meta.get("user") or {}).get("username")
    print(f"model:   {meta.get('name')}  ({uid})")
    print(f"author:  {author}")
    print(f"license: {lic}")
    print(f"url:     {meta.get('viewerUrl')}")
    slug = check_model(meta, allowed)
    if args.dry_run:
        print("dry run: nothing downloaded")
        return EXIT_OK
    if not token:
        raise ToolError("no API token set; see the header of this script", EXIT_AUTH)

    dl = api_get(f"/models/{uid}/download", token, base=base)
    gltf = dl.get("gltf") or {}
    if not gltf.get("url"):
        raise ToolError("Sketchfab returned no glTF archive for this model")
    print(f"archive: {(gltf.get('size') or 0) / 1e6:.1f} MB")

    dest = Path(args.out) / f"{re.sub(r'[^a-zA-Z0-9_-]+', '-', meta.get('name') or 'model').strip('-')}-{uid[:8]}"
    if dest.exists() and not args.force:
        raise ToolError(f"{dest} already exists; pass --force to replace it")
    with tempfile.TemporaryDirectory() as tmp:
        archive = Path(tmp) / "archive.zip"
        fetch_archive(gltf["url"], archive)
        digest = sha256_file(archive)
        if dest.exists():
            for p in sorted(dest.rglob("*"), reverse=True):
                if p.is_file():
                    p.unlink()
                else:
                    p.rmdir()
            dest.rmdir()
        dest.mkdir(parents=True)
        safe_extract(archive, dest)
    write_attribution(dest, meta, uid, digest)
    print(f"saved:   {dest}")
    print(f"license: {lic} (attribution written to {dest}/ATTRIBUTION.txt)")
    return EXIT_OK


def search(args, *, base=API_BASE, token_override=None):
    """Lists downloadable models whose license is in --license. Fetches each model's detail for its license."""
    token = token_override if token_override is not None else read_token()
    params = {"type": "models", "q": args.query, "downloadable": "true", "count": str(args.count), "sort_by": "-likeCount"}
    if args.animated:
        params["animated"] = "true"
    if args.max_faces:
        params["max_face_count"] = str(args.max_faces)
    data = api_get("/search?" + urllib.parse.urlencode(params), token, base=base)
    allowed = {x.strip() for x in args.license.split(",") if x.strip()}
    rows = []
    for hit in data.get("results", []):
        meta = api_get(f"/models/{hit['uid']}", token, base=base)
        slug = (meta.get("license") or {}).get("slug")
        if slug not in allowed or not meta.get("isDownloadable"):
            continue
        author = (meta.get("user") or {}).get("username") or "?"
        rows.append((hit["uid"], meta.get("name") or "?", slug, meta.get("animationCount") or 0, meta.get("faceCount") or 0, author))
    print(f"{'UID':32}  {'NAME':40}  {'LICENSE':8}  ANIMS  FACES    AUTHOR")
    for uid, name, slug, anims, faces, author in rows:
        print(f"{uid}  {name[:40]:40}  {slug:8}  {anims:5}  {faces:7}  {author}")
    print(f"\n{len(rows)} of {len(data.get('results', []))} results match license {sorted(allowed)}.")
    print("Download one with: tools/sketchfab/sketchfab_dl.py <UID> --out input/sketchfab")
    return EXIT_OK


def main(argv=None):
    argv = sys.argv[1:] if argv is None else list(argv)
    if argv and argv[0] == "search":
        p = argparse.ArgumentParser(prog="sketchfab_dl.py search", description="Search downloadable Sketchfab models.")
        p.add_argument("query")
        p.add_argument("--license", default="by,cc0", help="comma-separated license slugs to keep (default: by,cc0)")
        p.add_argument("--animated", action="store_true", help="only models with animations")
        p.add_argument("--max-faces", type=int, help="upper bound on face count")
        p.add_argument("--count", type=int, default=12, help="how many search hits to inspect (default 12, max 24)")
        args = p.parse_args(argv[1:])
        args.count = min(max(args.count, 1), 24)
        try:
            return search(args)
        except ToolError as e:
            print(f"error: {e}", file=sys.stderr)
            return e.code

    p = argparse.ArgumentParser(description="Download a Sketchfab model with a personal API token.")
    p.add_argument("model", help="model URL or 32-character UID")
    p.add_argument("--out", default="input/sketchfab", help="parent directory (default: input/sketchfab)")
    p.add_argument("--dry-run", action="store_true", help="show metadata and license check, download nothing")
    p.add_argument("--force", action="store_true", help="replace an existing download folder")
    p.add_argument("--allow-license", action="append", metavar="SLUG",
                   help="also allow this license slug (e.g. by-sa). Repeatable. Non-commercial slugs are not recommended.")
    args = p.parse_args(argv)
    try:
        return run(args)
    except ToolError as e:
        print(f"error: {e}", file=sys.stderr)
        return e.code


if __name__ == "__main__":
    sys.exit(main())
