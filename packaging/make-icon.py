#!/usr/bin/env python3
"""Generate the Classveil application icon (JRX-TECH-018 §6.6 Desktop resources).

The icon is *derived*, not drawn by hand: every shape is a closed-form distance
function evaluated on a sub-pixel grid, so re-running this script on any host
reproduces the same bytes for the same geometry. That is what makes the asset
auditable — a binary blob checked into `packaging/` with no way to answer "where
did this pixel come from" is exactly what §15.1 refuses for a licence review.

Two outputs are written:

* `packaging/classveil.ico` — the Windows resource `apps/classveil-desktop/build.rs`
  compiles into the executable. gpui's Windows backend loads the icon from the
  *module* (resource id 1) for the title bar and task bar, so the PE resource is
  the only way the window ever gets one; embedding it also gives Explorer and the
  "Open with" list a real icon instead of the generic application sheet.
* `packaging/png/classveil-<size>.png` — the same bitmap for a Linux hicolor
  install and for documentation. Nothing in the build reads these.

The mark is a bytecode plate opening onto recovered source: a dark rounded plate
in the workbench's own surface colours, a white ring that stands for the class
file, and a teal arrow leaving the ring through its gap — the "veil lifted" the
product is named after. Stroke weight and gap angle are tuned per size rather
than scaled blindly, because a 16px glyph that is a shrunk 256px glyph is mud.

Usage:
    python packaging/make-icon.py                # writes both outputs
    python packaging/make-icon.py --check        # verify committed files match
    python packaging/make-icon.py --sizes 16 32  # debug a single size

Exit codes: 0 = written / identical, 1 = --check found a difference, 2 = usage.
"""

from __future__ import annotations

import argparse
import math
import struct
import sys
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent

# The full ICO size set. 20 and 40 are the 125%/150% scale steps Windows asks for
# on a Hi-DPI desktop; omitting them makes Explorer resample 16/32 and smear.
ICO_SIZES = (16, 20, 24, 32, 40, 48, 64, 128, 256)

# Colours, taken from the shell's own palette (`src/style.rs`) rather than invented
# here, so the taskbar icon and the window content read as one application.
PLATE_TOP = (0x2B, 0x2B, 0x2E)     # sideBar/titleBar floor, lifted for contrast
PLATE_BOTTOM = (0x16, 0x16, 0x18)  # panel.background, darkened
RING = (0xF8, 0xF8, 0xF8)          # badge_ink / foreground on a dark floor
ARROW = (0x4E, 0xC9, 0xB0)         # syntax type teal
ACCENT = (0x00, 0x7A, 0xCC)        # Dark+ accent, the plate's inner hairline


# ---------------------------------------------------------------------------
# geometry, in a 1024-unit design grid so one description serves every size
# ---------------------------------------------------------------------------

GRID = 1024.0
PLATE_INSET = 34.0     # transparent margin: icons need breathing room
PLATE_RADIUS = 210.0   # the squircle-ish corner every modern shell draws
RING_RADIUS = 296.0    # centre line of the ring
RING_CENTRE = (500.0, 512.0)  # nudged left of centre to give the arrow room


def tune(size: int) -> tuple[float, float, float, float]:
    """Stroke weight, gap half-angle, arrow length and hairline width for one size.

    Small sizes get a heavier stroke and a wider opening: at 16px the ring is
    ~4 design units per pixel, so the large-size weight would vanish, and a narrow
    gap closes up into a full circle. The accent hairline is dropped below 48px
    entirely — a sub-pixel outline there is mud, not a detail. This is the hinting a
    human icon editor does by hand; here it is a table so the choice stays reviewable.
    """
    if size >= 48:
        return 104.0, math.radians(30.0), 1.00, 18.0
    if size >= 24:
        return 118.0, math.radians(36.0), 0.92, 0.0
    return 132.0, math.radians(42.0), 0.84, 0.0


