# Spike 002: Download a Sketchfab model from the terminal

Status: done · Tracker: S-003 · Date: 2026-11-29

Written for: you, to see what the terminal tool does and what you need to supply.

## Scope

This spike was first written as an OAuth app integration. That was the wrong scope. The goal is a command-line tool that downloads one model you choose. There is no app, no plugin, no OAuth flow, and no endorsement of Sketchfab beyond downloading and crediting its models.

## What it does

`tools/sketchfab/sketchfab_dl.py`, stdlib only:

```bash
export SKETCHFAB_API_TOKEN=...   # or save it to ~/.config/ragatta/sketchfab_token (chmod 600)

tools/sketchfab/sketchfab_dl.py --dry-run https://sketchfab.com/3d-models/classroom-d4553cc2008242849214e4cbf8ad8551
tools/sketchfab/sketchfab_dl.py 35762c5a787e40c8b1daae410c1429de --out input/sketchfab
```

1. Reads the model's name, author, license and downloadability. `--dry-run` stops here and needs no token.
2. Refuses unless the license is `cc0` or `by` (CC Attribution). Pass `--allow-license by-sa` to widen the set. Non-commercial licenses are refused by default.
3. Requests a download link and streams the glTF ZIP straight to disk. The links expire after about 5 minutes.
4. Extracts the ZIP, refusing any path that escapes the target folder.
5. Writes `ATTRIBUTION.json` and `ATTRIBUTION.txt` next to the files: model name and URL, author (display name and username), license, a SHA-256 of the archive, and the download time. The text file includes the "provided by Sketchfab" line that Sketchfab's guidelines require.

Exit codes: `0` success, `1` error, `2` refused by license or downloadability, `3` auth problem.

## Auth: why a personal token, not OAuth

The Data API v3 OpenAPI spec defines a `Token` security scheme (an API key in the `Authorization` header). `GET /v3/models/{uid}/download` uses that scheme, so the header is `Authorization: Token <token>`. You create the token in your Sketchfab account settings. No app registration is needed.

Sketchfab's OAuth docs describe `Bearer` tokens for apps acting on a user's behalf. That's a different case and isn't needed here.

I verified the header against the spec, not against a live download. The download endpoint returns 401 without a token. I have no token in this environment, so I haven't seen a real download succeed.

## Verification

- **Unit tests:** 12 tests in `tools/sketchfab/test_sketchfab_dl.py` run against a local fake API. They cover the `Token` header, the 401 path, the dry run, license refusal, `--allow-license`, not-downloadable refusal, zip-slip refusal, the `--force` overwrite rule, and the attribution files. Run: `python3 -I -m unittest discover -s tools/sketchfab -p "test_*.py"`.
- **Live, no token:** a dry run against the real API returned the model's name, author and license. A real download with no token stopped with an auth error and exit code 3.
- **Live, refused license:** a non-commercial model was refused with exit code 2 before any download.

## Candidates for the library

Found with public search (no login). License read from each model's detail endpoint. Only `by` models are candidates.

| Need | Model (UID) | Author | License | Notes |
|---|---|---|---|---|
| Classroom | LowPoly Stylized Classroom (`35762c5a787e40c8b1daae410c1429de`) | Mumladze28 | CC-BY | ~122k faces. Strongest style fit. |
| Classroom | Classroom (`d4553cc2008242849214e4cbf8ad8551`) | titi_156 | CC-BY | ~73k faces. The live check used this one. |
| Character | Game Ready low poly character tactical (`342501b0c84843a3a418319c31ea26fa`) | 1799danly | CC-BY | ~23k faces, 1 animation. |
| Character | Rigged T-Pose Human Male w 50 Face Blendshapes (`cc7e4596bcd145208a6992c757854c07`) | mikealger | CC-BY | ~55k faces, no animations. |

Excluded by license: `by-nc` and `by-nc-nd` (non-commercial), `by-nc-sa`, and `free-st` (Sketchfab Standard, no redistribution).

## Risks

1. **Rig names.** Our poses use Rigify joint names (`upper_arm.R`, `thigh.L`). A Sketchfab rig may not use them. Check each download's joint names before reusing the pose tables (T-008).
2. **Rigging is not visible in search.** The API reports animation counts but not skins or joints, so a rig can only be confirmed after download.
3. **Attribution must reach outputs.** The tool writes the credit files. Wiring the attribution into `AssetDef` and `NOTICE` is still open (T-019).

## What you need to do

1. Create a personal API token in your Sketchfab account settings.
2. Export it as `SKETCHFAB_API_TOKEN`, or save it to `~/.config/ragatta/sketchfab_token` with `chmod 600`.
3. Choose which models to download. The table is a shortlist.

I'll run the downloads once the token is in place, if you want me to. Nothing has been downloaded yet.

## Changes from the first version

- Dropped: the OAuth app registration (T-018), the plugin crate (F-006), and the loopback sign-in.
- Kept: attribution, the license filter, and the candidate list.
