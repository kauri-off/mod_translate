# mod_translate

A terminal UI for browsing and searching the localisation strings of **Hearts of Iron IV** (HOI4) Steam Workshop mods. Pick a mod and a pair of languages, then filter strings by their text and see the source and target translations side by side — handy for spotting missing or inconsistent translations.

## Features

- Auto-discovers installed workshop mods by reading each mod's `descriptor.mod` for its display name.
- Detects the languages a mod ships by scanning its `localisation/` tree for `*_l_<lang>.yml` files.
- Live, case-insensitive substring search over the source-language values.
- Side-by-side view of the source string and its matching target translation (by key), with the file each came from.
- Flags keys that exist in the source language but have `<no … translation>` in the target.

## Requirements

- A [Rust](https://www.rust-lang.org/tools/install) toolchain (edition 2024).
- A terminal that supports an alternate screen / raw mode.
- HOI4 workshop mods installed locally.

## Build & run

```sh
cargo run --release
```

## Usage

The app opens on a **Setup** screen:

1. **Content path** — the folder containing your workshop mod folders. Defaults to:
   ```
   C:\Program Files (x86)\Steam\steamapps\workshop\content\394360
   ```
   (`394360` is HOI4's Steam app ID.) Edit it if your Steam library lives elsewhere, then press **Enter** to scan.
2. **Mod** — pick a mod from the discovered list.
3. **Source language** / **Target language** — choose the two languages to compare. Defaults to English → Russian when available.
4. Press **Enter** to build the indexes and open the search screen.

On the **Search** screen, type to filter strings by their source text. The left pane lists matching keys; the right pane shows the source value, the target translation (or a missing-translation notice), and the originating file paths.

### Keys

**Setup**

| Key      | Action                                  |
| -------- | --------------------------------------- |
| `Tab` / `Shift+Tab` | Move between fields          |
| `↑` / `↓`           | Choose mod / language        |
| `Enter`             | Scan content path / start search |
| `Esc`               | Quit                         |

**Search**

| Key            | Action                  |
| -------------- | ----------------------- |
| type / `Backspace` | Edit the filter     |
| `↑` / `↓`          | Select a match      |
| `PageUp` / `PageDown` | Jump 10 at a time |
| `Esc`              | Back to Setup       |
| `Ctrl+C`           | Quit                |

## How it works

Localisation files use HOI4's YAML-like format, e.g.:

```yml
l_english:
 SOME_KEY:0 "Some text"
```

`mod_translate` parses these leniently — it pulls the key before the colon, skips the optional version number, and takes the quoted value — rather than using a strict YAML parser, so it tolerates the quirks common in real mod files. Search is capped at the first 500 matches for responsiveness, though the total match count is always shown.

## Limitations

- Read-only: it helps you *find* translations, it does not edit `.yml` files.
- Built around HOI4's localisation layout and the `_l_<lang>.yml` naming convention.