def rounded_plate(x: float, y: float, shrink: float = 0.0) -> bool:
    """Whether a design point falls inside the plate's rounded rectangle.

    `shrink` insets the plate, which is how the accent hairline is expressed: the
    band between the plate and its inset copy is one pixel of border at 48px.
    """
    lo, hi = PLATE_INSET + shrink, GRID - PLATE_INSET - shrink
    half = (hi - lo) / 2.0
    cx = (lo + hi) / 2.0
    dx = abs(x - cx) - (half - PLATE_RADIUS)
    dy = abs(y - cx) - (half - PLATE_RADIUS)
    if dx <= 0.0 or dy <= 0.0:
        return True
    return math.hypot(max(dx, 0.0), max(dy, 0.0)) <= PLATE_RADIUS


def ring(x: float, y: float, stroke: float, gap_cos: float) -> bool:
    """The class-file ring, open on the right where the source leaves."""
    dx = x - RING_CENTRE[0]
    dy = y - RING_CENTRE[1]
    distance = math.hypot(dx, dy)
    if abs(distance - RING_RADIUS) > stroke / 2.0:
        return False
    # Inside the annulus: drop the sector whose direction is within the gap angle
    # of +x. cos(theta) = dx / distance, so the test needs no atan2.
    return not (dx > 0.0 and dx / distance >= gap_cos)


def arrow(x: float, y: float, length: float) -> bool:
    """A right-pointing triangle whose base sits inside the ring.

    Three half-plane tests, no barycentric weights: the back edge, then the two
    sides walked from the base corners to the tip. The tip lands short of the
    plate's right edge on purpose — a glyph that touches the rounded corner reads
    as clipped in Explorer's small sizes.
    """
    base_x = RING_CENTRE[0] + 60.0
    tip_x = RING_CENTRE[0] + RING_RADIUS + 120.0 * length
    centre_y = RING_CENTRE[1]
    half = 132.0 * length
    run = tip_x - base_x
    if x < base_x:
        return False
    # Top edge (base_x, y-half) -> tip: the interior lies below it.
    if run * (y - (centre_y - half)) - half * (x - base_x) <= 0.0:
        return False
    # Bottom edge (base_x, y+half) -> tip: the interior lies above it.
    return run * (y - (centre_y + half)) + half * (x - base_x) < 0.0


def shade(x: float, y: float, params: tuple[float, float, float, float],
          base: tuple[int, int, int]) -> tuple[int, int, int, int] | None:
    """The colour of one design point, or None where the icon is transparent.

    `params` and the gradient's `base` are computed once per sub-row by [`render`]:
    this is the innermost loop of a 256px pass (262k calls), so re-deriving the size
    table and the cos of the gap angle inside it would triple the runtime for a
    pixel that cannot differ.
    """
    if not rounded_plate(x, y):
        return None
    stroke, gap_cos, length, hairline = params
    if ring(x, y, stroke, gap_cos):
        return (*RING, 255)
    if arrow(x, y, length):
        return (*ARROW, 255)
    if hairline and not rounded_plate(x, y, hairline):
        # The accent keeps the plate distinguishable from a black taskbar without
        # turning the mark into a floating grey box.
        return (*ACCENT, 255)
    return (*base, 255)


