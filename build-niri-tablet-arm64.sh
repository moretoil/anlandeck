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
old = """        let output_geo = self.niri.global_space.output_geometry(output).unwrap();
        let transform = output.current_transform();
        let size = transform.invert().transform_size(output_geo.size);"""
new = """        let output_geo = self.niri.global_space.output_geometry(output).unwrap();
        let transform = if output.name() == "winit" {
            Transform::Normal
        } else {
            output.current_transform()
        };
        let size = transform.invert().transform_size(output_geo.size);"""
assert old in text, "Failed to locate compute_absolute_location transform block in src/input/mod.rs"
open(path, "w", encoding="utf-8").write(text.replace(old, new, 1))
print("  -> Patched compute_absolute_location in src/input/mod.rs successfully")
PY

echo "==> Patching niri nested winit IME bridge (src/backend/winit.rs)..."
python3 - "$WORK_DIR/niri/src/backend/winit.rs" <<'PY'
import sys
path = sys.argv[1]
text = open(path, "r", encoding="utf-8").read()

old_import = "use smithay::wayland::presentation::Refresh;"
new_import = "use smithay::wayland::presentation::Refresh;\nuse smithay::wayland::text_input::TextInputSeat;\nuse smithay::reexports::winit::event::Ime;"
assert old_import in text, "Failed to locate Refresh import in src/backend/winit.rs"
text = text.replace(old_import, new_import, 1)

old_match = "                WinitEvent::Focus(_) => (),"
new_match = """                WinitEvent::Focus(_) => (),
                WinitEvent::Ime(ime) => {
                    tracing::info!("niri-ime: {:?}", ime);
                    let ti = state.niri.seat.text_input();
                    if let Some(kbd) = state.niri.seat.get_keyboard() {
                        let cur = kbd.current_focus();
                        if ti.focus() != cur {
                            ti.leave();
                            ti.set_focus(cur);
                            ti.enter();
                        }
                    }
                    let mut delivered = false;
                    match ime {
                        Ime::Preedit(text, cursor) => {
                            let s = if text.is_empty() { None } else { Some(text) };
                            let (begin, end) = cursor.map(|(a, b)| (a as i32, b as i32)).unwrap_or((0, 0));
                            ti.with_active_text_input(|text_input, _surface| {
                                text_input.preedit_string(s.clone(), begin, end);
                                delivered = true;
                            });
                            if delivered {
                                ti.done(false);
                            } else {
                                ti.enter();
                                ti.with_focused_text_input(|text_input, _surface| {
                                    text_input.preedit_string(s.clone(), begin, end);
                                    text_input.done(0);
                                    delivered = true;
                                });
                            }
                            tracing::info!("niri-ime: preedit delivered={} has_focus={}", delivered, ti.focus().is_some());
                        }
                        Ime::Commit(text) => {
                            ti.with_active_text_input(|text_input, _surface| {
                                text_input.commit_string(Some(text.clone()));
                                delivered = true;
                            });
                            if delivered {
                                ti.done(false);
                            } else {
                                ti.enter();
                                ti.with_focused_text_input(|text_input, _surface| {
                                    text_input.commit_string(Some(text.clone()));
                                    text_input.done(0);
                                    delivered = true;
                                });
                            }
                            tracing::info!("niri-ime: commit delivered={} has_focus={}", delivered, ti.focus().is_some());
                        }
                        _ => (),
                    }
                }"""
assert old_match in text, "Failed to locate WinitEvent::Focus match in src/backend/winit.rs"
text = text.replace(old_match, new_match, 1)

old_init = "    pub fn init(&mut self, niri: &mut Niri) {"
new_init = "    pub fn init(&mut self, niri: &mut Niri) {\n        self.backend.window().set_ime_allowed(true);"
assert old_init in text, "Failed to locate Winit::init in src/backend/winit.rs"
text = text.replace(old_init, new_init, 1)

open(path, "w", encoding="utf-8").write(text)
print("  -> Patched src/backend/winit.rs for nested IME forwarding")
PY

echo "==> Patching niri src/niri.rs to sync text_input focus with keyboard focus..."
python3 - "$WORK_DIR/niri/src/niri.rs" <<'PY'
import sys
path = sys.argv[1]
text = open(path, "r", encoding="utf-8").read()

old_imp = "use smithay::wayland::text_input::TextInputManagerState;"
new_imp = "use smithay::wayland::text_input::{TextInputManagerState, TextInputSeat};"
assert old_imp in text, "Failed to locate TextInputManagerState import in src/niri.rs"
text = text.replace(old_imp, new_imp, 1)

