#!/bin/bash
# usage: finalbuild.sh <name> <run-label>  -> clean release build of final-<name>/ragatta-cli (empty on-disk target dir), timed; binary kept in out/bin-<run-label>
set -e
cd /home/anthony/code/ytgrow/ragatta/spikes/s004-bevy-tuned; export PATH=$HOME/.cargo/bin:$PATH
df -h / | tail -1
T=$PWD/target-$2; rm -rf $T; mkdir -p $T; cd final-$1/ragatta-cli
S=$(date +%s.%N); CARGO_TARGET_DIR=$T timeout 570 cargo build --release --offline 2>&1 | grep -E "^(error|warning)|-->|Finished" || true; E=$(date +%s.%N)
echo "CLEAN BUILD final-$1 ($2): $(echo "$E - $S" | bc) s"; cp $T/release/ragatta-cli ../../out/bin-$2; du -sh $T | cut -f1; rm -rf $T
