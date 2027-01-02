**This is an alpha.** Keep a copy of your originals: `Ctrl+S` overwrites the open file.

## New in 0.1.8

**Morph works on groups.** Group two stars, select the group and another shape, and morph them: the group is treated as a shared-edge network, with one region for each color. It works for *in-between steps* and for *one in-between shape*. Groups with images, charts or clips are not supported, and a message says so.

**Morph: one in-between shape, fixed:**

- The shape stays in place while you move the slider. With some gradients and networks it slid to one side.
- The slider no longer runs to 0% or 100% by itself while you hold it, and it always starts at 50%.
- When only one of the two objects has an outline, it no longer appears around the inner regions of the other.
- Semi-transparent regions keep the right opacity near the ends.

**CMYK documents, more faithful colors:** a color chosen in HSB, RGB or HEX is converted to the closest printable one. Before, it came out darker, and a bright light blue turned into a deep blue. When the color you point at is too vivid to print, the picker shows the one you will get. Without an ICC profile this also changes the CMYK values of RGB colors in exported PDFs.

**RGB or CMYK at a glance:** each document tab shows its color mode. In Properties, a question mark next to Document colors explains the difference in plain words. In the View menu, the print preview options now have their own heading, with Off as the first choice.

**Brush, pencil and eraser:** the pointer is now a circle as large as the stroke, at any zoom.

**Right column:** the scroll bar has its own space and no longer covers colors and buttons.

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
