#!/usr/bin/env bash
# Publish the pieces in a folder to Cloudflare R2, so a phone can fetch them
# without this machine being involved.
#
#   tools/publish_r2.sh deep_out my-bucket            (bucket root)
#   tools/publish_r2.sh deep_out my-bucket deep/      (under a prefix)
#
# Credentials come from the environment (R2_ENDPOINT, R2_ACCESS_KEY_ID,
# R2_SECRET_ACCESS_KEY, R2_PUBLIC_HOST, all required) — the same names ../kanji uses, so
# `set -a; . ../kanji/.env; set +a` is enough to run this. Nothing is written
# into this repo and no secret is printed.
#
# Uploads every audio file plus a `pieces.json` rewritten so each `file` is the
# public URL the app can GET. The bucket has to have public access turned on in
# the Cloudflare dashboard (R2 → the bucket → Settings → Public Development URL)
# — that is the one step the S3 API cannot do.
set -euo pipefail

SRC="${1:?usage: publish_r2.sh <folder> <bucket>}"
BUCKET="${2:?usage: publish_r2.sh <folder> <bucket> [prefix/]}"
PREFIX="${3:-}"
: "${R2_ENDPOINT:?set R2_ENDPOINT}"
: "${R2_ACCESS_KEY_ID:?set R2_ACCESS_KEY_ID}"
: "${R2_SECRET_ACCESS_KEY:?set R2_SECRET_ACCESS_KEY}"

export AWS_ACCESS_KEY_ID="$R2_ACCESS_KEY_ID"
export AWS_SECRET_ACCESS_KEY="$R2_SECRET_ACCESS_KEY"
export AWS_DEFAULT_REGION=auto
# R2 rejects the newer default checksum headers.
export AWS_REQUEST_CHECKSUM_CALCULATION=when_required
export AWS_RESPONSE_CHECKSUM_VALIDATION=when_required

# Without the public host the manifest would point at nothing, so stop before
# anything is uploaded rather than publish a manifest the app cannot use.
host="${R2_PUBLIC_HOST:?set R2_PUBLIC_HOST (the pub-*.r2.dev host of the bucket)}"
# One spelling of the prefix for keys and URLs alike: empty, or ending in '/'.
PREFIX="${PREFIX#/}"
[ -n "$PREFIX" ] && PREFIX="${PREFIX%/}/"
base="https://${host}/${PREFIX%/}"
base="${base%/}"

ctype() {
  case "${1##*.}" in
    wav) echo audio/wav ;;
    flac) echo audio/flac ;;
    m4a|mp4) echo audio/mp4 ;;
    mp3) echo audio/mpeg ;;
    json) echo application/json ;;
    *) echo application/octet-stream ;;
  esac
}

shopt -s nullglob
for f in "$SRC"/*.wav "$SRC"/*.flac "$SRC"/*.m4a "$SRC"/*.mp3; do
  name="$(basename "$f")"
  printf '%-34s %6.1f MB  ' "$name" "$(echo "scale=1; $(stat -f%z "$f")/1048576" | bc)"
  aws s3 cp "$f" "s3://$BUCKET/$PREFIX$name" \
    --endpoint-url "$R2_ENDPOINT" --content-type "$(ctype "$name")" --only-show-errors
  echo "up"
done

# The manifest the app fetches: same shape as the on-device one, with `file`
# rewritten to a URL. A relative `file` still works for files already local.
if [ -f "$SRC/pieces.json" ]; then
  python3 - "$SRC/pieces.json" "$base" <<'PY' > /tmp/pieces_remote.json
import json, sys
d = json.load(open(sys.argv[1])); base = sys.argv[2]
for p in d.get('pieces', []):
    if not p['file'].startswith('http'):
        p['file'] = f"{base}/{p['file']}"
json.dump(d, sys.stdout, indent=2)
PY
  aws s3 cp /tmp/pieces_remote.json "s3://$BUCKET/${PREFIX}pieces.json" \
    --endpoint-url "$R2_ENDPOINT" --content-type application/json --only-show-errors
  rm -f /tmp/pieces_remote.json
  echo "pieces.json                        up"
fi

echo
echo "manifest: $base/pieces.json"