def render(size: int) -> list[list[tuple[int, int, int, int]]]:
    """Rasterise one size to rows of RGBA tuples, supersampled per pixel."""
    samples = 3 if size <= 64 else 2
    step = 1.0 / samples
    scale = GRID / size
    stroke, gap_half, length, hairline = tune(size)
    params = (stroke, math.cos(gap_half), length, hairline)
    rows: list[list[tuple[int, int, int, int]]] = []
    for row in range(size):
        pixels: list[tuple[int, int, int, int]] = []
        for column in range(size):
            r_acc = g_acc = b_acc = a_acc = 0.0
            for sy in range(samples):
                y = (row + (sy + 0.5) * step) * scale
                weight = y / GRID
                base = tuple(
                    int(round(top + (bottom - top) * weight))
                    for top, bottom in zip(PLATE_TOP, PLATE_BOTTOM, strict=True)
                )
                for sx in range(samples):
                    x = (column + (sx + 0.5) * step) * scale
                    colour = shade(x, y, params, base)
                    if colour is None:
                        continue
                    alpha = colour[3] / 255.0
                    # Premultiply so transparent sub-samples do not drag the
                    # colour of a covered neighbour across the edge.
                    r_acc += colour[0] * alpha
                    g_acc += colour[1] * alpha
                    b_acc += colour[2] * alpha
                    a_acc += alpha
            count = samples * samples
            alpha = a_acc / count
            if alpha <= 0.0:
                pixels.append((0, 0, 0, 0))
                continue
            pixels.append((
                min(255, int(round(r_acc / count / alpha))),
                min(255, int(round(g_acc / count / alpha))),
                min(255, int(round(b_acc / count / alpha))),
                min(255, int(round(alpha * 255))),
            ))
        rows.append(pixels)
    return rows


# ---------------------------------------------------------------------------
# encoders: PNG (for the loose assets and the 256px ICO slot) and ICO
# ---------------------------------------------------------------------------

