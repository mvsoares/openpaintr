# Common formats: proposal

Status: **implemented and signed off by the project owner** (the Paint.NET 5.2 check is not recorded); [what differs](#what-differs-from-this-design) is at the end. Approved by the project owner, with the recommended answers to the four questions below and one addition: an **About** menu item opening a **Credits** window, which describes what OpenPaintR uses, lists the licenses involved, and links to them in the web browser (part of step 1, with the license entries).

The roadmap's [Common formats](roadmap.md#phase-4--color-formats-desktop-integration-and-performance) item adds JPEG, BMP, GIF, TGA, and TIFF, completes the PNG options, and defines how animations are handled. Each format becomes a codec in the [format registry](codec-design.md).

## Libraries evaluated

| | **JFLib** (`jflib-img-*` 0.2.1) | **`image`** 0.25.10 |
| --- | --- | --- |
| Relation to the project | Already provides PDN, the blend kernels, and the rasterizer | Already reads pasted PNG and JPEG files in the interface |
| Maturity | **First released three weeks ago** (0.1.0), one source; 0.2.1 fixed a case that kept the JPEG decoder busy for minutes | Long established and widely used |
| `unsafe` in the codec crates | None | In its JPEG decoder (`zune-jpeg`) and a few places elsewhere |
| Licenses | JPEG (`IJG`) and TIFF (`libtiff`) are **not allowed** by [`deny.toml`](../deny.toml) today | All allowed |
| Interface | The same for every format: limits, cancel flag, metadata record | Limits and metadata; no cancel flag |

### What was measured

A separate program, not committed, on the development machine. Reference files and expected pixels came from Pillow (libjpeg and libtiff), an independent implementation.

**Reading 42 reference files**

| | JFLib | `image` |
| --- | --- | --- |
| Lossless files | Identical, with the exceptions below | Identical, with the exceptions below |
| JPEG | Identical to libjpeg | Differs by up to 4 levels |
| Not read | Nothing | TIFF with a palette; black and white TIFF in CCITT group 3; floating point TIFF |
| Wrong or incomplete | Does not apply the TIFF orientation tag (it reports it). Floating point TIFF with values up to 255 comes out white. A palette TIFF differs by 1 level | Applies no orientation (it reports it) |

Both reduce 16-bit samples to within one level of the expected value.

**Damaged files.** About 6 million randomly altered files per library, under a memory limit, built from small reference files: **no crash, no panic, and no case over one second** in either. Peak memory was 459 MiB (JFLib, JPEG) and 292 MiB (`image`, JPEG), both within the pixel limit. JFLib accepts more damaged files, most of all GIF. This is random alteration, not coverage-guided fuzzing, so it does not prove the absence of defects.

**Headers claiming huge images** were refused by both in a few milliseconds without allocating. JFLib stopped when the cancel flag was already set; stopping midway was not tested.

**Writing**, read back with Pillow. Lossless formats were exact in both, with transparency kept where the format has it. Times for 2560 × 1440, one core, indicative:

| Format | Read, ms (JFLib / `image`) | Write, ms | Size written, KiB | Quality, PSNR |
| --- | --- | --- | --- | --- |
| JPEG, quality 90 | `13.6` / `8.9` | `20` / `52` | 376 / 419 | `42.5` / `42.6` dB |
| BMP | `4.5` / `6.2` | `7` / `4` | 10800 / 14400 | exact |
| GIF | `5.1` / `10.7` | `64` / `1943` | 1218 / 500 | `33.8` / `27.8` dB |
| TGA | `14.3` / `10.1` | `10` / `25` | 14400 / 14927 | exact |
| TIFF | `25.1` / `65.4` | `58` / `8` | 3295 / 14400 | exact |

The sizes and times of writing reflect each library's defaults, such as no TIFF compression in `image`.

## Recommendation: JFLib

It read every reference file, agrees with libjpeg, writes smaller or better files in most cases, needs one adapter shape for five formats, supports cancellation, and has no `unsafe` code. The project already depends on it for its main format.

The risk is its age. To contain it:

- pin the exact version, and update only with the format tests passing;
- keep the reference files and a repeatable damaged-file test in the repository, run by CI;
- a codec is one module in the registry, so a format can move to another library without touching anything else.

If you prefer maturity over coverage, `image` is the alternative: no license changes, but no palette or group 3 TIFF, weaker GIF writing, and no cancellation.

## Behavior of each format

Resolution is read and written where the library allows it, to be confirmed for each format. Color profiles and EXIF data stay with the **Color and metadata** item, except the orientation, which is applied when reading so that photos open upright.

| Format | Opens | Saves (export) with options | Reported as lost |
| --- | --- | --- | --- |
| JPEG (`.jpg`, `.jpeg`, `.jpe`, `.jfif`) | RGB, gray, CMYK, progressive; orientation applied | Quality 1 to 100 (default 90); chroma 4:2:0 or 4:4:4; background color behind transparency (default white) | Layers, transparency, image detail |
| BMP (`.bmp`, `.dib`, `.rle`) | All variants the library reads, including RLE | 32 or 24 bits; background color for 24 | Layers; transparency with 24 bits |
| TGA (`.tga`) | Recognized by extension, having no signature | 32 or 24 bits; RLE | Layers; transparency with 24 bits |
| TIFF (`.tif`, `.tiff`) | The first page; orientation applied; floating point refused until high bit depths exist | Compression: none, LZW, Deflate, PackBits | Layers; when reading, other pages and bit depth |
| GIF (`.gif`) | The first frame | Dithering level; transparency threshold | Layers, colors, partial transparency; when reading, animation |
| PNG | As today; animated PNG as in question 3 | Today's options, plus 8-bit palette | As today |

Shared changes:

- What a file loses **when opened** (frames, pages, bit depth) is shown to the user and printed by the command line.
- The clipboard reads copied files through the registry, and the interface drops the `image` dependency.
- Frames as layers, choosing a page, and writing animations or several pages are **not** included: JFLib reads only a GIF's first frame.

## Delivery

| Step | Content |
| --- | --- |
| 1 | Reference files and expected pixels, the damaged-file test, losses on opening, the license entries, and the About item with its Credits window |
| 2 | JPEG, and the clipboard through the registry |
| 3 | BMP and TGA |
| 4 | TIFF |
| 5 | GIF, PNG palette, and animated PNG |

Each step is offered for testing on its own.

**Crates:** `codecs`, `core` (losses and any pixel conversion), `engine`, `gui`, `cli`. **Rules:** A3, A4, B1, D1, D2, D4, D7, E2, F1, F3.

**Acceptance criteria**

- Every format opens its reference files with the expected pixels, within a stated tolerance for lossy ones, and saves files that another implementation reads back correctly.
- Damaged and oversized files are refused with an error, never a crash, within the limits.
- Each save option changes the file as described, and each loss is listed before saving.
- No change to the interface or command line beyond showing losses on opening.
- Files written by OpenPaintR open correctly in Paint.NET 5.2 (checked by the project owner on Windows), and the roadmap records the support matrix.

## Dependencies and licenses to approve

- In `openpaintr-codecs`: `jflib-gfx`, `jflib-img-core`, `jflib-img-jpeg`, `jflib-img-bmp`, `jflib-img-gif`, `jflib-img-tga`, and `jflib-img-tiff`, all at exactly 0.2.1.
- In `deny.toml`, exceptions only for these two crates: `IJG` for `jflib-img-jpeg` and `libtiff` for `jflib-img-tiff`. Both are permissive licenses that require their notices to accompany distributions; the IJG license also requires stating that the software is based in part on the work of the Independent JPEG Group. A third-party notices file would hold them.

## Decisions

| # | Question | Decision |
| --- | --- | --- |
| 1 | JFLib or `image`? | JFLib, pinned, with the safeguards above |
| 2 | Allow the `IJG` and `libtiff` licenses for those two crates, with a notices file? | Yes, if the answer to 1 is JFLib |
| 3 | An animated PNG is refused today. Open its first image with a warning, like GIF? | Yes |
| 4 | Is the per-format behavior and the delivery order acceptable? | Yes |

## Save As in every format

Added at the project owner's request, replacing the split between **Save** for PDN and **Export** for the rest:

- **Save As** offers every writable format, those that keep documents first, and proposes the current file's format.
- A save keeps the document if the file holds what it has. Lossy compression does not count; layers, layer properties, transparency, colors beyond a palette, and resolution do, but only when the document has them. Otherwise the document stays unsaved, the interface says so, and closing offers to save it as PDN.
- **Save** writes at once to a project file, or to another format saved from here that still keeps the document. Otherwise it shows the options and losses and asks to confirm the replacement.
- An opened file is the document's file when it keeps documents, or when its extension matches its contents and nothing was left out in opening it.
- **Export** is unchanged: a copy, with no effect on the document.

## What differs from this design

- The command for exporting is named **Export…**, since it now covers several formats. The command line no longer lists the accepted extensions when an output has another one; it points to `openpaintr formats`.
- Bitmaps without their file header (`.dib`) are completed by OpenPaintR, because the library does not read them.
- The libraries' own defaults apply to TIFF output with few colors, which is stored with a palette; transparency is kept.
- Pasted JPEG files now follow their orientation.
- A PNG saved with a palette keeps only opaque and transparent colors, even when the image has few colors.
- Damaged files are tested with 3,000 fixed alterations of the reference files for each format, not with coverage-guided fuzzing.

