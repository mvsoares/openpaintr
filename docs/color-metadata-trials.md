# Color and metadata: what can be preserved

Report of step 1 of the [approved design](color-metadata-design.md). Status: **step 1 signed off by the project owner**, who approved the six recommendations below. The [Paint.NET 5.2 trials](#paintnet-52-trial) are **done**: Paint.NET keeps EXIF items, the profile, and the resolution, and drops OpenPaintR's own items.

## What step 1 changed

- Golden tests pin the bytes every format writes for documents without metadata, and what a PDN file keeps through a save.
- The core has its own metadata model (`Metadata`: resolution, color profile, EXIF, XMP, and text), with size limits. Only PDN's resolution and profile and PNG's resolution fill it, as before. Copies of a document share it, so undo history holds no extra copies. A PDN file's blocks are kept as read, bounded by the limit on the file.
- No change of behavior.

## Trials

A script outside the repository took files with metadata, saved them with the current release (which dropped every added block), put the blocks into the result, and read it with Pillow. All 21 checks passed. The files of this table were **made for the trial**; photographs are below. No program other than Pillow read the results.

| Subject | Result |
| --- | --- |
| JPEG: EXIF, XMP, ICC, IPTC, other application segments, comments | Copied; the uncorrected ones byte for byte |
| EXIF corrections: orientation, dimensions, thumbnail | Changed where they are; the other data does not move. A larger thumbnail goes to the end of the block. The new thumbnail matched the saved picture |
| JPEG with further pictures (MPF) | Readable only after recomputing the positions in the MPF block |
| JPEG with data after the picture | Copied |
| PNG: profile, CICP, resolution, time, text, EXIF, private chunks | Inserted; profile, resolution, text, and EXIF read back |
| TIFF: descriptions, XMP, IPTC, profile, private tags | Written in a new directory appended to the file; the pixels are unchanged |
| TIFF: Exif and GPS directories | Moved into the file and read back |
| PDN | Paint.NET stores EXIF fields as items grouped by directory: a fixture saved by Paint.NET 5.2 holds one of the Exif directory. OpenPaintR keeps all items through a save |

### Phone photographs

Four JPEG photographs supplied by the project owner, from a phone, were saved with the current release, and the blocks were put back. They stay on the owner's computer and are not committed.

| Subject | Result |
| --- | --- |
| Today | Every EXIF value is lost, and the Display P3 profile of the one photograph that has it |
| EXIF, including location and maker notes | All 48 to 65 values of each photograph read back equal, except the corrected orientation and dimensions |
| Thumbnails, in three photographs | Replaced where they were, matching the saved picture; no byte outside the corrected fields changed. Two had to be turned, having been stored sideways like the picture |
| One photograph with **seven further pictures**: an HDR gain map, depth, and five masks, about 600 KB | All kept and read back identical after recomputing their positions |
| XMP, profile, and other application segments | Byte for byte |

The further pictures show the picture as taken. None of the photographs that has them is stored sideways; for one that is, they would be expected to need the same turn as the picture, which has not been tried.

## What cannot be kept as it is

| # | Case | Problem | Decision |
| --- | --- | --- | --- |
| 1 | Further pictures in a JPEG (HDR gain map, depth map) and data after it (video of a "motion photo") | They can be kept, but still show the **picture before editing**, including what was cropped or covered, and a gain map no longer lines up | Keep them, and warn when the picture changed |
| 2 | PNG chunks marked **unsafe to copy** that the program does not know | The PNG specification forbids copying them once the pixels changed | Keep them while the pixels are unchanged; afterwards, list them as lost before saving |
| 3 | The profile of a **CMYK** photograph | It describes CMYK pixels, and the file opens as RGB: writing it would give wrong colors | List it as lost; the original is not saved over |
| 4 | Segments that describe the encoding (JFIF, Adobe APP14) | Copied, they would misdescribe the new file | Replace them with those of the new file |
| 5 | Camera **maker notes** | Their layout is kept between JPEG and PNG. In TIFF the block moves, and offsets some makers store inside it would break | Keep the bytes, and warn when a TIFF is involved |
| 6 | The old thumbnail, once replaced by a larger one | Its bytes would remain inside the block | Overwrite them with zeros |

## Not yet tried

- Photographs from other cameras and phones, and further pictures in a photograph stored sideways.
- Extended XMP, thumbnails in TIFF, and the blocks of further TIFF pages.
- Whether Paint.NET 5.2 keeps an EXIF item holding Photoshop resources, and what it writes to JPEG from a large XMP packet stored as an EXIF item.

## Paint.NET 5.2 trial

`target/m/color-trials/metadata-trial.pdn` holds a Display P3 profile, 300 dpi, EXIF fields of three directories, XMP, IPTC, a private tag, and an item of OpenPaintR's own for the document and for the layer. Open it in Paint.NET 5.2, change something, save it under another name, and return that file: `python3 -I target/m/color-trials/readpdn.py <file>` lists what remained.

### Small file

The project owner changed it in **Paint.NET 5.2** (version 5.200.9810.35277) and saved it as `metadata-trial-net.pdn` on November 29, 2026.

| Subject | Result |
| --- | --- |
| 15 EXIF items of the IFD0, Exif, and GPS directories, among them XMP (tag 700), IPTC (33723), a maker note, a private tag, and the profile | All kept, with the same type and value; Paint.NET added the program's name |
| 300 dpi and the Display P3 profile | Kept, as `openpaintr info` reports them |
| OpenPaintR's own item of the document and of the layer | **Both dropped** |
| Pixels | 470 of 3072 differ, from the change made |
| Converted by OpenPaintR to JPEG | EXIF fields, profile, and resolution arrive; the XMP of tag 700 does not arrive **as XMP** |

An earlier returned file, `metadata-trial-output.pdn`, was first recorded as a pass. **That was wrong:** it was not saved by Paint.NET 5.2. It names version 5.112.9563.32325, which the library OpenPaintR uses writes, and its thumbnail lacks the chunks Paint.NET adds.

### Large items

`target/m/color-trials/metadata-large.pdn` was saved by OpenPaintR from a made-up 640 x 480 JPEG with an EXIF block of about 50 KB (a 30,000-byte maker note and a long comment), 40 KB of XMP, and 600,000 bytes after the picture. It held 13 EXIF items as Paint.NET stores them and four items of OpenPaintR's own. The project owner changed it in **Paint.NET 5.2** (version 5.200.9810.35277) and saved it on November 29, 2026.

| Subject | Result |
| --- | --- |
| The 13 EXIF items, among them the 30,000-byte maker note, the long comment, and GPS | All kept, with the same type and value; Paint.NET added the program's name and the color space |
| OpenPaintR's four items: the EXIF block, XMP, other blocks, and the mark of the source picture | **All dropped** |
| Converted by OpenPaintR to JPEG and PNG | The EXIF fields compared by Pillow are equal to the source's |
| XMP and the 600,000 bytes after the picture | **Lost** |

So what a file holds only in items of OpenPaintR's does not survive Paint.NET: XMP, IPTC, other blocks, data after the picture, and the exact EXIF block with its thumbnail. EXIF fields survive through Paint.NET's own items.

### Packets as EXIF items

`paintnet-packets-small.pdn` and `paintnet-packets-large.pdn` were saved by OpenPaintR from made-up JPEG files with EXIF, XMP, and IPTC inside Photoshop resources: small ones, and one with about 50 KB of EXIF, 40 KB of XMP, and data after the picture. The project owner changed each in **Paint.NET 5.2** (version 5.200.9810.35277) and saved it as PDN and as JPEG on November 29, 2026, with no errors.

| Subject | Result |
| --- | --- |
| PDN saved by Paint.NET | The EXIF items, XMP (340 and 40,240 bytes), and Photoshop resources are **kept** with the same type and value; OpenPaintR's own items are dropped |
| That PDN converted by OpenPaintR | XMP arrives in JPEG, PNG, and TIFF; Photoshop resources and their IPTC arrive in JPEG, and TIFF holds them in their tag. PNG, which has no place for them, reports the loss |
| JPEG saved by Paint.NET | EXIF fields, XMP, and Photoshop resources are written **inside the EXIF block**, as fields, not as segments of their own. In the large file the XMP and the 20,008-byte comment are **missing**, probably for the size limit of the block; which field makes way was not tried |

The last row is what Paint.NET writes, outside OpenPaintR. OpenPaintR keeps the fields of such a JPEG as EXIF, and does not read the XMP among them as XMP.
