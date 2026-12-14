"""Generate synthetic PNG inputs and compare isolated GoliDeck renderings. Python 3.9+ and Pillow."""
import argparse
import json
import sys
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageStat


def save_new(image, path):
    with path.open("xb") as file:
        image.save(file, format="PNG")


def fixtures(folder):
    folder.mkdir(parents=True, exist_ok=False)
    size = (640, 160)
    for name, colour in (("light", "#f4f6fa"), ("dark", "#10151d")):
        save_new(Image.new("RGB", size, colour), folder / (name + ".png"))
    grid = Image.new("RGB", size, "#cadceb")
    draw = ImageDraw.Draw(grid)
    for x in range(0, size[0], 16):
        draw.line((x, 0, x, 159), fill="#243955", width=2 if x % 64 == 0 else 1)
    for y in range(0, size[1], 16):
        draw.line((0, y, 639, y), fill="#243955", width=1)
    draw.line((0, 0, 639, 159), fill="#ff603e", width=2)
    draw.rectangle((308, 0, 331, 159), fill="#21bb99")
    save_new(grid, folder / "grid.png")
    for phase in (0, 4):
        bars = Image.new("RGB", size, "white")
        draw = ImageDraw.Draw(bars)
        for x in range(-32 + phase, 640, 32):
            draw.rectangle((x, 0, x + 15, 159), fill="black")
        save_new(bars, folder / ("bars-%d.png" % phase))
    print(json.dumps({"created": 5, "size": size}))


def read_png(path, box):
    with Image.open(path, formats=["PNG"]) as src:
        if src.width * src.height > 16777216 or getattr(src, "is_animated", False):
            raise ValueError("Expected a still PNG, at most 16 megapixels")
        if box:
            x, y, w, h = box
            if min(x, y) < 0 or min(w, h) < 1 or x + w > src.width or y + h > src.height:
                raise ValueError("ROI outside image")
            return src.size, src.crop((x, y, x + w, y + h)).convert("RGBA")
        return src.size, src.convert("RGBA")


def compare(args):
    size, a = read_png(args.before, args.roi)
    other, b = read_png(args.after, args.roi)
    if size != other:
        raise ValueError("Frame sizes differ. Check layout, DPI and state before comparing.")
    # Compare visible colour on both black and white, and alpha separately.
    peak = ImageChops.difference(a.getchannel("A"), b.getchannel("A"))
    result = {"frame_size": size, "roi_xywh": args.roi, "alpha_max": peak.getextrema()[1]}
    for bg in ("black", "white"):
        base = Image.new("RGBA", a.size, bg)
        left = Image.alpha_composite(base, a).convert("RGB")
        right = Image.alpha_composite(base, b).convert("RGB")
        delta = ImageChops.difference(left, right)
        result["rgb_mae_on_" + bg] = round(sum(ImageStat.Stat(delta).mean) / 3, 6)
        for chan in delta.split():
            peak = ImageChops.lighter(peak, chan)
    count = a.width * a.height - peak.histogram()[0]
    result.update(changed_pixels=count, pixels=a.width * a.height,
                  max_delta=peak.getextrema()[1], bbox_in_roi=peak.getbbox())
    if args.diff:
        save_new(peak.point(lambda p: min(255, p * 4)), args.diff)
    print(json.dumps(result))
    return int(args.expect_same and count != 0)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    create = commands.add_parser("fixtures", help="Create a new folder with five synthetic images")
    create.add_argument("folder", type=Path)
    diff = commands.add_parser("compare", help="Compare two registered PNGs")
    diff.add_argument("before", type=Path)
    diff.add_argument("after", type=Path)
    diff.add_argument("--roi", type=int, nargs=4, metavar=("X", "Y", "W", "H"))
    diff.add_argument("--diff", type=Path, help="New PNG showing 4x maximum channel change")
    diff.add_argument("--expect-same", action="store_true", help="Return 1 for a visible or alpha change")
    args = parser.parse_args()
    try:
        if args.command == "fixtures":
            fixtures(args.folder)
            return 0
        return compare(args)
    except (OSError, ValueError, Image.DecompressionBombError) as ex:
        parser.error(str(ex))


if __name__ == "__main__":
    sys.exit(main())
