# Sketchfab search and download (terminal)

A small stdlib-only Python tool to search Sketchfab and download one model at a time, using your personal API token. It is not an app integration: no OAuth, no plugin.

## Setup (once)

1. Create a personal API token in your Sketchfab account settings.
2. Put it in the project's `.env` (already in `.gitignore`):

   ```
   SKETCHFAB_API_TOKEN=your-token-here
   ```

   The tool also reads `$SKETCHFAB_API_TOKEN` or `~/.config/ragatta/sketchfab_token`. Search and dry runs work without a token; downloads need one.

## Search

```bash
tools/sketchfab/sketchfab_dl.py search "classroom"
tools/sketchfab/sketchfab_dl.py search "rigged human" --animated --max-faces 30000
tools/sketchfab/sketchfab_dl.py search "rigged human" --license by,cc0,by-sa   # widen the license set
```

Results show only downloadable models whose license is in `--license` (default `by,cc0`, which means CC-BY and CC0; commercial use allowed with credit). `--count` sets how many hits to inspect (max 24).

## Download

```bash
tools/sketchfab/sketchfab_dl.py --dry-run <UID or URL>        # metadata and license check only
tools/sketchfab/sketchfab_dl.py <UID or URL> --out input/sketchfab
```

Each download goes to `<out>/<Name>-<uid8>/` with `ATTRIBUTION.txt` and `ATTRIBUTION.json` (author, username, license, model URL, archive SHA-256). Existing folders are kept unless you pass `--force`.

Refusals exit with code 2 (license not allowed, or not downloadable). Exit code 3 means a token problem.

## Tests

```bash
python3 -I -m unittest discover -s tools/sketchfab -p "test_*.py"
```

The tests run against a local fake API and do not use your token.

## Notes

- Sketchfab's terms require crediting the author and the source, and the attribution files do that. Keep them with the model.
- Downloaded models are not committed by default. `input/sketchfab/` is not in `.gitignore`; decide before the project becomes a git repo.