old_focus = """            self.niri.keyboard_focus.clone_from(&focus);
            keyboard.set_focus(self, focus.into_surface(), SERIAL_COUNTER.next_serial());"""
new_focus = """            self.niri.keyboard_focus.clone_from(&focus);
            keyboard.set_focus(self, focus.into_surface(), SERIAL_COUNTER.next_serial());
            let ti = self.niri.seat.text_input();
            let new_ti_focus = keyboard.current_focus();
            if ti.focus() != new_ti_focus {
                ti.leave();
                ti.set_focus(new_ti_focus);
                ti.enter();
            }"""
assert old_focus in text, "Failed to locate keyboard.set_focus block in src/niri.rs"
text = text.replace(old_focus, new_focus, 1)

open(path, "w", encoding="utf-8").write(text)
print("  -> Patched src/niri.rs for text_input focus sync")
PY

echo "==> Fetching crates..."
# Match PKGBUILD: unset flags so rustc/lld doesn't break linking libspa's static C shim.
unset CFLAGS CXXFLAGS LDFLAGS RUSTFLAGS
cargo fetch --locked

echo "==> Patching smithay winit Touch Y divisor + WindowEvent::Ime forwarding..."
python3 - <<'PY'
import glob, os
cargo_home = os.environ.get("CARGO_HOME", os.path.expanduser("~/.cargo"))
candidates = glob.glob(os.path.join(cargo_home, "git", "checkouts", "smithay-*", "*", "src", "backend", "winit", "mod.rs"))
candidates += glob.glob(os.path.join(cargo_home, "registry", "src", "*", "smithay-*", "src", "backend", "winit", "mod.rs"))
patched = 0
ime_patched = 0
for path in candidates:
    text = open(path, "r", encoding="utf-8").read()
    for old, new in [
        ("let y = location.y / size.width as f64;", "let y = location.y / size.height as f64;"),
        ("let y = position.y / size.width as f64;", "let y = position.y / size.height as f64;"),
    ]:
        if old in text:
            count = text.count(old)
            text = text.replace(old, new)
            patched += count
            print(f"  -> Patched {count} occurrence(s) of {old!r} in {path}")

    old_ime_arm = "            | WindowEvent::Ime(_)"
    old_evt_end = "    /// A redraw was requested\n    Redraw,\n}"
    if old_ime_arm in text and old_evt_end in text:
        text = text.replace(old_ime_arm, "", 1)
        old_end_anchor = "            | WindowEvent::ActivationTokenDone { .. } => (),"
        assert old_end_anchor in text, f"Missing ActivationTokenDone match arm in {path}"
        text = text.replace(
            old_end_anchor,
            old_end_anchor + "\n            WindowEvent::Ime(ime) => (self.callback)(WinitEvent::Ime(ime)),",
            1,
        )
        text = text.replace(
            old_evt_end,
            "    /// An IME event occurred.\n    Ime(winit::event::Ime),\n\n    /// A redraw was requested\n    Redraw,\n}",
            1,
        )
        ime_patched += 1
        print(f"  -> Patched WindowEvent::Ime forwarding in {path}")

    if patched > 0 or ime_patched > 0:
        open(path, "w", encoding="utf-8").write(text)
assert patched > 0, f"No smithay winit/mod.rs touch Y occurrences patched! Checked: {candidates}"
assert ime_patched > 0, f"No smithay winit/mod.rs IME forwarding patched! Checked: {candidates}"

# Allow text_input_v3 requests even when no zwp_input_method_v2 daemon is running inside the guest.
ti_candidates = glob.glob(os.path.join(cargo_home, "git", "checkouts", "smithay-*", "*", "src", "wayland", "text_input", "text_input_handle.rs"))
ti_candidates += glob.glob(os.path.join(cargo_home, "registry", "src", "*", "smithay-*", "src", "wayland", "text_input", "text_input_handle.rs"))
ti_patched = 0
old_guard = """        // Discard requests without any active input method instance.
        if !data.input_method_handle.has_instance() {
            debug!("discarding text-input request without IME running");
            return;
        }"""
new_guard = """        // Allow text-input requests even without a zwp_input_method_v2 daemon (nested winit IME bridge)."""
for path in ti_candidates:
    text = open(path, "r", encoding="utf-8").read()
    if old_guard in text:
        text = text.replace(old_guard, new_guard, 1)
        open(path, "w", encoding="utf-8").write(text)
        ti_patched += 1
        print(f"  -> Patched has_instance() guard in {path}")
assert ti_patched > 0, f"No smithay text_input_handle.rs patched! Checked: {ti_candidates}"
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
