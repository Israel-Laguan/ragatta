#!/bin/bash
# prints literal and normalized unique dep counts for the cli
cd /home/anthony/code/ytgrow/ragatta/spikes/s004-bevy-tuned/ragatta-cli
export PATH=$HOME/.cargo/bin:$PATH
L=$(cargo tree --offline -p ragatta-runtime --prefix none --edges normal | sort -u | wc -l)
N=$(cargo tree --offline -p ragatta-runtime --prefix none --edges normal | sed 's/ (\*)$//' | sort -u | wc -l)
echo "literal=$L normalized=$N"
