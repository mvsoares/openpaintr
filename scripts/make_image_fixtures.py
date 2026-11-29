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


def bmp():
    rgba = source()
    rgb = rgba.convert("RGB")
    save("bmp", "rgb.bmp", rgb)
    save("bmp", "rgba.bmp", rgba)
    save("bmp", "gray.bmp", rgb.convert("L"))
    save("bmp", "palette.bmp", rgb.quantize(32))
    save("bmp", "black-and-white.bmp", rgb.convert("1"))
    # A bitmap without its file header, as .dib files may be.
    directory = ROOT / "bmp"
    plain = (directory / "rgb.bmp").read_bytes()
    (directory / "headerless.dib").write_bytes(plain[14:])
    (directory / "headerless.dib.rgba").write_bytes((directory / "rgb.bmp.rgba").read_bytes())
    # Run-length encoded, which Pillow does not write: each row is runs of a
    # palette index.
    palette = [(0, 0, 0), (220, 40, 30), (30, 200, 60), (40, 60, 210)]
    rows = [[(x // 5 + y // 3) % 4 for x in range(WIDTH)] for y in range(HEIGHT)]
    data = bytearray()
    for row in reversed(rows):
        x = 0
        while x < WIDTH:
            run = 1
            while x + run < WIDTH and row[x + run] == row[x]:
                run += 1
            data += bytes((run, row[x]))
            x += run
        data += b"\x00\x00"
    data += b"\x00\x01"
    colors = b"".join(bytes((blue, green, red, 0)) for red, green, blue in palette)
    offset = 14 + 40 + len(colors)
    header = struct.pack("<2sIHHI", b"BM", offset + len(data), 0, 0, offset)
    info = struct.pack("<IiiHHIIiiII", 40, WIDTH, HEIGHT, 1, 8, 1, len(data), 0, 0, 4, 0)
    (directory / "runs.rle").write_bytes(header + info + colors + bytes(data))
    pixels = bytes(value for row in rows for index in row for value in (*palette[index], 255))
    (directory / "runs.rle.rgba").write_bytes(struct.pack("<II", WIDTH, HEIGHT) + pixels)


def tga():
    rgba = source()
    rgb = rgba.convert("RGB")
    images = {"rgb": rgb, "rgba": rgba, "gray": rgb.convert("L"), "palette": rgb.quantize(32)}
    for name, image in images.items():
        save("tga", f"{name}.tga", image)
        save("tga", f"{name}-rle.tga", image, compression="tga_rle")


def tif():
    rgba = source()
    rgb = rgba.convert("RGB")
    for name, compression in (
        ("raw", "raw"),
        ("lzw", "tiff_lzw"),
        ("deflate", "tiff_adobe_deflate"),
        ("packbits", "packbits"),
        ("jpeg", "jpeg"),
    ):
        save("tif", f"rgb-{name}.tif", rgb, compression=compression)
    save("tif", "rgba.tif", rgba, compression="tiff_lzw")
    save("tif", "gray.tif", rgb.convert("L"))
    save("tif", "palette.tif", rgb.quantize(32))
    save("tif", "cmyk.tif", rgb.convert("CMYK"))
    black = rgb.convert("1")
    save("tif", "fax-group3.tif", black, compression="group3")
    save("tif", "fax-group4.tif", black, compression="group4")
    # Sixteen bits are reduced to their high byte.
    values = [(x * 2749 + y * 977) % 65536 for y in range(HEIGHT) for x in range(WIDTH)]
    deep = Image.new("I;16", (WIDTH, HEIGHT))
    deep.putdata(values)
    high = Image.new("L", (WIDTH, HEIGHT))
    high.putdata([value >> 8 for value in values])
    save("tif", "gray16.tif", deep, expected=high.convert("RGBA"))
    # Of several pages, the first opens.
    pages = [rgb.rotate(180), rgb.convert("L").convert("RGB")]
    save("tif", "pages.tif", rgb, expected=rgb.convert("RGBA"), save_all=True, append_images=pages)
    upright = rgb.convert("RGBA").transpose(Image.Transpose.ROTATE_270)
    save("tif", "sideways.tif", rgb, expected=upright, tiffinfo={274: 6})
    # Floating point samples are refused: no reference pixels.
    (ROOT / "refused").mkdir(parents=True, exist_ok=True)
    rgb.convert("F").save(ROOT / "refused" / "float.tif")


def gif():
    rgb = source().convert("RGB")
    palette = rgb.quantize(32)
    save("gif", "static.gif", palette)
    save("gif", "interlaced.gif", palette, interlace=True)
    save("gif", "transparent.gif", palette, transparency=3)
    # Of an animation, the first frame opens.
    frames = [palette.rotate(angle) for angle in (0, 90, 180)]
    save("gif", "animated.gif", frames[0], save_all=True, append_images=frames[1:], duration=100, loop=0)


def apng():
    rgba = source()
    frames = [rgba, rgba.rotate(180), rgba.rotate(90)]
    save("png", "animated.png", rgba, expected=rgba, save_all=True, append_images=frames[1:], duration=100, loop=0)


FORMATS = {"png": png, "jpg": jpeg, "bmp": bmp, "tga": tga, "tif": tif, "gif": gif, "apng": apng}


if __name__ == "__main__":
    # The formats named, or all of them.
    for name in sys.argv[1:] or FORMATS:
        FORMATS[name]()
    print(sum(1 for path in ROOT.rglob("*") if path.suffix != ".rgba" and path.is_file()), "images")
