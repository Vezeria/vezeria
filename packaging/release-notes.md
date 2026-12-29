**This is an alpha.** Keep a copy of your originals: `Ctrl+S` overwrites the open file.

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
