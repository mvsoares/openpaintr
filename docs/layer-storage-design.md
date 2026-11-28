# Layer storage: design note for architecture plan item 6.1

Status: **option A approved by the project owner.** [Item 6.1](architecture-improvement-plan.md#61-copy-on-write-layers) now describes it; the rest of this note records the evaluation.

## Goal

Item 6.1 first proposed layers cut into shared, copy-on-write tiles of 64 × 64 pixels, to make snapshots and history cheap and to prepare the plugin engine of phase 5.

## What the code does today

- Each layer is one contiguous `Vec<Pixel>`. About 20 places in the engine and the interface read a whole layer as a slice (`Document::layer_pixels`): previews, rasterizer commits, sampling, copy, transforms, thumbnails, and the codecs.
- The history stores a stroke as changed pixels (16 bytes each) when they are sparse in their rectangle, as the rectangle (4 bytes per pixel) when dense, and exchanges the whole layer when the rectangle covers at least 90% of the canvas (items 3.1 to 3.3).
- The Clone Stamp already samples without copying the layer (item 3.4).
- The save dialog copies the document before encoding it. Saving in the background (item 6.3) would need such a copy too.

## Measurements

A temporary program, not committed, on the development machine (24 threads): 2560 × 1440, 8 layers in Normal mode at partial opacity, median of 15 runs, two rounds. Synthetic pixels. Storage other than contiguous cuts each layer into separately allocated blocks; a *band* is as wide as the layer.

| Storage | Composite all layers (ms) | Copy one layer into a contiguous buffer (ms) | Snapshot one layer (ms) |
| --- | --- | --- | --- |
| Contiguous (today) | 2.9 | 0 to borrow | 0.57 to 0.61 (full copy) |
| Tiles 32 × 32 | 4.3 to 4.4 | 3.2 | 0.026 |
| Tiles 64 × 64 | 3.8 to 4.4 | 3.1 to 3.2 | 0.007 |
| Tiles 128 × 128 | 3.3 to 3.4 | 0.55 to 0.58 | 0.002 |
| Tiles 256 × 256 | 3.2 | 0.56 | 0.001 |
| Bands of 64 rows | 3.1 to 3.3 | 0.60 to 0.63 | 0.0002 |

Undo memory in KiB for one stroke (round brush, radius 10; `wide` has radius 100):

| Stroke | Today | Tiles 32 | Tiles 64 | Tiles 128 | Tiles 256 | Bands of 64 rows |
| --- | --- | --- | --- | --- | --- | --- |
| One dab | 2 | 4 | 16 | 64 | 256 | 640 |
| Short (200 × 120) | 80 | 64 | 144 | 320 | 1024 | 1920 |
| Long diagonal | 900 | 692 | 1200 | 2176 | 4096 | 14080 |
| Wide horizontal | 1806 | 2272 | 2368 | 3648 | 5120 | 2560 |

"Today" is computed from the history's rules for the same pixels. Writing the pixels, including the copy of the blocks they touch, took at most 2.6 ms in every case, almost all of it the writes of the widest stroke.

## What the numbers say

1. **Tiles would not reduce the memory of brush history.** Today's sparse and rectangle storage is smaller than tiles of 64 × 64 and up for all four strokes; only 32 × 32 tiles beat it, on two of them. With 64 × 64 tiles, meeting the item's acceptance, "undo memory equals the changed tiles", would use more memory than today.
2. **Tiles cost compositing and reading.** With 64 × 64 tiles, compositing was 30 to 50% slower, and every operation that needs a contiguous layer would gain about 3 ms on this canvas, unless rewritten to work tile by tile. The item also requires benchmarks no worse than after Stage 4.
3. **The benchmark does not confirm 64 × 64** (decision 8). 128 × 128 composites 10 to 20% slower than contiguous storage and assembles a layer as fast as a copy, with larger history entries. Why 64 assembles five times slower than 128 was not investigated.
4. **Where sharing helps** is elsewhere: snapshots for saving, duplicated layers, and layers that are empty or mostly empty. A layer of this canvas takes 14 MiB whatever it holds.

## Options

| | A. Shared whole layers | B. Tiles of 128 × 128 | C. Tiles of 64 × 64, as planned |
| --- | --- | --- | --- |
| Storage | `Arc<Vec<Pixel>>` per layer, copied on the first write after sharing | `Vec<Arc<Tile>>` | `Vec<Arc<Tile>>` |
| Snapshot for saving | Nearly free; each layer edited meanwhile is copied once (0.6 ms, 14 MiB) | Nearly free | Nearly free |
| Duplicated and new layers | Share memory until edited; all empty layers share one buffer | Share the unchanged tiles | Share the unchanged tiles |
| Mostly empty layers | No saving once painted on | Large saving | Largest saving |
| Contiguous reads and compositing | Unchanged | Rewritten per tile; compositing 10 to 20% slower | Rewritten per tile; compositing 30 to 50% slower |
| History | Unchanged | Replaced by tile snapshots; larger for strokes | Replaced by tile snapshots |
| Size of the change | Small, inside the core | Large: core, engine, interface, codecs | Large |

## Recommendation

**Option A now.** It gives item 6.3 its cheap snapshot and removes the memory of duplicated and empty layers, with no change to how pixels are read, so nothing gets slower. It does not close the door to tiles: the region accessors from item 5.4 stay the way to migrate.

**Reconsider tiles in phase 5**, if plugins or large canvases show a need that option A does not meet, such as many sparsely painted layers. Plugin tiles of 256 × 256 with halos are copies, and can be cut from either storage.

Option A changes the item: its acceptance would become

- a document snapshot costs less than 0.1 ms and copies no pixels;
- a duplicated layer and any number of empty layers add no pixel memory until edited;
- history memory and benchmarks are no worse than after Stage 4.

## Plan for option A

1. Golden tests that pin undo and redo across snapshots, layer duplication, and saving (rule F1); the existing history, preview, pixel, and tool golden tests stay unchanged. Benchmark numbers before the change (rule F2).
2. Shared layer buffers in the core, with fallible copying on write, so that running out of memory stays an error. History memory accounting counts every buffer it holds in full, shared or not: counting a shared buffer once could leave it uncounted after the layer sharing it is edited (rule C4). The history therefore reaches its budget no later than before.
3. Snapshots in the save dialog; numbers after the change in the roadmap.

Empty layers created in OpenPaintR share a buffer. Empty layers read from a file keep their own.

## Decision

Option A.
