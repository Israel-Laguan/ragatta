#!/bin/bash
# usage: cleanbuild.sh <label> "<feature list>" [extra cargo env...]  -> clean release build of ragatta-cli in an empty on-disk target dir, timed; binary kept in out/bin-<label>
set -e
L=$1; cd /home/anthony/code/ytgrow/ragatta/spikes/s004-bevy-tuned
export PATH=$HOME/.cargo/bin:$PATH
df -h / | tail -1
./setfeat.sh "$2"
T=$PWD/target-$L; rm -rf $T; mkdir -p $T
cd ragatta-cli
START=$(date +%s.%N)
CARGO_TARGET_DIR=$T timeout ${BUILD_TIMEOUT:-570} cargo build --release --offline 2>&1 | grep -E "^(error|warning: unused)|-->|Finished" || true
END=$(date +%s.%N)
echo "CLEAN BUILD $L: $(echo "$END - $START" | bc) s"
cp $T/release/ragatta-cli ../out/bin-$L
du -sh $T | tail -1
