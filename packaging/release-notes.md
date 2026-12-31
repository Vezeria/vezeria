**This is an alpha.** Keep a copy of your originals: `Ctrl+S` overwrites the open file.

## New in 0.1.4

- **Boolean operations on shared-edge networks:** union, difference, intersection, exclusion, divide, trim, *unite* and *punch with everything on top*, the shape builder, the knife and the eraser now work on networks. The result is still a network: regions keep their colors, and neighbors keep sharing one edge.
- **More exact networks:** teardrops made of one node, curves that cross themselves and regions touching at a single point were sometimes divided wrongly.
- **Decorate, new *Scattered* mode:** decorations follow the shape, keep away from the edge and alternate, as if placed by hand. It was tuned on 30 drawings that a person rearranged by hand. The dice gives another arrangement; *Regular* still gives the grid.
- **Help menu:** a link to [www.vezeria.com](https://www.vezeria.com), also in *About Vezeria*.
- **Layers panel:** light objects with a shadow, such as white text, now show on a dark background in their thumbnail.
- **Bleed:** the page name no longer sits on the bleed line.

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
