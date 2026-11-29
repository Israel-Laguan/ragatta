#!/bin/bash
# usage: setfeat.sh "<feature list>"  (rewrites the bevy line in the spike runtime manifest)
cd /home/anthony/code/ytgrow/ragatta/spikes/s004-bevy-tuned
sed -i "s/^bevy = .*/bevy = { version = \"0.20\", default-features = false, features = [$1] }/" ragatta-runtime/Cargo.toml
