**This is an alpha.** Keep a copy of your originals: `Ctrl+S` overwrites the open file.

## New in 0.1.2

- **History panel:** every change in a list, newest first. Point at one to see which shape it touched, click it to go back to that moment. A pen drawing opens to show its single points.
- **Updates:** Vezeria tells you when a new version is out. On Windows and Linux *Update now* replaces the program in its folder; on macOS it opens vezeria.com. You can turn the check off in *Help*.
- **Unite or punch with everything on top:** right-click a shape to merge all the objects lying on it into it, or to cut them out of it, in one click and with a live preview.
- **Make flush** (`R`): click a shape and its points that almost touch the edges of other shapes land exactly on them.
- **Pen:** `Ctrl+Z` removes one point at a time while drawing, and `Delete` removes the last point instead of the selected object. `Ctrl` locks angles in steps of 15° and `Shift` in steps of 45°, from the same zero, for lines too. Rotating an object with either key snaps to its real angle, so 0° is straight.
- **Shared-edge networks:** *Connect* two nodes to split a region, *Merge* nodes into one, delete a node without losing the network, add nodes with a double-click, and give each region its own color with the Bucket or the Color panel. Straight edges stay straight.
- **Procedural graphs:** they start empty, with hints. Box selection, zoom, right-click to add a node where you click, and `Delete` removes the chosen nodes instead of the whole graph.
- **Smaller things:** a new fill or stroke is selected right away, clicking a chosen object in Decorate removes it, and *Clear styles* in text has its own icon.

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
