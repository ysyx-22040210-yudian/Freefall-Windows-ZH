#!/usr/bin/env bash
# Exercise a real overlay and click on a disposable Xvfb display only.
set -euo pipefail
app=$(realpath "${1:-target/release/freefall}")
test -x "$app"
temp=$(mktemp -d)
trap 'rm -rf -- "$temp"' EXIT
env -u WAYLAND_DISPLAY -u SWAYSOCK -u HYPRLAND_INSTANCE_SIGNATURE -u NIRI_SOCKET \
    -u FREEFALL_ACCESS_TOKEN -u FREEFALL_ACCOUNT_ID -u OPENAI_API_KEY \
    -u DBUS_SESSION_BUS_ADDRESS -u PYTHONOPTIMIZE \
    XDG_SESSION_TYPE=x11 XDG_CURRENT_DESKTOP=test HOME="$temp" \
    XDG_CONFIG_HOME="$temp/config" XDG_STATE_HOME="$temp/state" CODEX_HOME="$temp/codex" \
    XDG_RUNTIME_DIR="$temp" XDG_CACHE_HOME="$temp/cache" \
    xvfb-run -a -s '-screen 0 1280x720x24 -nolisten tcp' python3 -I - "$app" <<'PY'
import os, subprocess, sys, time
from Xlib import X, display
from Xlib.ext import shape, xtest

d = display.Display()
root = d.screen().root
assert os.environ['DISPLAY'].startswith(':') and 'xvfb-run.' in os.environ['XAUTHORITY']
assert (d.screen().width_in_pixels, d.screen().height_in_pixels) == (1280, 720)
base = root.create_window(0, 0, 1280, 720, 0, X.CopyFromParent, X.InputOutput,
                          X.CopyFromParent, background_pixel=0x232323, event_mask=X.ButtonPressMask)
base.map()
base.set_input_focus(X.RevertToPointerRoot, X.CurrentTime)
d.sync()
def overlay():
    return next((win for win in root.query_tree().children
                 if win.get_wm_name() == 'Freefall X11 overlay'), None)
def pixel(x, y):
    return root.get_image(x, y, 1, 1, X.ZPixmap, 0xffffffff).data[:3]

proc = subprocess.Popen([sys.argv[1], '--mode', 'linux', '--demo', '--no-wake-word'],
                        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
try:
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            raise RuntimeError('Demo exited without visible ink')
        win = overlay()
        # Step one draws the top edge at (640, 258) on a 1280 x 720 desktop.
        if win and win.get_attributes().map_state == X.IsViewable and pixel(640, 258) != b'\x23\x23\x23':
            break
        time.sleep(0.04)
    else:
        raise RuntimeError('No cyan outline appeared on the private X11 screen')
    assert pixel(100, 100) == b'\x23\x23\x23', 'Transparent area hid the desktop'
    assert pixel(640, 258)[1] > 120, 'Unexpected pen color'
    assert not win.shape_get_rectangles(shape.SK.Input).rectangles, 'Input region must be empty'
    assert d.get_input_focus().focus == base, 'Overlay stole keyboard focus'
    xtest.fake_input(d, X.MotionNotify, x=640, y=258)
    xtest.fake_input(d, X.ButtonPress, detail=1)
    xtest.fake_input(d, X.ButtonRelease, detail=1)
    d.sync()
    events = [d.next_event() for _ in range(d.pending_events())]
    assert any(e.type == X.ButtonPress and e.window == base for e in events), 'Click was blocked'
    proc.wait(timeout=15)
    assert proc.returncode == 0
    assert overlay() is None and pixel(640, 258) == b'\x23\x23\x23', 'Overlay was not removed'
finally:
    if proc.poll() is None:
        proc.terminate()
        try:
            proc.wait(timeout=3)
        except subprocess.TimeoutExpired:
            proc.kill()
    print(proc.communicate()[0], end='')
    d.close()
print('X11 demo passed. Verified visible ink, transparency, click-through, focus and cleanup.')
PY
