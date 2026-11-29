#!/usr/bin/env bash
# target/ cleanup policy (T-013). Disk is tight (~99%), so:
#  - ./target (main workspace) is NEVER deleted by this script.
#  - Every other target/ dir (spike or scratch) is deleted once its spike/task is Done.
# Dry run by default; pass --yes to delete. Run `df -h /` before each build.
set -euo pipefail
cd "$(dirname "$0")/.."
mapfile -t dirs < <(find . -name target -type d -prune -not -path './target' -not -path './.git/*')
[ ${#dirs[@]} -eq 0 ] && { echo "no scratch target dirs"; exit 0; }
du -sh "${dirs[@]}"
if [ "${1:-}" = "--yes" ]; then rm -rf -- "${dirs[@]}"; echo deleted; else echo "dry run; pass --yes to delete"; fi
