# Adjustments and the operation registry

Status: **Operation registry signed off on November 30, 2026; 5A — Adjustments in progress.** The project owner approved starting phase 5 on November 29, 2026, alongside the open phase 4 items, with missing information resolved together as work proceeds. This note covers the roadmap's [Operation registry](roadmap.md#phase-5--plugin-engine-adjustments-effects-catalog-and-extensibility) and **5A — Adjustments** items. The registry's contract is in the [plugin architecture](plugin-architecture.md#7-operation-registry).

## Paint.NET 5.2 inventory

Taken by the project owner from Paint.NET 5.2 on November 29, 2026. An entry without a dialog applies at once, as the missing ellipsis in its menu label shows.

| Order | Adjustment | Default shortcut | Dialog | Controls and defaults |
| --- | --- | --- | --- | --- |
| 1 | Auto-Level | Ctrl+Shift+L | None | — |
| 2 | Black and White | Ctrl+Shift+G | None | — |
| 3 | Brightness / Contrast | Ctrl+Shift+T | Schema | Brightness 0 (−100..100), Contrast 0 (−100..100) |
| 4 | Curves | Ctrl+Shift+M | Native | Transfer Map (Luminosity, RGB); control points on a grid; right-click removes a point; Reset |
| 5 | Exposure | — | Schema | One unlabeled slider, 0 (−200..200) |
| 6 | Highlights / Shadows | — | Schema | Highlights 0, Shadows 0, Clarity 0 (each −100..100); Radius 0.00..10.00, two decimals (default 1.25 in the first screenshot, 12 in the second trial: to confirm) |
| 7 | Hue / Saturation | Ctrl+Shift+U | Schema | Hue 0 (−180..180), Saturation 100 (0..200), Lightness 0 (−100..100) |
| 8 | Invert Alpha | Ctrl+Alt+I | None | — |
| 9 | Invert Colors | Ctrl+Shift+I | None | — |
| 10 | Levels | Ctrl+L | Native | Input 0–255 and output 0–255 with gamma 1.00; input and output histograms; R, G, B checkboxes; Auto; Reset |
| 11 | Posterize | Ctrl+Shift+P | Schema | Red, Green, Blue, Alpha 16 each (2..64), each with a checkbox; Linked on |
| 12 | Sepia | Ctrl+Shift+E | Schema | Intensity 50 (0..100) |
| 13 | Temperature / Tint | — | Schema | Temperature 0 (−100..100), Tint 0 (−100..100) |

Ranges come from the extremes the project owner set in each dialog; a range whose other end was not shown is taken as symmetric about a default that sits mid-slider. Every number field is an integer except Radius. Every schema control has a reset button beside its number field. Hue, Saturation, Lightness, Temperature, and Tint draw their slider tracks as gradients.

**Repeat** applies to adjustments as well as effects (confirmed by the project owner).

**Still to collect**, before the adjustment that needs it: Curves in RGB mode and its maximum number of points; the default of Radius; reference images for groups B and C.

### Adobe profile

Photoshop equivalents: Levels Ctrl+L, Curves Ctrl+M, Hue/Saturation Ctrl+U, Invert Ctrl+I, Black & White Ctrl+Alt+Shift+B, and Auto Tone Ctrl+Shift+L for Auto-Level. Invert Alpha has no Photoshop equivalent and no binding there, since Ctrl+Alt+I is Image Size.

## Decisions

- Adjustments work on the stored 8-bit values of the active layer, whatever its color profile, as in Paint.NET. They do not depend on step 3 of [Color and metadata](color-metadata-design.md).
- A result reaches the layer through the selection's coverage. Where coverage is full, or without a selection, the adjusted pixel is written exactly, so that the color under a transparent pixel survives (Invert Alpha twice restores the layer). Where it is partial, each pixel is interpolated between its original and adjusted values with premultiplied alpha (`tolerance::blend_covered` in Overwrite mode). Paint.NET 5.2 reference images will confirm or correct the partial case.
- The descriptor says whether an entry applies at once, opens the schema dialog, or opens a native dialog.

## Delivery

| Step | Content | State |
| --- | --- | --- |
| 1 | Registry, host, and the native Invert Colors and Invert Alpha in `openpaintr-engine` | Signed off on November 30, 2026 |
| 2 | Invert Colors through the Wasm path, outside the workspace (`prototypes/operation-registry`), with its [findings](plugin-architecture.md#75-invert-colors-prototype) in the plugin architecture | Signed off on November 30, 2026 |
| 3 | Interface: menus, shortcuts, Repeat, the schema dialog, and previews as a session ([details](#interface)) | Signed off on November 30, 2026 |
| 4 | Command line: `operations` lists the entries and their parameters, and `apply` runs one on every layer or on one, through `operations::apply_to_document` | Signed off on November 30, 2026 |
| 5A-A | Pixel mappings: Black and White, Sepia, Posterize, Brightness / Contrast, Exposure, Hue / Saturation ([algorithms](#algorithms-of-group-a)); Temperature / Tint | Six, with the refined Brightness / Contrast, signed off on November 30, 2026; Temperature / Tint pending |
| 5A-B | Reductions and neighborhoods: Auto-Level, Highlights / Shadows (its Radius needs a halo) | Pending |
| 5A-C | Native dialogs: Levels, Curves | Pending |
| 5A-D | Comparison on a real photograph with Paint.NET 5.2, for every implemented adjustment | Pending; requested by the project owner |

## Algorithms of group A

Derived on November 30, 2026 from 27 files at first that Paint.NET 5.2 (5.200.9810.35277) wrote from one source image. A second batch of 18 followed. The 30 behind the six adjustments below are in `tests/fixtures/adjustments` (the `-pdn52` files, beside `source.png`), and the tests compare every pixel with them; those of Temperature / Tint join them with that adjustment. *L* is Rec. 601 luma, 0.299 R + 0.587 G + 0.114 B, unrounded. Results round ties to even, as Paint.NET does, except the Brightness / Contrast shift, whose ties round down. Paint.NET computes in floating point on its graphics pipeline, so some pixels land one level apart; the tests allow that difference on the share of pixels measured. Hue / Saturation with one setting alone is the exception: see its row.

| Adjustment | Algorithm | Difference from Paint.NET 5.2 |
| --- | --- | --- |
| Black and White | gray *L*, alpha and the color of transparent pixels kept | ≤ 1 level on 0.2% of pixels |
| Sepia | G = *L*; R = 255 (*L*/255)^(1 − 0.4 t), B = 255 (*L*/255)^(1 + 0.4 t), *t* = intensity / 100; intensity 0 is Black and White, 50 the classic sepia | ≤ 1 level on 0.2–0.8% |
| Posterize | per channel, *k* = ⌊x n / 256⌋ and output ⌊255 k / (n − 1)⌋; an unchecked channel is kept; Linked only moves the dialog's controls together, so `--param linked` changes nothing on the command line | exact |
| Brightness / Contrast | one shift for the three channels: the luma *L* is stretched about 127.5, by *k* = 100 / (100 − c) after adding the brightness for a positive contrast, by *k* = (c + 100) / 100 before adding it for a negative one; the shift is the stretched luma minus *L*, ties rounded down; contrast 100 is black or white at round(*L*) + b < 128 | brightness and contrast 100 exact; otherwise ≤ 1 level on 0.1–0.52%, measured with brightness and contrast together as well |
| Exposure | each channel times 2^(value / 100) in linear sRGB; a fully transparent pixel becomes transparent black | exact at +200; ≤ 1 level on up to 1.2% |
| Hue / Saturation | in floating point and in this order: the hue turns in HSL; the color blends toward white (lightness > 0) or black by lightness / 100; each channel's distance from the HSL lightness (max + min) / 2 is scaled by s / 100 up to 100 and by 1 + 3 (s − 100) / 100 above; a fully transparent pixel becomes transparent black | exact at hue −180 and with all three together (hue 30, saturation 150, lightness 20); ≤ 1 level with one setting alone, on 4.7–43% of pixels: that difference is systematic, not rounding noise, so this model is not exactly what Paint.NET does for one setting; the comparison on a real photograph (5A-D) looks at it again |

Temperature / Tint multiplies red and blue by gains on the encoded values, green unchanged, but temperature and tint do not combine as separate gains; it waits for its own analysis.

### Brightness / Contrast refined

The formula signed off with the first five adjustments rounded the luma and centered the stretch on 128 for a positive contrast; with brightness and contrast together it differed from Paint.NET on 12% and 22% of pixels. The refined formula above replaced it on November 30, 2026. On the source image, brightness alone and contrast 100 are unchanged; contrast 50 changes 64 pixels and contrast −50 changes 15, each by one level. Against Paint.NET:

| Reference | Signed-off formula | Refined formula |
| --- | --- | --- |
| contrast 50 | 0.22% | 0.12% |
| contrast −50 | 0.37% | 0.35% |
| brightness 30, contrast 40 | 11.96% | 0.15% |
| brightness −30, contrast −40 | 22.14% | 0.52% |

## Interface

Step 3, in `openpaintr-gui` (`operation_ui.rs`, with the shortcut system in `shortcuts.rs`):

- **Menus.** **Adjustments** and **Effects** follow **Layers**, as in Paint.NET. Each lists the registry's entries of its kind: native entries in registry order, then a separator and the entries of packages, those with a category in its submenu. An entry with a dialog ends in an ellipsis. **Effects** starts with **Repeat**, named after the last entry applied.
- **Shortcuts.** The registry supplies an action for each entry that declares one (`OperationAction`); nothing in the interface lists adjustments or effects. Their bindings live in the same profiles and `shortcuts.json` as the commands, are checked for conflicts with them, appear in **Settings → Keyboard and Mouse Shortcuts**, and take their defaults only where a saved profile has not already used the key. **Repeat** is the command `effects.repeat` (Paint.NET `Ctrl+F`, Adobe `Ctrl+Alt+F`, Photoshop's Last Filter).
- **Repeat** applies the last entry again with its parameters, without a dialog, as one history entry.
- **Dialog.** An entry with parameters opens a dialog drawn from its schema: one control per parameter, each with a button that restores its default, and **Reset**, **OK**, and **Cancel**. Curves and Levels will draw their own dialogs in 5A-C.
- **Preview.** The entry being adjusted is a session (`ActiveSession::Operation`). One render runs at a time on a worker thread: a change of a parameter cancels it, and the latest parameters render once it has stopped. Each render works on the selection's area of a copy of the whole layer; the canvas recomposites only that area. **OK** commits the finished render as one history entry, or renders then if the latest parameters have not finished. **Cancel**, `Esc`, or closing or saving the document leaves the layer and history as they were.
- **Repeat** follows only entries whose descriptor allows it.
- **Shortcuts** of entries do not run while a dialog is open or a transform is in progress, as with commands. While the layers card has the keyboard they run like global commands, unless the card uses the key itself.

Not yet done: rendering visible tiles first, showing a render tile by tile as it progresses, and rendering into the area alone rather than a copy of the layer. They matter for slow effects and large images more than for adjustments, and belong with the plugin engine's previews, with benchmark numbers (rule F2).

**Crates:** `engine` (registry, host, algorithms), `gui` (menus, shortcuts, Repeat, dialogs), `cli` (listing and running), and `core` only for shared pixel helpers. **Rules:** A1–A3, B1, B2, B4, C3–C7, D1, D2, D6, E1, E2, F2, F3.
