#!/bin/sh
# Render the live viewer on a virtual X display and save a PNG of it.
#
# For when there is no display to open a window on — an SSH session without
# X forwarding, a headless box, a CI job. It is not interactive: the viewer runs
# at its normal speed for a few seconds and then has its picture taken, so what
# you get is a frame from a real match rather than a mock-up.
#
#   scripts/screenshot-gui.sh [--out FILE] [--after SECONDS] [-- viewer args...]
#
# Needs Xvfb and ImageMagick's `import`, both standard on a Linux box.
set -eu

OUT=table.png
AFTER=12
while [ $# -gt 0 ]; do
    case "$1" in
        --out)   OUT=$2; shift 2 ;;
        --after) AFTER=$2; shift 2 ;;
        --)      shift; break ;;
        *)       break ;;
    esac
done

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
GUI="$ROOT/crates/holdem-gui/target/release/holdem-gui"
[ -x "$GUI" ] || { echo "error: the viewer is not built. Run: make gui" >&2; exit 1; }
for tool in Xvfb import; do
    command -v "$tool" >/dev/null 2>&1 || {
        echo "error: $tool is not installed (needs Xvfb and ImageMagick)" >&2
        exit 1
    }
done

# A display number nobody is likely to be using, torn down on the way out
# however this script ends.
DISP=:${HOLDEM_XVFB_DISPLAY:-99}
cleanup() {
    [ -n "${GUI_PID:-}" ] && kill "$GUI_PID" 2>/dev/null
    [ -n "${XVFB_PID:-}" ] && kill "$XVFB_PID" 2>/dev/null
    return 0
}
trap cleanup EXIT INT TERM

Xvfb "$DISP" -screen 0 1600x1000x24 >/dev/null 2>&1 &
XVFB_PID=$!
sleep 2

# No GPU on a virtual display, so ask Mesa for its software renderer.
DISPLAY=$DISP LIBGL_ALWAYS_SOFTWARE=1 "$GUI" "$@" >/dev/null 2>&1 &
GUI_PID=$!

echo "playing for ${AFTER}s on $DISP ..."
sleep "$AFTER"
kill -0 "$GUI_PID" 2>/dev/null || { echo "error: the viewer exited; run it directly to see why" >&2; exit 1; }
DISPLAY=$DISP import -window root "$OUT"
echo "wrote $OUT"
