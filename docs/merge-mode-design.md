# Cut and paste with soft edges: proposal

Status: **signed off by the project owner** on November 29, 2026, and merged, with the [limitations](#known-limitations) below. It was tried on the branch `feature/merge-mode`: On November 29, 2026 the project owner asked to see the whole proposal, with its automatic cases, in practice, to merge it or discard it afterwards. [What the branch does](#what-the-branch-does) is at the end.

## Problem

Select with feather or smoothed edges, **Cut**, add a layer, and **Paste**: a translucent halo appears around the piece. Cut leaves `a(1 − c)` of the opacity `a` of a pixel covered by `c`, and the piece holds `a·c`. The two add to `a`, but Normal combines them to less: 75% for an opaque pixel at 50%.

Confirmed on a file of the project owner's: in all partly covered pixels the two layers add to exactly 100%, and composite down to 75%. Moving pixels within one layer uses the same pair (`resample_over`); there the effect is read from the code and has not been reproduced.

## Decided against

| Alternative | Why not |
| --- | --- |
| Cut leaves in the source what is needed to recompose it | Removing content would leave the soft edge opaque, and moving the piece would leave an outline for good. Against the rule that coverage applies to editing |
| A separate command doing the same | The same outline once the layer moves |

## Proposal

Keep **Cut** and **Delete** as they are, and add the sum of opacities, as GIMP's [Merge mode](https://docs.gimp.org/3.0/en/gimp-concepts-layer-modes.html) and the *disjoint-over* operation of compositors do: the two are taken as parts of one original, which do not overlap.

### The operation

For a top pixel of opacity `t` (with the layer's) over a backdrop of opacity `b`:

- the result's opacity is `min(1, t + b)`;
- its color is `(Ct·t + Cb·min(b, 1 − t)) / min(1, t + b)`.

Where the sum passes 100%, the backdrop contributes only what the top leaves free, so the result changes without a jump, and over an opaque backdrop it equals Normal. GIMP's manual describes its own mode as giving the result of Normal past 100%; its formula there has not been checked.

A simulation on the owner's file, with colors weighted by opacity, gave pixels **equal to the original photograph** in all channels; Normal differs by up to 64 levels of opacity.

### Layer blend mode

A fifteenth mode, **Merge**, after the fourteen of Paint.NET, with its own compositing code in the core, since the library has no such kernel. It applies to the view, thumbnails, flattening, **Merge Down**, and export.

### Automatic use

| Case | Behavior |
| --- | --- |
| **Cut** with partly covered pixels, pasted into a new layer or into an empty one | That layer gets Merge, in the same history entry, with a message |
| Cut and pasted back **at the same place of the same layer** | The pixels are summed; no mode changes |
| **Move Selected Pixels** dropped where they were lifted | The pixels are summed, in the preview as in the commit |
| A selection without partly covered pixels, **Copy**, or an image from another program | As today |
| Anywhere else | As today |

The clipboard keeps, for what this program cut, that it was cut with partial coverage, from which layer, and where. An image that comes back from the system clipboard counts as that one only if its size and pixels are equal. The user can change the layer's mode at any time.

### PDN and Paint.NET

Paint.NET 5.2 has no such mode among its [blend modes](https://paint.net/doc/latest/BlendModes.html).

- A Merge layer is written as **Normal**, with an item of OpenPaintR's own on the layer that restores Merge when OpenPaintR reads the file.
- In Paint.NET the halo shows again. Paint.NET drops items of a layer, as it does those of a document.
- Saving a document with a Merge layer to PDN **warns** of this; merging it down stores plain pixels that both programs show alike. The warning does not keep the document unsaved.

## Limits

- **Layers below the source.** Merge adds to all that is below it. If layers under the source show through the hole, the result differs from the original; merging down onto the source restores it.
- The source layer's opacity below 100% or a mode other than Normal is not reproduced exactly.
- A piece moved over partly transparent content sums with it, which makes it more opaque than Normal would.
- Where opacities pass 100%, the sum depends on the order: merging down two Merge layers over a third **from the top first** can change the picture, since the middle layer then gives way to the top one before the bottom one does. Parts of one picture, as cuts leave them, never pass 100% and merge in any order.
- Rounding in 8 bits may leave a difference of one level on pixels that were already translucent.

## Delivery

| Step | Content | What you test |
| --- | --- | --- |
| 1 | Golden tests of the current compositing, cut, paste, and move; the operation and the Merge mode, chosen by hand | Your steps, setting the layer to Merge |
| 2 | The automatic cases | Your steps, with nothing to set |
| 3 | PDN storage, the warning, and a Paint.NET 5.2 trial | The file in Paint.NET |

The project owner chose to have the whole of it on a branch at once.

**Crates:** `core`, `codecs`, `engine`, `gui`, `cli`. **Rules:** B1, B4, C4, C5, C6, D1, D2, D6, E2, F1, F2, F3.

## Acceptance criteria

- For an opaque source, any coverage, both antialiasing modes, and feather 0 and 100: cut, paste into a new layer, and the composite equals the picture before the cut. For translucent sources it differs by at most one level.
- Merging that layer down gives the same pixels.
- Cut and paste at the same place, and a move dropped where it was lifted, leave the layer as it was; the preview equals the commit.
- Cut and Delete leave the same pixels as before.
- The fourteen modes composite the same bytes as before, and documents without a Merge layer are saved byte for byte as before.
- Each action makes one history entry, which undo and redo restore exactly.
- A PDN file with a Merge layer opens in OpenPaintR with it; Paint.NET 5.2 opens it with Normal, as the warning said.
- A cut is restored by one paste only; undone, it can be made again.
- A layer of edges takes more only while hidden and unchanged, and a PDN save that carries one warns of it.
- Text has keys in every bundled catalog.
- Compositing and drawing stay within the benchmark of today by no more than 5%, with numbers recorded. The global fill's full refresh exceeds this (+16.6%, 1.5 ms); the project owner **accepted** it on November 29, 2026.

## Decisions to confirm

| # | Question | Proposed |
| --- | --- | --- |
| 1 | Name of the mode | **Merge** |
| 2 | Automatic use as listed | Yes |
| 3 | PDN: write Normal, restore with an own item, and warn | Yes |
| 4 | Order: after step 2 of Color and metadata and the saving item | Yes |

## What the branch does

Changes made after the review of this proposal:

- The PDN storage is part of the first delivery: a Merge layer is written as Normal with an item of the layer. **Paint.NET 5.2 drops items of a layer**, as the [trial](color-metadata-trials.md#small-file) showed, so a file it saves again keeps Normal.
- The formula is exact for translucent sources too: what Cut leaves and takes adds to the opacity there was, for every opacity and coverage.
- The automatic cases require the layer cut from to be unchanged since the cut, visible, at 100%, and in Normal for a new layer; nothing visible under the hole or between it and the piece; and a paste committed without being moved. A moved paste shows and commits as before, so the preview changes as it leaves its place.
- Move Selected Pixels needed no summing: its commit at the starting place already changed nothing, and its preview now shows the same.
- `BlendMode::ALL` stays the fourteen modes of Paint.NET; the interface lists `CHOICES`.

- **Cut edge** (requested by the project owner after trying the branch and seeing the halo in Paint.NET 5.2): when a piece takes the Merge mode, the same history entry keeps its edge in **one hidden layer** directly under the layer cut from, shared by all the cuts of that layer. It holds only partly covered pixels, with the opacity that Normal lacks (all of it where the picture was opaque), so showing it in a program without the mode restores the picture while the pieces stay in place; hidden, the holes stay soft. It is made at the paste and not at the cut, so that removing content leaves no copy of it in the file, and it does not follow later edits. An item of the layer marks it, which a save by Paint.NET drops; the next cut then adds another. A paste back into the same layer needs none.
- **Overlapping cuts** of a layer also take the Merge mode: between that layer and the new piece may lie other Merge layers whose opacities, with it, add to no more than full.
- Where the layer limit leaves no room for the edge, the paste is done without it, with a message.
- Pasted layers are named as new layers are.

Changes made after the review of the code:

- A cut is restored by one paste only: a second one of a translucent picture would double it. Undoing the paste frees the cut again, but not after a paste into the layer cut from.
- The layer of edges is marked while hidden and as the program left it. Showing, painting, merging into, or copying it ends that, and the next cut adds another.
- A change to any layer while a paste is in progress makes it a plain paste.
- **Privacy:** the hidden layer holds the edge of what was cut even after the pieces are deleted. Saving to PDN warns of a hidden layer of edges that holds pixels, changed or not; deleting the layer removes them. The project owner chose the warning over removing edges with their pieces.

**Not done:** the offer to merge down when saving (only the warning, also after a direct save). Benchmark numbers are in the [roadmap](roadmap.md). The Paint.NET 5.2 trials were made by the project owner.

## Known limitations

Found by the last review and left as they are by the project owner's decision:

- **Undo does not restore the state of the layer of edges.** After showing it, or any other change to it, is undone, the layer is hidden and unchanged to the eye but no longer takes edges: the next cut adds a second hidden layer.
- **Moving the layer of edges does not end its state.** Moved under another layer, it takes the edges of cuts from that one.
- After Paint.NET saves a file, the layer of edges loses the item that names it: it still holds what was cut, and no warning is given.
- The save dialog examines hidden layers of edges on every frame, part of the [known bug](roadmap.md#known-bugs) about its repeated work.

