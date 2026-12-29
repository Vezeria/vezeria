# Contributing to Vezeria

Thank you for helping. You can write in English or Italian.

## Without writing code

- **Send SVG files that break.** This is the most useful thing right now. Use the "An SVG file looks wrong" form.
- **Try it on your system,** above all macOS and Wayland, and say how it went.
- **Translate it.** Each language is one JSON file: see [Translations](README.md#translations).

## With code

1. For anything bigger than a small fix, open an issue first, so nobody works for nothing.
2. Run `cargo test --release` before you send a pull request.
3. Put visible text in `lang/en.json` and `lang/it.json`, never in the code. A test checks this.
4. New fields in saved documents need `#[serde(default)]`, so older files still open.
5. When you fix a file that opened wrongly, add a small case to `src/wild_test.rs`.

Comments in the code are in Italian. New ones may be in English.

By contributing you agree that your work is released under the [MIT license](LICENSE).
