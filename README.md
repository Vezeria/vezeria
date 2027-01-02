# Vezeria

A free, open-source SVG editor written in Rust, with a dark, panel-based interface and a GPU canvas. MIT license.

![Vezeria with the demo document open](assets/screenshot.png)

https://github.com/user-attachments/assets/9efa055c-131b-4a06-b125-8eddacdf6d23

> **Alpha, version 0.1.** Keep a copy of your originals: `Ctrl+S` overwrites the open file.

## What makes it different

1. **You draw roughly, it tidies up.** Sketch a wobbly hexagon with some holes, click it, and the hexagon becomes regular while every hole becomes a real circle. You choose what it may fix, and you see the result before you click.
2. **Neighboring shapes share the same edge.** Move the border between two colors and both sides follow, so no gaps appear.
3. **You decide who goes on top at each crossing.** Two ribbons can weave over and under each other without cutting anything.
4. **Your drawing remembers its versions.** Try an idea in a separate branch, compare the two, then merge them. It is all saved inside the SVG file.

There is much more under [Features](#features): native CMYK and spot colors, diffusion curves, rich text, charts linked to a spreadsheet, and a right-click menu that previews each command on your drawing.

**About AI:** it wrote most of the code. The ideas, the design choices and the hands-on testing on Windows are by its human author. More under [How it was made](#how-it-was-made).

**You can help:** if you have a Mac, tell us if it runs. [Other ways to help](#contributing).

- [Download](#download)
- [Build it yourself](#build-it-yourself)
- [Features](#features)
- [Keyboard shortcuts](#keyboard-shortcuts)
- [Command line](#command-line)
- [Files and compatibility](#files-and-compatibility)
- [Known limits](#known-limits)
- [Translations](#translations)
- [Contributing](#contributing)
- [Development](#development)
- [How it was made](#how-it-was-made)

## Download

Get the latest version from the [Releases page](https://github.com/vezeria/vezeria/releases) or from [www.vezeria.com](https://www.vezeria.com). It is about 12 to 14 MB, depending on the system. The files are not signed yet, so
Windows and macOS warn that the developer is unknown.

- **Windows:** extract the zip, open `vezeria.exe`, choose *More info*, then *Run anyway*.
- **macOS:** extract the zip, open Vezeria, then choose *Open Anyway* in *System Settings > Privacy & Security*.
- **Linux:** extract the archive and run `./vezeria`.

## Updates

Once a day, at startup, Vezeria asks GitHub for the number of the latest version. If there is a newer one, a notice appears at the top right. On Windows and Linux *Update now* downloads it from GitHub, checks its SHA-256 and replaces the program you are using, in the same folder; it takes effect at the next start. On macOS, or if the folder cannot be written, the notice opens vezeria.com. Nothing is downloaded or installed until you ask, and nothing about you or your drawings is sent; as with any website, GitHub sees your IP address.
To turn it off, clear *Help > Check at startup*. Without a connection the program works as usual.

## Build it yourself

1. Install Rust from https://rustup.rs. Version 1.92 or later is required; if you already have Rust, run `rustup update`.
   - Windows: also accept the "C++ Build Tools" offered by the installer.
   - macOS: `xcode-select --install`
   - Linux (Debian/Ubuntu): `sudo apt install build-essential`
2. Open a terminal in this folder and run:

```
cargo run --release
```

The first build needs an Internet connection to download the libraries. The program ends up in
`target/release/vezeria` (`vezeria.exe` on Windows).

To try the 20 examples shown above, run `cargo run --release -- --demo` or use File > Open the demo.
Each example has a caption that says what to try.

A graphics card with OpenGL 3.3 or OpenGL ES 3.0 is required. On Linux, the Open and Save dialogs use
`xdg-desktop-portal` or `zenity`; if they do not appear, install one of the two.

| System | Status |
|---|---|
| Windows 11 | runs on a real graphics card |
| Linux (X11) | runs, tested with a software GPU |
| macOS, Linux (Wayland) | supported in the code, not yet verified |

## Features

### Drawing and paths

- **Shapes:** rectangle, ellipse, arcs and pie slices, star, polygon, spiral, line. Shapes stay editable.
- **Freehand:** pen, pencil and seven vector brushes (calligraphic, taper, ink, charcoal, dots, leaves, chain).
- **Graphics pen:** the brush follows pressure and tilt, and the back of the pen erases. Windows only for now.
- **Node editing:** select nodes with a rectangle or a lasso, even across several paths. Smooth, corner and G2 continuity, with a curvature comb.
- **Continue and join:** start the pen on an end point to continue a path; finish on another path to join them.
- **Locked angles:** hold `Shift` while drawing to move in steps of 15°. The angle is shown. With the Pen, `Alt` goes straight on along the tangent of the last point: hold it, or tap it once and click (on Linux, when `Alt`+click moves the window).
- **Boolean operations:** union, difference, intersection, exclusion, divide, trim, plus a vector eraser, and a knife that cuts from edge to edge, with a red line that shows the cut before you click. Right-click a shape to unite it with everything on top of it, or to punch it with all of it, in one click.
- **Corner radius:** on any path, star, pie slice or text, for all corners or only convex or concave ones. Set it to 0 to get the original back.
- **Path commands:** simplify, smooth, reverse, combine, break apart, convert to path, expand appearance.
- **Shape builder:** draw with overlapping circles and lines, then drag across the pieces you do not need: each one disappears from crossing to crossing, and the curves that stay are not redrawn. It can also merge closed regions into one shape.
- **Shared-edge networks:** neighboring regions share one edge, so moving it leaves no gaps. Connect two nodes to split a region, or disconnect them to merge it back, merge nodes into one, delete a node to reconnect its neighbors, and give each region its own color. Union, difference, intersection, exclusion, divide, trim, the shape builder, the knife and the eraser work on networks too: the result is still a network, with its colors and shared edges.

### Color and appearance

- **Color models:** HSB, RGB, native CMYK and spot colors, in RGB or CMYK documents.
- **Harmonies and palettes:** complementary, analogous, triadic and other schemes on a color wheel, and a palette generator that keeps the colors you lock. Save them as swatches.
- **Gradients:** linear, radial (with a movable light point), conic, freeform points and diffusion curves.
- **Patterns:** vector patterns for fills, strokes, words and chart parts. Edit one and every use updates.
- **Strokes:** multiple fills and strokes per object; inside, centered or outside alignment; variable width; dashes; six arrowheads.
- **Bucket:** colors an area enclosed by separate lines, and can ignore small gaps.
- **Eyedropper:** picks from the canvas with a magnifier, and keeps CMYK and spot colors when it picks an object.
- **Select by color:** selects every object with the same fill, with adjustable tolerance.
- **Blending:** 16 blend modes, opacity, blur, drop shadow and soft shadow.

### Text

- **Mixed styles:** font, size, weight, color, superscript and subscript for single letters, selected on the canvas.
- **Vertical text:** columns from right to left or left to right, with upright, sideways or automatic letters.
- **World scripts:** ligatures, right-to-left Arabic and Hebrew inside other languages, line breaking for Chinese and Japanese, automatic fallback fonts.
- **Text boxes and text on a path.**

### Effects

- **Live effects:** offset, round corners, roughen, zigzag, twist, arc, wave, mirror, repeat on a grid (rows, columns, diagonals, bricks) or in a circle, perspective. Values stay editable.
- **Depth:** 3D extrusion, a 2.5D fold with a visible back side, and a perspective grid with two walls and a floor, seen from outside (a building) or from inside (a room). Double-click a shape to put it in perspective: it slides along its wall, snaps to the grid and to the other shapes there, and follows the grid when you move it. X, Y and Z in Properties.
- **Live blend (morph):** intermediate steps between two shapes, including their nodes and any kind of gradient. Shared-edge networks keep their regions, holes close, open or merge, and a shape that becomes several splits like a drop. Right-click two shapes to get a single one in between, with a slider for which it resembles more. Groups work too: they are treated as networks.
- **Local weave:** choose which object passes on top at each crossing.

### Arranging

- **Right-click menu with live preview:** hover over a command to see its result, click to apply it.
- **Align and distribute,** including optical alignment, which estimates visual weight.
- **Along a line:** spaces objects evenly along a path, and can turn each one to follow it.
- **Decorate:** fills shapes with copies of other objects, on a regular grid or scattered as if placed by hand, with adjustable density and random color and rotation.
- **Snapping:** points and centers, guides, edges and curves, alignment and grid, each one optional and always in that order. The Pen shows where the point will land before you click, and lines up with the points already placed.
- **Tidy shapes:** click a shape that is almost right and it becomes right. Checkboxes decide what to correct: nodes the drawing can do without, hand-drawn circles, rectangles and polygons, sides almost horizontal or vertical, sides almost parallel, points that almost touch other shapes. Each outline of a shape, holes included, is corrected on its own. *Standardize* goes further, for logos, icons and letters traced by hand: it rebuilds the drawing with straight lines and true circular arcs, then restores the symmetry, tangents, equal radii, even stroke widths and shared centers it finds. The result shows before you click.
- **Many layers at once:** in the Layers panel, `Ctrl`+click adds one row and `Shift`+click takes everything up to it, as with files. Drag one of them and they all move, in the same order. Each row has a thumbnail of its contents alone, and pointing at a row lights up its object on the canvas.
- **Structure:** layers, groups, clipping masks, non-destructive crop, linked clones, auto layout in rows or columns.
- **Pages:** multiple artboards; resize, change resolution, crop, fit to selection or drawing, remove objects outside the page.

### Data and automation

- **Spreadsheet:** built in, with formulas. Cells can drive object properties.
- **Charts:** bars, lines and pies linked to spreadsheet cells. Data can be pasted from Excel, and custom styling survives when numbers change.
- **Procedural graph:** nodes that generate shapes, repeat, scatter, combine, deform and color them.
- **Geometric constraints:** fixed, coincident, horizontal, vertical, distance, midpoint, parallel, perpendicular, equal length, angle, tangent, radius.
- **History:** every change since you opened the document, in a list; point at one to see which shape it changed, click it to go back to that moment, or forward again. A pen drawing is one entry that opens to show its points.
- **Opens PDF and .ai files** as editable objects: paths, gradients, patterns, clips, images, CMYK and spot colors. See [Files and compatibility](#files-and-compatibility).
- **Versions:** record versions, create branches, compare and merge them. They are stored inside the SVG.

### Images and video

- **Paste images:** a screenshot or a picture copied from another program goes straight on the page with `Ctrl+V`.
- **Tracing:** turns PNG, JPG and WebP images into color paths (based on VTracer).
- **Video frames:** place a video, scrub through it and choose a frame. The document stores the frame and the path of the video, not the video.
  This needs ffmpeg (on Windows: `winget install ffmpeg`). If you build Vezeria yourself, H.264 MP4 and MOV also work without it.

### Export and print

`Ctrl+Shift+E` opens a single dialog for SVG, SVGZ, PDF, AI, PNG, JPG and WebP, which shows the file size before saving. It has three presets:

- **Web:** compact SVG, images reduced to their visible size, no objects outside the page.
- **Print:** CMYK PDF with bleed and crop marks, using the ICC profile loaded from the View menu.
- **Clean source:** readable SVG with everything, hidden objects included, and the data needed to reopen it in Vezeria (without the version history).

For print work there are also overprint, a CMYK proof and a view of each separate plate.

## Keyboard shortcuts

On macOS, use `Cmd` instead of `Ctrl`. The program lists the main shortcuts when you press `F1`.

| Tools | |
|---|---|
| `V` `A` `G` | Object, Path and Fill modes; `Tab` switches between them |
| `P` `N` `B` `L` | Pen, pencil, brush, line |
| `M` `E` `S` `T` | Rectangle, ellipse, star, text |
| `F` `W` `C` `J` `K` | Bucket, stroke width, crop, shape builder, knife |
| `O` `X` `I` `Y` `U` | Blend, weave, eyedropper, select by color, measure |
| `R` | Tidy shapes |
| `Q` `%` | Rectangle or lasso, snapping on or off |

| Commands | |
|---|---|
| `Space` + drag, `Ctrl` + wheel | Pan, zoom |
| `Ctrl++` `Ctrl+-` | Zoom; with several objects selected, union and difference |
| `Ctrl+0` `Ctrl+1` | Fit to window, actual size |
| `Ctrl+G` `Ctrl+Shift+G` | Group, ungroup |
| `Ctrl+J` `Ctrl+Shift+J` | Connect two nodes with a segment, or disconnect them; merge nodes into one |
| `Ctrl+K` `Ctrl+Shift+K` | Combine, break apart |
| `Ctrl+L` `Ctrl+Shift+C` | Simplify, convert to path |
| `Ctrl+7` `Alt+D` | Clipping mask, linked clone |
| `Ctrl+Alt+P` `Ctrl+Shift+R` | Resize page, fit page to selection |
| `Ctrl+B` `Ctrl+I` | Bold and italic, while editing text |

Hold `Ctrl` while drawing or dragging to suspend snapping.

## Command line

```
vezeria drawing.svg
vezeria --export output.pdf drawing.svg      (.pdf .ai .png .svg)
vezeria --export output.svg document.pdf     (also .ai; the first page)
vezeria --icc profile.icc --export output.pdf drawing.svg
vezeria --lang it
```

## Files and compatibility

Vezeria saves regular SVG files that browsers and other editors can read. Constraints, live effects and versions are stored
in `<metadata>`. If another program changes the drawing, Vezeria opens the new drawing but not that data.
In the visible part of the file, text is saved as paths, so it does not depend on the installed fonts.

SVG files from other programs open as editable objects. Shadows, inner shadows, blurs and color corrections written as
filters become editable properties or objects.

The importer was tested on 1,536 real files (flags, coats of arms, chess pieces and maps). None made the program crash or
broke an edit. One malformed file was rejected, and 1,484 matched the drawing made by [resvg](https://github.com/linebender/resvg)
with less than 1% of pixels differing. On resvg's own test suite, which is much harsher, 1,357 files out of 1,949 match.
Version 0.1.3 was also compared with Chrome on 4,079 other files (clip art, emoji, logos, icons, charts and diagrams): no crashes,
3,898 matched with less than 1% of pixels differing, and two files with invalid or inconsistent XML were rejected.

PDF and .ai files were tested on the first page of the 1,136 files that Mozilla uses to test [pdf.js](https://github.com/mozilla/pdf.js), many of them
damaged or unusual on purpose, and on 19 .ai files from public projects. Of the 1,094 pages that could be compared with [Poppler](https://poppler.freedesktop.org),
927 had less than 0.5% of pixels clearly different. The files are read with [hayro](https://github.com/LaurenzV/hayro).

## Known limits

- **Filters:** lighting, turbulence, displacement and morphology are ignored, with a warning.
- **Masks:** they become clips, or transparency when they are a single gradient. Other soft masks are approximate.
- **Gradients:** focal radius (`fr`) and linearRGB interpolation are not supported, nor are gradient meshes.
- **Embedded HTML:** text written in `foreignObject` is skipped, unless the file also has a plain text version.
- **Vertical text:** no tate-chu-yoko (horizontal digits inside a column) and no furigana.
- **Exported .ai files** are PDFs. They should open in Illustrator, but this has not been tested. Effects and complex layers arrive expanded. There is no EPS.
- **PDF and .ai files opened in Vezeria** are read, never written: saving creates an SVG. Text stays text only when its font is installed, one line at a time; otherwise it becomes outlines. Meshes and the harder soft masks become images, and a message says how many. Hidden layers, comments without their own drawing, knockout groups and password-protected files are not supported. An .ai file must have been saved with *Create PDF Compatible File*, which is Illustrator's default.
- **CMYK:** without an ICC profile, the conversion from RGB is approximate.
- **Bucket:** outside shared-edge networks it creates a new shape, so the color does not follow if you later move the lines around it.
- **Missing:** extensions, symbols, connectors, and versions for iPad and Android.

## Translations

The interface is available in English and Italian. It starts in English; change it from the Language menu.

All text lives in `lang/`, one JSON file per language. To add a language:

1. Copy `lang/en.json`, for example to `fr.json`, and write the name of the language in `_language`.
2. Translate only the values on the right. Leave the keys and the placeholders `{0}`, `{1}` unchanged; you can move placeholders within the sentence.
3. To try it without recompiling, put the file in a `lang` folder next to the program, or in one of these folders, then restart.
   Missing entries appear in English.
   - Linux: `~/.local/share/Vezeria/lang`
   - macOS: `~/Library/Application Support/Vezeria/lang`
   - Windows: `%APPDATA%\Vezeria\lang`
4. To include it in the program, leave the file in `lang/` and add a line to `BUILTIN` in `src/i18n.rs`.

`cargo test i18n` reports missing or extra entries, wrong placeholders, unknown keys and text written directly in the code.
The interface fonts cover Latin, Greek and Cyrillic. A translation into Chinese, Japanese, Korean or Arabic would need an extra interface font.

## Contributing

You do not need to be a programmer. The most useful things right now:

- **Try it on a Mac.** The macOS files are built automatically, but nobody has confirmed that they run.
- **Draw something real** and [tell us](https://github.com/vezeria/vezeria/issues/new/choose) what slowed you down.
- **Send an SVG that opens wrong.** It is the quickest way to improve the importer.
- **Translate the interface:** it is one file, see [Translations](#translations).
- **Review the code.** Most of it was written by AI, so careful human eyes are welcome.

[CONTRIBUTING.md](CONTRIBUTING.md) explains how to send changes.

## Development

Comments in the source code are in Italian.

| Module | Role |
|---|---|
| `model`, `geom`, `ops` | document, geometry, operations |
| `scene`, `gpu`, `raster` | evaluation, OpenGL drawing, CPU drawing |
| `build` | shape builder: pieces between crossings and closed regions |
| `svg_in`, `svg_fx`, `svg_out`, `pdf_in`, `pdf`, `export` | file formats |
| `text`, `richtext` | text layout and editing |
| `constraints`, `nodes`, `sheet`, `chart`, `vcs` | constraints, procedural graph, spreadsheet, charts, versions |
| `app`, `canvas`, `panels`, `menu`, `dialogs`, `i18n` | interface |

### Tests

```
cargo test --release
```

To try Vezeria on any folder of SVG files, use the command below. It opens, saves, reopens and edits each file.
If `name.png` sits next to `name.svg`, it also compares the drawing.

```
VEZERIA_SVG=/folder VEZERIA_ESITO=/tmp/result.tsv cargo test --release wild -- --nocapture
```

About 80 difficult scenes are also compared pixel by pixel with browsers and other SVG programs.
The results are in `prove/RISULTATI.md` (in Italian).

```
VEZERIA_PROVE=/tmp/cases cargo test svg_cases      # writes SVG files and reference images
python3 prove/confronta.py /tmp/cases               # chrome firefox webkit resvg rsvg inkscape
python3 prove/fessure.py /tmp/cases                 # thin gaps between neighboring shapes
```

Two tools were tuned on work done by hand, and that work is kept in `prove/`, so they can be tested again without redoing it:

```
VEZERIA_TRACCE=/tmp/traced.svg cargo test --release traced_by_hand -- --nocapture   # Tidy shapes > Standardize
VEZERIA_META=/tmp/blend.svg cargo test --release drawn_by_hand   # Blend: networks and holes
mkdir /tmp/zoo; VEZERIA_ZOO=/tmp/zoo cargo test --release every_pair   # Blend: hundreds of pairs, as SVG and PNG
cargo test --release like_a_hand -- --nocapture                                     # Decorate > Scattered
```

- `prove/tracce.json`: 40 logos, letters and icons traced with the pen, each with its original. The ten icons come from [Material Design Icons](https://pictogrammers.com/library/mdi/) by Pictogrammers, [Apache 2.0](https://www.apache.org/licenses/LICENSE-2.0). The test fails if one gets worse than its `limit`; lower the limit when it gets better. The SVG shows tracing, result and original side by side.
- `prove/decori.json`: 30 shapes whose decorations a person moved by hand. The test compares spacing, margins and irregularity.

`cargo test svg_rules` checks the syntax, IDs, references and numbers of every exported file.
Open `prove/killer-svg-test.html` in your browser to see the same SVG twice in one page, plus a copy used as an image.

### Making a release

1. Update `version` in `Cargo.toml`, run `cargo build` and commit both `Cargo.toml` and `Cargo.lock`.
2. Push a tag with the same number, for example `v0.1.0`. GitHub builds the files and prepares a draft release.
3. Try the files, then publish the draft.

The downloads are built with `--no-default-features`, without the built-in H.264 decoder, because that format is covered by patents.
The website is in `docs/`.

### Third-party licenses

`THIRD_PARTY_NOTICES.html` must be distributed with the compiled program. Regenerate it whenever the libraries change:

```
cargo install cargo-about --locked --features cli
cargo about generate --offline --locked --fail about.hbs -o THIRD_PARTY_NOTICES.html
```

Then also check the minimum Rust version given above and in `Cargo.toml`.

## How it was made

Vezeria was made possible with the help of AI, which wrote most of the code. The ideas, the design choices and the hands-on testing on Windows are by its human author.

It has more than 130 automated tests, which run at every change. It was also checked on more than 5,000 SVG files from around the web, compared with six other SVG engines (Chrome, Firefox, WebKit, resvg, librsvg and Inkscape), and the print plates were checked with Ghostscript. The numbers, including what does not match, are under [Files and compatibility](#files-and-compatibility). If something breaks, please open an issue.

## License

[MIT](LICENSE). The icon is `assets/icona.svg`, exported to PNG with Vezeria itself.

[![As seen on Open Source Alternatives](https://www.opensourcealternatives.to/badge-osa.svg)](https://www.opensourcealternatives.to)
