#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")" && pwd)"
WORK_DIR="${WORK_DIR:-$ROOT_DIR/.niri-tablet-build}"
DIST_DIR="${DIST_DIR:-$ROOT_DIR/dist}"
OUT_TAR="$DIST_DIR/niri-tablet-arm64.tar.gz"

rm -rf "$WORK_DIR"
mkdir -p "$WORK_DIR" "$DIST_DIR"

echo "==> Cloning GGEZUS/niri-tablet (shallow)..."
git clone --depth 1 https://github.com/GGEZUS/niri-tablet.git "$WORK_DIR/niri-tablet"

TAG="$(grep -E '^_tag=' "$WORK_DIR/niri-tablet/pkg/PKGBUILD" | head -n1 | sed -E 's/^_tag=([^ #]+).*/\1/')"
if [ -z "$TAG" ]; then
    TAG="v26.04"
fi
echo "==> Upstream niri tag: $TAG"

echo "==> Cloning niri-wm/niri @ $TAG..."
git clone --depth 1 --branch "$TAG" https://github.com/niri-wm/niri.git "$WORK_DIR/niri"

echo "==> Applying GGEZUS/niri-tablet patches..."
cd "$WORK_DIR/niri"
shopt -s nullglob
PATCHES=("$WORK_DIR/niri-tablet/pkg/"*.patch)
if [ "${#PATCHES[@]}" -eq 0 ]; then
    echo "ERROR: No .patch files found in $WORK_DIR/niri-tablet/pkg/" >&2
    exit 1
fi
for p in "${PATCHES[@]}"; do
    echo "  -> $(basename "$p")"
    patch -Np1 < "$p"
done

echo "==> Patching niri nested winit touch transform (avoid vertical flip)..."
python3 - "$WORK_DIR/niri/src/input/mod.rs" <<'PY'
import sys
path = sys.argv[1]
text = open(path, "r", encoding="utf-8").read()
old = """        } else if let Some(output) = mapped_output {
            let geo = self.niri.global_space.output_geometry(output).unwrap();
            (
                geo.to_f64(),
                true,
                1. / output.current_scale().fractional_scale(),
                output.current_transform(),
            )"""
new = """        } else if let Some(output) = mapped_output {
            let geo = self.niri.global_space.output_geometry(output).unwrap();
            let transform = if output.name() == "winit" {
                Transform::Normal
            } else {
                output.current_transform()
            };
            (
                geo.to_f64(),
                true,
                1. / output.current_scale().fractional_scale(),
                transform,
            )"""
assert old in text, "Failed to locate mapped_output transform block in src/input/mod.rs"
open(path, "w", encoding="utf-8").write(text.replace(old, new, 1))
print("  -> Patched src/input/mod.rs successfully")
PY

echo "==> Fetching crates..."
# Match PKGBUILD: unset flags so rustc/lld doesn't break linking libspa's static C shim.
unset CFLAGS CXXFLAGS LDFLAGS RUSTFLAGS
cargo fetch --locked

echo "==> Patching smithay winit Touch Y divisor (size.width -> size.height)..."
python3 - <<'PY'
import glob, os
cargo_home = os.environ.get("CARGO_HOME", os.path.expanduser("~/.cargo"))
candidates = glob.glob(os.path.join(cargo_home, "git", "checkouts", "smithay-*", "*", "src", "backend", "winit", "mod.rs"))
candidates += glob.glob(os.path.join(cargo_home, "registry", "src", "*", "smithay-*", "src", "backend", "winit", "mod.rs"))
patched = 0
for path in candidates:
    text = open(path, "r", encoding="utf-8").read()
    old = "let y = position.y / size.width as f64;"
    if old in text:
        count = text.count(old)
        text = text.replace(old, "let y = position.y / size.height as f64;")
        open(path, "w", encoding="utf-8").write(text)
        print(f"  -> Patched {count} occurrence(s) in {path}")
        patched += count
assert patched > 0, f"No smithay winit/mod.rs occurrences patched! Checked: {candidates}"
PY

echo "==> Building niri-tablet (release)..."
cargo build --frozen --release

BIN="$WORK_DIR/niri/target/release/niri"
test -x "$BIN"
strip "$BIN" || true

STAGE="$WORK_DIR/stage"
mkdir -p "$STAGE"
install -Dm755 "$BIN" "$STAGE/niri"
if [ -f "$WORK_DIR/niri-tablet/config/gestures.kdl" ]; then
    install -Dm644 "$WORK_DIR/niri-tablet/config/gestures.kdl" "$STAGE/gestures.kdl"
fi
cat > "$STAGE/README.txt" <<EOF
niri-tablet arm64 build
upstream tag: $TAG
patch count: ${#PATCHES[@]}
deploy to: /opt/niri-tablet/ inside Arch Linux ARM rootfs
EOF

echo "==> Shared library dependencies:"
ldd "$STAGE/niri" || true

echo "==> Packaging $OUT_TAR..."
tar -czf "$OUT_TAR" -C "$STAGE" .
ls -lh "$OUT_TAR"
