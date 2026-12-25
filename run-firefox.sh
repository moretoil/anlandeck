#!/usr/bin/env bash
set -euo pipefail

export MOZ_ENABLE_WAYLAND=1
export MOZ_USE_XINPUT2=1
export MOZ_WEBRENDER=1

# PRoot / HarmonyOS SELinux compatibility: disable child seccomp/namespace sandboxes
export GLYCIN_DISABLE_SANDBOX=i-know-the-risks
export MOZ_SHM_NO_SEALS=1
export MOZ_FAKE_NO_SANDBOX=1
export MOZ_DISABLE_CONTENT_SANDBOX=1
export MOZ_DISABLE_RDD_SANDBOX=1
export MOZ_DISABLE_SOCKET_PROCESS_SANDBOX=1
export MOZ_DISABLE_GMP_SANDBOX=1
export MOZ_DISABLE_UTILITY_SANDBOX=1

# Reuse verified ANGLE-on-Vulkan (Turnip KGSL) zero-copy stack
export LD_LIBRARY_PATH="/opt/angle${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export ANGLE_DEFAULT_PLATFORM=vulkan
export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/turnip_kgsl_icd.json
export VK_DRIVER_FILES=/usr/share/vulkan/icd.d/turnip_kgsl_icd.json

# Keep Firefox profile inside container /root/.mozilla (avoid tmpfs issues)
export HOME="${HOME:-/root}"

# Enable native Touch UI density (2 = touch) and touch scrolling in every profile (XDG + legacy paths)
for prof in "$HOME"/.config/mozilla/firefox/*.default* "$HOME"/.mozilla/firefox/*.default* /root/.config/mozilla/firefox/*.default* /root/.mozilla/firefox/*.default*; do
    if [ -d "$prof" ]; then
        cat > "$prof/user.js" <<'EOF'
user_pref("browser.uidensity", 2);
user_pref("dom.w3c_touch_events.enabled", 1);
user_pref("apz.allow_zooming", true);
user_pref("ui.click_hold_context_menus.delay", 800);
EOF
    fi
done

if [ "$#" -eq 0 ]; then
    set -- "https://www.baidu.com"
fi

exec /usr/bin/firefox --no-remote "$@"
