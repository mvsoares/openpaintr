# Adjustments and the operation registry

Status: **in progress**. The project owner approved starting phase 5 on November 29, 2026, alongside the open phase 4 items, with missing information resolved together as work proceeds. This note covers the roadmap's [Operation registry](roadmap.md#phase-5--plugin-engine-adjustments-effects-catalog-and-extensibility) and **5A — Adjustments** items. The registry's contract is in the [plugin architecture](plugin-architecture.md#7-operation-registry).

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
| 3 | Interface: menus, shortcuts, Repeat, the schema dialog, and previews as a session | Pending |
| 4 | Command line: listing and running entries | Pending |
| 5A-A | Pixel mappings: Black and White, Sepia, Posterize, Brightness / Contrast, Hue / Saturation, Exposure, Temperature / Tint | Pending |
| 5A-B | Reductions and neighborhoods: Auto-Level, Highlights / Shadows (its Radius needs a halo) | Pending |
| 5A-C | Native dialogs: Levels, Curves | Pending |

**Crates:** `engine` (registry, host, algorithms), `gui` (menus, shortcuts, Repeat, dialogs), `cli` (listing and running), and `core` only for shared pixel helpers. **Rules:** A1–A3, B1, B2, B4, C3–C7, D1, D2, D6, E1, E2, F2, F3.
