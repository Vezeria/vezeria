**This is an alpha.** Keep a copy of your originals: `Ctrl+S` overwrites the open file.

## New in 0.1.3

**Make flush is now Tidy shapes** (`R`). Click a shape that is almost right, and it corrects what you ticked:

- **Extra nodes:** removes the ones the drawing can do without, one at a time. The drawing stays the same.
- **Regular shapes:** a circle, ellipse, rectangle, polygon or line drawn by hand becomes exact.
- **Horizontal and vertical**, and **Parallel:** sides that are off by a few degrees are straightened.
- **Align to surroundings:** what Make flush did.

Each outline is corrected on its own: in a slice of cheese, the outside and every hole. Zigzag and wavy edges are kept. The result shows on the canvas before you click.

**Layers panel:** `Ctrl`+click adds one row, `Shift`+click takes everything up to it, as with files. The chosen rows now move together when you drag one, and whole layers can be chosen together too. Each row has a thumbnail of its contents alone, and pointing at it lights up the object on the canvas.

More SVG files open the way they should:

- **Gradients with an off-center light:** radial gradients keep their focal point (`fx`, `fy`), so highlights on buttons, faces and spheres stay in place. You can also move it yourself: *Light point* in the Gradient panel. It is kept in SVG and PDF.
- **Modern colors:** `light-dark()`, `oklch()`, `oklab()`, `lab()`, `lch()`, `hwb()` and `color(display-p3 …)` are read. A color Vezeria does not know no longer turns the shape black: the one written before it is used, as browsers do. Recent draw.io diagrams need this.
- **Dashed rounded rectangles:** the dashes start where the SVG standard says.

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
