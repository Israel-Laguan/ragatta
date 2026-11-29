#!/bin/bash
# usage: variants.sh <label> <S004 tokens> [binary]  -> timing + pixel diff vs baseline for pbr and mask
cd /home/anthony/code/ytgrow/ragatta
D=spikes/s004-bevy-tuned
BIN=${3:-$PWD/$D/target-exp/release/ragatta-cli}
export S004_OUT=$PWD/$D/out
for p in pbr mask; do
  S004="$2" python3 $D/bench.py time "$1" "$BIN" $p 6 | tail -1
  echo -n "   pixels vs baseline: "; python3 $D/pixdiff.py $S004_OUT/baseline_$p.png $S004_OUT/$1_$p.png
done
