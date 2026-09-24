#!/usr/bin/env bash
# Pack a folder of rendered wavs into ALAC for delivery, and rewrite the
# manifest to match.
#
#   tools/pack_alac.sh deep_out deep_pack
#
# ALAC rather than AAC because these pieces include LOOPS, and a lossy encoder
# adds priming and padding samples — a gapless loop through AAC clicks every
# lap. Verified: ALAC round-trips the loop files to the same sample count, the
# same step at the join, and 24-bit exact, at about a third of the size.
set -euo pipefail
SRC="${1:?usage: pack_alac.sh <src> <dst>}"
DST="${2:?usage: pack_alac.sh <src> <dst>}"
mkdir -p "$DST"
shopt -s nullglob
for f in "$SRC"/*.wav; do
  name="$(basename "${f%.wav}").m4a"
  ffmpeg -y -loglevel error -i "$f" -c:a alac "$DST/$name"
  printf '%-34s %6.1f → %5.1f MB\n' "$name" \
    "$(echo "scale=1; $(stat -f%z "$f")/1048576" | bc)" \
    "$(echo "scale=1; $(stat -f%z "$DST/$name")/1048576" | bc)"
done
if [ -f "$SRC/pieces.json" ]; then
  python3 - "$SRC/pieces.json" "$DST/pieces.json" <<'PY'
import json, sys
src, dst = sys.argv[1], sys.argv[2]
d = json.load(open(src))
for p in d.get('pieces', []):
    p['file'] = p['file'].rsplit('.', 1)[0] + '.m4a'
json.dump(d, open(dst, 'w'), indent=2)
PY
  echo "pieces.json rewritten to .m4a"
fi
