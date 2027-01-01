**This is an alpha.** Keep a copy of your originals: `Ctrl+S` overwrites the open file.

## New in 0.1.7

**PDF and .ai files open** as objects you can edit, from *File > Open*, *Place* or by dropping them on the window:

- **Paths, strokes, gradients, patterns, clips, images, opacity and blend modes** become their Vezeria equivalents. CMYK and spot colors keep their values.
- **Illustrator layers** stay layers. In a PDF with more pages you choose which ones to open, and each becomes an artboard.
- **Text stays editable** when its font is installed. Otherwise it becomes outlines, and a message names the missing fonts.
- **Your file is not touched:** saving creates an SVG.

**Shape builder, rewritten.** It has two modes:

- **Remove lines:** click a piece of line, or drag across several. Each one disappears from one crossing to the next, and red shows what goes. Made for logos built from circles.
- **Merge regions:** drag across closed regions to make them one shape; `Alt` deletes them.

Curves stay exact, each drag is one step in the history, and you no longer need to select the shapes first. Before, every use recalculated the shapes and filled them with extra nodes, which could freeze the program.

## Also new since 0.1.5

**Color:**

- **HSB picker:** H, S and B as numbers, a larger picker in its own window, recent colors, and a button that copies the HEX code. The edge under the panel can be dragged to make it taller.
- **Color harmonies and palette generator**, in *Swatches*: eight schemes from the active color, adjustable on a wheel, and random palettes where you can lock the colors to keep. One click adds them to the swatches.
- **Patterns** have their own tab, between *Swatches* and *Gradient*.

**Eyedropper on images:** clicking a picture now takes the color under the cursor, with the magnifier, even when the picture is selected or locked. Before, nothing happened.

**Pen in perspective:** with the perspective grid on, new points line up with the earlier ones along the directions of the wall or the floor.

**Effects, *Repeat on a grid*:** rows and columns of a shape, with the gap between the copies. *Shift* moves each row or column by a constant step, for diagonals and slanted grids; *Alternate horizontally* or *vertically* moves every other line by half a step, like bricks. One column or one row works too, so this replaces *Repeat in a line*; documents that use it still open and stay editable.

Procedural graphs, *Document object* node:

- **Groups and networks** can be repeated too. They were missing from the list.
- **Copies look like the object:** they keep its colors, strokes, rotation and size. Before, only its outline was used, filled with the color of the graph, so a line gave nothing visible. *Color sequence* still recolors them.
- **The panel tells you** when no object is chosen yet.

Graphs made in 0.1.5 or earlier with a document object may change color: the copies now take the one of the object.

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
