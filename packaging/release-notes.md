**This is an alpha.** Keep a copy of your originals: `Ctrl+S` overwrites the open file.

## New in 0.1.5

- **Tidy shapes, new *Standardize* checkbox:** for logos, icons and letters traced by hand. It rebuilds the drawing with straight lines and true circular arcs, and restores the symmetry, tangents, equal radii, even stroke widths and shared centers it finds. If the logo is made of several shapes, select or group them first. It measures how thick the strokes are and makes equal the ones that were meant to be, keeps small details, and looks at where you clicked a corner and where you drew a curve. It does not recognize existing logos, and it cannot guess details you did not draw. Off by default.
- **Blend, networks and holes:** a shared-edge network keeps its regions along the way, each one fading to the color it meets on the other side. A hole with no counterpart closes up, and two holes that meet one merge into it. When the number of parts changes, the shape stays one soft mass that splits, or comes together, like a drop. When the other shape has a freeform gradient, the borders between regions melt and their colors become points of the gradient.
- **Blend, also fixed:** procedural graphs can be blended, open filled shapes no longer collapse halfway, and gradients of different kinds cross-fade smoothly.
- **Open paths made of a single curve** now show their fill.
- **Morph: one in-between shape** (right-click two shapes): the new shape appears with a slider under it that sets which of the two it looks like more. *Accept* keeps it, a click elsewhere brings the two shapes back.
- **Open recent:** the last ten documents, in the *File* menu.
- **Paste images:** a screenshot or a picture copied from another program, with `Ctrl+V`. If it is larger than the page, it is reduced to fit.
- **Split into separate paths** keeps the holes of each shape. *Split the holes*, in the right-click menu, detaches them.
- **Icons with open outlines:** many SVG icons do not say that their outlines are closed. They now open as closed shapes, so *Standardize* and the other tools work on them.
- **Star:** `Alt` keeps it upright while you draw.
- **Pen, more precise:** a mark shows where the point will land before you click: on a point, a center, a middle, a crossing, an edge, or in line with the points already placed. When more targets are close, the order is always the same: points, guides, edges, alignment, grid. Handles snap too.
- **Changed keys while drawing:** `Shift` is now 15° steps (it was 45°), `Ctrl` only suspends snapping, and with the Pen `Alt` goes straight on along the tangent. Hold `Alt`, or tap it once and click: on Linux desktops where `Alt`+click moves the window, tapping always works.
- **Knife, rebuilt:** a cut goes from one edge to another. A red dot shows where it starts, a red line shows the cut, and a click makes it; dragging works too. `Shift` keeps the line at fixed angles. Curves stay exactly as they were and the pieces fit together with no gap. Cutting from the outside of a ring to its hole opens it.
- **Perspective grid, rebuilt:** two views, *Outer corner* (a building from outside) and *Inner corner* (a room from inside). With the tool active, double-click or right-click a shape and choose *Put in perspective*; do it again to move it to the other wall or the floor, or to take it out. Dragging slides it along the wall, and its edges snap to the grid and to the other shapes there, with the same magnet as the normal grid (hold `Ctrl` to suspend it). Moving the grid takes everything with it. *Properties* shows the side and X, Y, Z. Shapes and text only: convert networks and charts to paths first.
- **Disconnect:** with the Node tool, choose two nodes that already share a segment and *Connect* becomes *Disconnect* (`Ctrl+J`). It works on networks and on paths.
- **Networks, Delete:** with the Node tool, deleting a region now removes it together with the edges nobody else uses, instead of leaving empty outlines. Use *None* in the Color panel to only clear its color.

Coming from 0.1.0? Download it by hand this time: that version cannot update itself.

| System | File | Status |
|---|---|---|
| Windows 10 and 11 | `vezeria-windows-x64.zip` | runs on Windows 11 |
| macOS, Apple Silicon | `vezeria-macos-arm64.zip` | not yet verified |
| macOS, Intel | `vezeria-macos-x64.zip` | not yet verified |
| Linux | `vezeria-linux-x64.tar.gz` | runs on X11 |

The files are not signed, so Windows and macOS warn that the developer is unknown:

- **Windows:** choose *More info*, then *Run anyway*.
- **macOS:** open *System Settings > Privacy & Security* and choose *Open Anyway*.

To place videos in a document you need [ffmpeg](https://ffmpeg.org). On Windows: `winget install ffmpeg`.

Something is wrong? [Open an issue](https://github.com/vezeria/vezeria/issues/new/choose). `SHA256SUMS.txt` lets you check the downloads.
