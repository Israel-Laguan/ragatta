#!/bin/bash
# usage: setprof.sh "<profile.release lines, newline separated>" (empty = none)
cd /home/anthony/code/ytgrow/ragatta/spikes/s004-bevy-tuned/ragatta-cli
python3 - "$1" <<'P'
import sys,re
s=open('Cargo.toml').read()
s=re.sub(r'\n\[profile\.release\][^\[]*','\n',s)
if sys.argv[1]: s+= "\n[profile.release]\n"+sys.argv[1]+"\n"
open('Cargo.toml','w').write(s)
P