def png_bytes(rows: list[list[tuple[int, int, int, int]]]) -> bytes:
    """An 8-bit RGBA PNG, written with stdlib zlib instead of a dependency."""
    width, height = len(rows[0]), len(rows)

    def chunk(kind: bytes, payload: bytes) -> bytes:
        return (
            struct.pack(">I", len(payload))
            + kind
            + payload
            + struct.pack(">I", zlib.crc32(kind + payload) & 0xFFFFFFFF)
        )

    raw = b"".join(
        b"\x00" + b"".join(struct.pack("4B", *pixel) for pixel in row) for row in rows
    )
    header = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def dib_bytes(rows: list[list[tuple[int, int, int, int]]]) -> bytes:
    """A 32-bit DIB: BITMAPINFOHEADER, bottom-up BGRA, then an empty AND mask.

    Windows still honours the AND mask, and every pixel of a 32-bit icon is
    alpha-blended, so the mask is all zero bits — but the padding rows it needs
    must be present or the image is rejected as malformed.
    """
    size = len(rows)
    header = struct.pack(
        "<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0
    )
    # A DIB stores rows bottom-up, so only the *row* order flips; reversing the
    # pixels inside a row would mirror the glyph. Channels go B,G,R,A on the wire.
    body = b"".join(
        b"".join(struct.pack("4B", b, g, r, a) for r, g, b, a in row)
        for row in reversed(rows)
    )
    mask_stride = ((size + 31) // 32) * 4
    return header + body + b"\x00" * mask_stride * size


def ico_bytes(images: list[tuple[int, bytes]]) -> bytes:
    """The ICO header, one 16-byte directory entry per image, then the payloads.

    A PNG-compressed slot spells its bit count as zero and keeps its own IHDR for
    the dimensions; a DIB slot spells 32. 256 is recorded as zero in the width and
    height bytes, which is the format's one exception to "a byte holds the size".
    """
    directory = b""
    payload = b""
    offset = 6 + 16 * len(images)
    for size, data in images:
        field = 0 if size == 256 else size
        bits = 0 if data[:4] == b"\x89PNG" else 32
        directory += struct.pack("<BBBBHHII", field, field, 0, 0, 1, bits,
                                 len(data), offset)
        payload += data
        offset += len(data)
    return b"\x00\x00\x01\x00" + struct.pack("<H", len(images)) + directory + payload


# ---------------------------------------------------------------------------
# driver
# ---------------------------------------------------------------------------

def ascii_preview(size: int) -> str:
    """A terminal view of one rendered size, for judging the glyph without a viewer.

    The mark's legibility at 16px is the whole argument for the per-size table, and
    a binary .ico cannot be eyeballed in a shell session. Four buckets: empty,
    plate, accent/teal, ring ink.
    """
    ramp = " .:+#"
    lines = []
    for row in render(size):
        line = ""
        for r, g, b, a in row:
            if a < 8:
                line += ramp[0]
            elif (r, g, b) == RING:
                line += ramp[4]
            elif (r, g, b) == ARROW or (r, g, b) == ACCENT:
                line += ramp[3]
            else:
                line += ramp[2] if a > 200 else ramp[1]
        lines.append(line)
    return "\n".join(lines)


def ico_directory(payload: bytes) -> list[tuple[int, int, int, int]]:
    """Read the container back as (width, height, bit count, bytes) per slot.

    Used as a self-check after writing: an ICO whose directory the script cannot
    re-parse is an icon Windows will not show, and that failure is otherwise
    invisible until someone looks at the taskbar.
    """
    reserved, kind, count = struct.unpack_from("<HHH", payload, 0)
    if reserved != 0 or kind != 1:
        raise ValueError(f"not an icon directory (reserved={reserved}, type={kind})")
    slots = []
    for index in range(count):
        fields = struct.unpack_from("<BBBBHHII", payload, 6 + 16 * index)
        width, height, _palette, _reserved, _planes, bits, size, _offset = fields
        slots.append(((width or 256), (height or 256), bits, size))
    return slots


def build(sizes: tuple[int, ...]) -> tuple[bytes, dict[int, bytes]]:
    images: list[tuple[int, bytes]] = []
    loose: dict[int, bytes] = {}
    for size in sizes:
        rows = render(size)
        loose[size] = png_bytes(rows)
        images.append((size, png_bytes(rows) if size >= 256 else dib_bytes(rows)))
    return ico_bytes(images), loose


def same_or_write(path: Path, payload: bytes, check: bool) -> bool:
    """Write unless unchanged; under --check, report a difference instead."""
    if path.is_file() and path.read_bytes() == payload:
        print(f"  unchanged {path.relative_to(ROOT.parent)}")
        return True
    if check:
        print(f"  DIFFERS   {path.relative_to(ROOT.parent)}", file=sys.stderr)
        return False
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(payload)
    print(f"  wrote     {path.relative_to(ROOT.parent)} ({len(payload)} bytes)")
    return True


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="render packaging/classveil.ico")
    parser.add_argument("--sizes", nargs="*", type=int, default=list(ICO_SIZES),
                        help="subset of pixel sizes to render")
    parser.add_argument("--check", action="store_true",
                        help="compare against the committed assets, write nothing")
    parser.add_argument("--no-png", action="store_true",
                        help="skip the loose PNG set (only the .ico)")
    parser.add_argument("--preview", action="store_true",
                        help="print each size as ASCII instead of writing files")
    args = parser.parse_args(argv)

    invalid = [size for size in args.sizes if not 16 <= size <= 256]
    if invalid:
        print(f"ERROR: sizes out of the 16..256 ICO range: {invalid}", file=sys.stderr)
        return 2

    if args.preview:
        for size in args.sizes:
            print(f"--- {size}px " + "-" * (size - 5))
            print(ascii_preview(size))
        return 0

    print(f"rendering Classveil icon at {', '.join(str(s) for s in args.sizes)} px")
    ico, loose = build(tuple(args.sizes))
    # Read the container back before claiming success: a directory that will not
    # re-parse is a missing taskbar icon three build steps from now.
    slots = ico_directory(ico)
    print("  slots      " + ", ".join(
        f"{width}x{height}@{bits or 'png'}" for width, height, bits, _ in slots))
    ok = same_or_write(ROOT / "classveil.ico", ico, args.check)
    if not args.no_png:
        for size, payload in loose.items():
            ok &= same_or_write(ROOT / "png" / f"classveil-{size}.png", payload, args.check)
    if not ok:
        print("ERROR: committed assets differ from the script output", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
