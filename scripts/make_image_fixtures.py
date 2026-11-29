"""Writes the reference images of the codec tests with Pillow, an implementation
independent of OpenPaintR's codecs, with the pixels that each should open as.

    python3 -I scripts/make_image_fixtures.py [format ...]

Each image NAME comes with NAME.rgba: the width and height as two little-endian
32-bit integers, then the pixels as RGBA bytes, row by row. Run it again only to
add images: another version of Pillow may write the files differently.
"""

import struct
import sys
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parent.parent / "tests" / "fixtures" / "images"
WIDTH, HEIGHT = 23, 17


def source():
    """Gradients with partial transparency on the right half."""
    image = Image.new("RGBA", (WIDTH, HEIGHT))
    pixels = image.load()
    for y in range(HEIGHT):
        for x in range(WIDTH):
            alpha = 255 if x < WIDTH // 2 else (x * 9 + y * 5) % 256
            pixels[x, y] = (x * 255 // WIDTH, y * 255 // HEIGHT, (x * 31 + y * 7) % 256, alpha)
    return image


def save(folder, name, image, expected=None, **options):
    directory = ROOT / folder
    directory.mkdir(parents=True, exist_ok=True)
    path = directory / name
    image.save(path, **options)
    if expected is None:
        with Image.open(path) as written:
            expected = written.convert("RGBA")
    data = struct.pack("<II", *expected.size) + expected.tobytes()
    (directory / (name + ".rgba")).write_bytes(data)


def png():
    rgba = source()
    rgb = rgba.convert("RGB")
    save("png", "rgba.png", rgba)
    save("png", "rgb.png", rgb)
    save("png", "gray.png", rgb.convert("L"))
    save("png", "gray-alpha.png", rgba.convert("LA"))
    save("png", "palette.png", rgb.quantize(32))
    save("png", "black-and-white.png", rgb.convert("1"))
    # Sixteen bits are reduced to their high byte.
    values = [(x * 2749 + y * 977) % 65536 for y in range(HEIGHT) for x in range(WIDTH)]
    deep = Image.new("I;16", (WIDTH, HEIGHT))
    deep.putdata(values)
    high = Image.new("L", (WIDTH, HEIGHT))
    high.putdata([value >> 8 for value in values])
    save("png", "gray16.png", deep, expected=high.convert("RGBA"))


def jpeg():
    rgb = source().convert("RGB")
    save("jpg", "rgb.jpg", rgb, quality=92)
    save("jpg", "subsampled.jpg", rgb, quality=75, subsampling=2)
    save("jpg", "progressive.jpg", rgb, quality=85, progressive=True)
    save("jpg", "gray.jpg", rgb.convert("L"), quality=92)
    save("jpg", "cmyk.jpg", rgb.convert("CMYK"), quality=92)
    # A photograph stored on its side: it opens upright.
    exif = Image.Exif()
    exif[0x0112] = 6
    plain = ROOT / "jpg" / "rgb.jpg"
    with Image.open(plain) as written:
        upright = written.convert("RGBA").transpose(Image.Transpose.ROTATE_270)
    save("jpg", "sideways.jpg", rgb, expected=upright, quality=92, exif=exif.tobytes())


FORMATS = {"png": png, "jpg": jpeg}


if __name__ == "__main__":
    # The formats named, or all of them.
    for name in sys.argv[1:] or FORMATS:
        FORMATS[name]()
    print(sum(1 for path in ROOT.rglob("*") if path.suffix != ".rgba" and path.is_file()), "images")
