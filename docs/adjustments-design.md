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
| 6 | Highlights / Shadows | — | Schema | Highlights 0, Shadows 0, Clarity 0 (each −100..100); Radius 1.25 (?..10.00, two decimals) |
| 7 | Hue / Saturation | Ctrl+Shift+U | Schema | Hue 0 (−180..180), Saturation 100 (0..200), Lightness 0 (−100..100) |
| 8 | Invert Alpha | Ctrl+Alt+I | None | — |
| 9 | Invert Colors | Ctrl+Shift+I | None | — |
| 10 | Levels | Ctrl+L | Native | Input 0–255 and output 0–255 with gamma 1.00; input and output histograms; R, G, B checkboxes; Auto; Reset |
| 11 | Posterize | Ctrl+Shift+P | Schema | Red, Green, Blue, Alpha 16 each (?..64), each with a checkbox; Linked on |
| 12 | Sepia | Ctrl+Shift+E | Schema | Intensity 50 (0..100) |
| 13 | Temperature / Tint | — | Schema | Temperature 0 (−100..100), Tint 0 (−100..100) |

Ranges come from the extremes the project owner set in each dialog; a range whose other end was not shown is taken as symmetric about a default that sits mid-slider. Every number field is an integer except Radius. Every schema control has a reset button beside its number field. Hue, Saturation, Lightness, Temperature, and Tint draw their slider tracks as gradients.

**Repeat** applies to adjustments as well as effects (confirmed by the project owner).

**Still to collect**, before the adjustment that needs it: the minimum of Radius and of Posterize; Curves in RGB mode and its maximum number of points; reference images for representative settings.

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
| 5A-A | Pixel mappings: Black and White, Sepia, Posterize, Brightness / Contrast, Hue / Saturation, Exposure, Temperature / Tint | Pending |
| 5A-B | Reductions and neighborhoods: Auto-Level, Highlights / Shadows (its Radius needs a halo) | Pending |
| 5A-C | Native dialogs: Levels, Curves | Pending |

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
