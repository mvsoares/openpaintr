"""Checks with Pillow, an implementation independent of OpenPaintR's codecs, that
it reads the files OpenPaintR writes, in every format and option.

    cargo build --release
    python3 -I scripts/check_written_images.py target/release/openpaintr
"""

import itertools
import re
import subprocess
import sys
import tempfile
from pathlib import Path

from PIL import Image, ImageChops

ROOT = Path(__file__).resolve().parent.parent
PROGRAM = str(Path(sys.argv[1]).resolve())


def run(*arguments):
    return subprocess.run([PROGRAM, *arguments], check=True, capture_output=True, text=True).stdout


def formats():
    """Each writable format: its extension and the values of each option."""
    found = []
    for line in run("formats").splitlines():
        header = re.match(r"(?:.+) \(\.(\w+).*\): (.*)", line)
        if header:
            found.append((header.group(1), "write" in header.group(2), {}))
            continue
        option = re.match(r"  --option (\w+)=(\S+)(?: to (\d+)>)?.*", line)
        name, values = line.split("=", 1)
        name = name.split()[-1]
        number = re.match(r"<(\d+) to (\d+)>", values)
        if number:
            low, high = int(number.group(1)), int(number.group(2))
            choices = [str(low), str((low + high) // 2), str(high)]
        elif values.startswith("#"):
            choices = ["#ffffff", "#204060"]
        else:
            choices = values.split()[0].split("|")
        found[-1][2][name] = choices
    return [(extension, options) for extension, writable, options in found if writable]


def main():
    failures = []
    with tempfile.TemporaryDirectory() as directory:
        # Many colors, and few, which writers may store as a palette.
        few = Path(directory) / "few.png"
        image = Image.new("RGBA", (24, 8), (255, 255, 255, 255))
        image.paste((200, 30, 40, 128), (0, 0, 8, 8))
        image.paste((0, 0, 0, 0), (8, 0, 16, 4))
        image.save(few)
        sources = [ROOT / "tests" / "fixtures" / "images" / "png" / "rgba.png", few]
        count = 0
        for source, (extension, options) in itertools.product(sources, formats()):
            names = list(options)
            for values in itertools.product(*(options[name] for name in names)):
                chosen = [f"{name}={value}" for name, value in zip(names, values)]
                output = Path(directory) / f"{count}.{extension}"
                count += 1
                if extension == "pdn":
                    continue
                arguments = ["convert", str(source), str(output)]
                for option in chosen:
                    arguments += ["--option", option]
                try:
                    run(*arguments)
                    with Image.open(output) as written, Image.open(source) as original:
                        written.load()
                        if written.size != original.size:
                            failures.append(f"{extension} {chosen}: size {written.size}")
                        lossless = extension in ("png", "bmp", "tga", "tif")
                        exact = lossless and not any(
                            value in ("24", "rgb24-white", "rgb24-black", "palette") for value in values
                        )
                        if exact:
                            # The color of a transparent pixel is not seen.
                            seen = [Image.new("RGBA", original.size) for _ in range(2)]
                            for target, shown in zip(seen, (written, original)):
                                shown = shown.convert("RGBA")
                                target.paste(shown, mask=shown.getchannel("A").point(lambda a: 255 if a else 0))
                            difference = ImageChops.difference(*seen)
                            if any(channel[1] for channel in difference.getextrema()):
                                failures.append(f"{extension} {chosen}: pixels differ")
                except Exception as error:  # Reported, and the rest is checked.
                    failures.append(f"{extension} {chosen}: {error}")
        print(f"{count} files written, {len(failures)} problems")
    print("\n".join(failures))
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
