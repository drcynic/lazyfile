#!/usr/bin/env bash
# Build a demo folder with placeholder files and its own lazyfile config and state, for
# screenshots that show nothing of your own machine. Then start lazyfile in it.
#
#   scripts/demo.sh            # builds $TMPDIR/lazyfile-demo (again: from scratch)
#   scripts/demo.sh DIR        # builds DIR (it must be empty or a former demo)
#
# Needs: magick (ImageMagick) for images and the PDF, ffmpeg for the video. Without them
# those files are left out.
set -euo pipefail

demo="${1:-${TMPDIR:-/tmp}/lazyfile-demo}"
marker="$demo/.lazyfile-demo"
if [ -e "$demo" ]; then
    if [ ! -e "$marker" ]; then
        echo "$demo exists and isn't a demo folder: not touching it" >&2
        exit 1
    fi
    rm -rf -- "$demo"
fi
mkdir -p "$demo"
touch "$marker"

home="$demo/home"
state="$demo/.state"
config="$demo/.config"
mkdir -p "$home" "$state/lazyfile" "$config/lazyfile"

have() { command -v "$1" >/dev/null 2>&1; }

# ----- photos: generated images, a short video, a PDF
p="$home/Pictures/2024/trip"
mkdir -p "$p" "$home/Pictures/2025" "$home/Pictures/exports"
if have magick; then
    i=1
    for spec in "plasma:#1e66f5-#e64553" "plasma:#40a02b-#04a5e5" "gradient:#fe640b-#8839ef" \
                "plasma:#df8e1d-#7287fd" "plasma:#179299-#ea76cb" "gradient:#209fb5-#d20f39"; do
        magick -size 1600x1000 "$spec" -blur 0x2 "$p/photo-$(printf %03d $i).jpg"
        i=$((i + 1))
    done
    for n in 1 2 3; do
        magick -size 1200x800 "plasma:" "$home/Pictures/2025/scan-$(printf %03d $n).jpg"
    done
    magick -size 800x800 "radial-gradient:#cba6f7-#1e1e2e" "$home/Pictures/exports/cover.png"
fi
if have ffmpeg; then
    ffmpeg -loglevel error -f lavfi -i "testsrc2=size=1280x720:rate=30:duration=12" \
        -f lavfi -i "sine=frequency=440:duration=12" -shortest -pix_fmt yuv420p \
        "$p/clip-001.mp4"
fi

# ----- a small project
r="$home/projects/garden-planner"
mkdir -p "$r/src" "$r/docs" "$r/assets"
cat > "$r/README.md" <<'EOF'
# Garden planner

A small tool that plans **what to plant where**, based on sun, soil and the season.

## Features

- Beds and paths drawn on a grid
- A calendar of what to sow and when
- [Companion planting](https://example.com/companions) hints
- Exports to PDF and PNG

## Getting started

```sh
cargo run -- plan beds.toml
```

> Tip: start with one bed and a few plants; the planner suggests the rest.

1. Measure the beds
2. Mark the sunny spots
3. Let the planner fill the gaps
EOF
cat > "$r/Cargo.toml" <<'EOF'
[package]
name = "garden-planner"
version = "0.3.0"
edition = "2024"

[dependencies]
serde = { version = "1", features = ["derive"] }
toml = "0.8"
EOF
cat > "$r/src/main.rs" <<'EOF'
use std::collections::HashMap;

/// A bed in the garden: where it is and what grows there.
struct Bed {
    name: String,
    sun_hours: f32,
    plants: Vec<String>,
}

fn main() {
    let mut beds: HashMap<String, Bed> = HashMap::new();
    beds.insert("north".into(), Bed { name: "North".into(), sun_hours: 4.5, plants: vec!["lettuce".into()] });
    for (key, bed) in &beds {
        println!("{key}: {} ({} h sun, {} plants)", bed.name, bed.sun_hours, bed.plants.len());
    }
}
EOF
printf 'pub fn sow_week(plant: &str) -> u8 {\n    match plant {\n        "peas" => 12,\n        "carrots" => 16,\n        _ => 20,\n    }\n}\n' > "$r/src/calendar.rs"
printf '# Notes\n\n- Raised beds: 1.2 m wide\n- Water in the morning\n' > "$r/docs/notes.md"
printf 'target/\n*.tmp\n' > "$r/.gitignore"
if have magick; then
    magick -size 400x400 "plasma:#40a02b-#a6e3a1" "$r/assets/logo.png"
    magick -size 1240x1754 xc:white -fill '#1e1e2e' -pointsize 64 -annotate +120+200 'Garden plan 2025' \
        -pointsize 36 -annotate +120+320 'Beds, paths and a sowing calendar' "$r/docs/plan.pdf" 2>/dev/null || true
fi

# ----- documents
d="$home/Documents"
mkdir -p "$d/letters" "$d/receipts"
printf 'month,rent,food,travel\njan,900,320,80\nfeb,900,290,140\nmar,900,310,60\n' > "$d/budget.csv"
printf '# Reading list\n\n- [ ] The Overstory\n- [x] Piranesi\n- [ ] Project Hail Mary\n' > "$d/reading-list.md"
for n in 1 2 3 4; do printf 'Receipt %s\n' "$n" > "$d/receipts/receipt-$(printf %03d $n).txt"; done
printf 'Dear neighbour,\n\nthank you for the tomatoes.\n' > "$d/letters/thank-you.txt"
( cd "$d" && have zip && zip -q -r receipts.zip receipts ) || true

# ----- downloads, some clutter to sort
dl="$home/Downloads"
mkdir -p "$dl"
for f in setup-notes.txt invoice-2025-03.pdf.txt wallpaper.txt song-demo.txt; do printf 'placeholder\n' > "$dl/$f"; done
if have magick; then magick -size 1920x1080 "plasma:#89b4fa-#f38ba8" "$dl/wallpaper.jpg"; fi

# ----- dates spread over the past months (newest a few minutes ago), the same each time
n=0
while IFS= read -r f; do
    n=$((n + 1))
    age=$(( (n * 7919) % 400 * 6 + 5 ))   # minutes, hours or days ago
    touch -d "@$(( $(date +%s) - age * 3600 ))" "$f"
done < <(find "$home" -mindepth 1 | sort)
touch -d "@$(( $(date +%s) - 240 ))" "$home/projects/garden-planner/README.md"

# ----- lazyfile: its own config (no drives of this machine) and spaces
cat > "$config/lazyfile/config.toml" <<EOF
drive_roots = ["$demo/no-drives"]
EOF
now=$(date +%s)
cat > "$state/lazyfile/spaces.json" <<EOF
{
  "slots": [
    { "root": "$home", "at": null, "pinned": true, "used": $now },
    { "root": "$home/Pictures", "at": "$p", "pinned": true, "used": $now },
    { "root": "$home/projects/garden-planner", "at": null, "pinned": true, "used": $now },
    { "root": "$home/Documents", "at": null, "pinned": false, "used": $now },
    null, null, null, null, null
  ],
  "gaps": []
}
EOF

echo "Demo folder: $demo"
echo "Starting lazyfile there (its own config and state; your own are untouched)."
exec env XDG_CONFIG_HOME="$config" XDG_STATE_HOME="$state" HOME="$home" \
    "${LAZYFILE:-lazyfile}" "$home"
