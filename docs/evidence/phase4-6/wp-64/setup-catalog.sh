#!/usr/bin/env bash
# WP-64: a temporary catalog from the staged samples (read only; never copied into the repository)
# plus a synthetic pack, analyzed, thumbnailed and classified, and a registered Godot project from
# datasets/godot-demo. Everything is written under $W (default /tmp/wp64).
#
#   SAMPLES=/mnt/user-data/uploads/game-assets CLI=target/debug/assetarium-cli \
#     docs/evidence/phase4-6/wp-64/setup-catalog.sh
# Then: source $W/env.sh; assetarium-bridge --allow-writes
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../../../.." && pwd)"
W="${W:-/tmp/wp64}"
SAMPLES="${SAMPLES:-/mnt/user-data/uploads/game-assets}"
CLI="${CLI:-assetarium-cli}"
rm -rf "$W"
mkdir -p "$W/xdg" "$W/data" "$W/src"
cat > "$W/env.sh" <<EOF
export XDG_DATA_HOME="$W/xdg"
export ASSETARIUM_CATALOG="$W/catalog"
export ASSETARIUM_INDEX="$W/data/index.sqlite3"
export ASSETARIUM_ROOTS="$W/data/roots.toml"
EOF
# shellcheck disable=SC1091
source "$W/env.sh"

python3 -I "$here/make_synth.py" "$W/src/synth" /usr/share/fonts/truetype/dejavu/DejaVuSans.ttf
"$CLI" -q pack add kaykit --from "$SAMPLES/The Complete KayKit Collection v6.1" --version 6.1.0 --rules kaykit --title "KayKit (staged sample)" --publisher "Kay Lousberg" --license CC0-1.0
"$CLI" -q pack add kenney --from "$SAMPLES/Kenney Game Assets All-in-1 3.5.0" --version 3.5.0 --rules kenney --title "Kenney (staged sample)" --publisher Kenney --license CC0-1.0
"$CLI" -q pack add wp64-synth --from "$W/src/synth" --version 1.0.0 --title "WP-64 synthetic" --license CC0-1.0
time "$CLI" analyze
time "$CLI" thumbs
time "$CLI" classify

# A registered Godot project (copy of datasets/godot-demo, only its committed files).
mkdir -p "$W/godot-demo"
cp "$repo/datasets/godot-demo/"{project.godot,assets.toml,assets.lock,README.md} "$W/godot-demo/"
[ -f "$repo/datasets/godot-demo/.gitignore" ] && cp "$repo/datasets/godot-demo/.gitignore" "$W/godot-demo/"
"$CLI" projects add "$W/godot-demo"
"$CLI" projects list
