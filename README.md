# Lizard

A lightweight, offline-first e-book reader for **Android and desktop**, built with Tauri v2 and Rust. It reads EPUB, PDF, MOBI and AZW3, and aims to be fast, private and simple. There are no accounts, no cloud and no telemetry.

## Features

### Library and opening books
- Opens local books through the native file picker (on Android, picked books are copied into Lizard's private storage)
- Library sections (**In progress**, **Not started**, **Completed**) with search by title, author, genre or tag
- **Remove a book** from the details sheet (long-press or right-click a cover), with its notes and stats
- Remembers your reading position across launches (SQLite-backed sessions)
- A short brand **splash screen** while the library loads (native on Android)

### Reading
- Renders chapters with the book's own styles, images, SVGs and fonts. Assets are rewritten to data URIs, and book CSS is scoped so it can't leak into the app UI.
- Paginated reading with **one-page or two-page view**
- Page turns by swipe or drag (slide with momentum snap), the page slider, keyboard, or narrow left/right edge tap zones (tap zones can be switched off)
- Footer shows your page in the chapter and your progress through the book
- Links inside books (contents pages, footnotes) open the right chapter without leaving the reader
- On Android: volume buttons turn pages (can be swapped or switched off), and back closes panels before returning to the Library
- **In-book search** (`Ctrl+F` / `⌘+F`)

### Typography and appearance
- Built-in Light, Sepia and Dark themes
- **Custom theme wizard** with an HSV/HEX/RGB colour picker. Themes are derived and validated, then saved locally.
- 17 bundled offline font families, including reading, accessibility (Atkinson Hyperlegible, Lexend, OpenDyslexic), handwriting and mono faces
- Font size, line spacing, side margins and text alignment (Page & Layout panel)

### Notes and annotation
- Highlights and underlines in several colours, saved per book, click to delete
- Selection bar for highlighting, copying and dictionary lookup
- **Page-level bookmarks** with in-chapter position, toggled in one tap
- Journal/notes sidebar, kept separate from Contents

### Formats
- **EPUB** (full features), **MOBI / AZW3** (DRM-free Kindle books, converted to EPUB on import) and **PDF** (page view with pinch zoom; bookmarks, notes, search, progress and reviews)

### Reading journal
- Library sections: **In progress**, **Not started** and **Completed**, with progress bars and ratings on covers
- **Mark as completed**, or finish the last page, to write a private review: star rating, genre (35 genres), tags and comments
- Long-press (phone) or right-click (desktop) a cover for details: rating, tags, review, status
- Reviews can be edited any time and are included in backups

### Tools
- **Offline dictionary.** Look up a word with a double-click or from the selection bar. It combines modern definitions, examples and synonyms from Open English WordNet with Webster's 1913, and recognises word forms (*ran* → *run*, *mice* → *mouse*). An optional **English Wiktionary pack** (about 1.5 million entries) can be added in Settings → Dictionary.
- Reading statistics (time read, pages turned, sessions, bookmarks, highlights, notes)
- **Backup and restore** of your library data to a single `.lizardbak` file
- Offline **Help & shortcuts** page with a topic filter (`F1` or `?`)

### Keyboard shortcuts

| Action | Keys |
|---|---|
| Next / previous page | `→` / `←`, `PageDown` / `PageUp` |
| Next / previous chapter | `↓` / `↑` |
| Search this book | `Ctrl+F` / `⌘+F` |
| Open help | `F1` or `?` |
| Close panel, popup or dialog | `Esc` |

Toolbar, sidebars, tabs and menus can all be used from the keyboard.

## Design choices

- **KISS navigation.** An earlier 3D/WebGL page-curl experiment was removed. A simple slide plus snap is faster, lighter and easier to maintain.
- **Local-first data.** Sessions, bookmarks, journal entries and highlights live in local SQLite (WAL mode). Preferences live in local storage.
- **Small footprint.** The release profile is tuned for size (`opt-level = "s"`, LTO, strip), and unused npm packages have been removed.
- **Untrusted books.** Book HTML is sanitised (DOMPurify) and a strict Content Security Policy blocks scripts, so a malicious book can't run code. Kindle files are parsed by Lizard's own bounds-checked converter.
- **Privacy.** Android Auto Backup is off; data only leaves the device in a Lizard backup you make yourself.

## Tech stack

- **Frontend:** Vanilla JavaScript, HTML and CSS (Vite)
- **Shell:** Tauri v2 (desktop and Android), with the dialog plugin (and the fs plugin on Android)
- **Frontend libraries:** pdf.js (PDF pages), DOMPurify (sanitising), Lucide (icons), Fontsource (bundled fonts)
- **Backend:** Rust, using `epub`, `rusqlite` (bundled), `serde`, `regex`, `base64`, `zip`, `flate2` and `image`; MOBI/AZW3 conversion is Lizard's own (`src-tauri/src/convert.rs`)

## Project layout

```
lizard-epub-reader/
├── README.md, scope.md, progress.md   # overview, product scope, dev log
├── docs/                              # android-testing.md, android-release.md, desktop-builds.md
├── samples/                           # sample EPUBs for testing
└── lizard-epub-reader/                # the app
    ├── src/                           # frontend: main.js, pdf-reader.js, review.js,
    │                                  #  theme-engine.js, swipe-engine.js, help.js, ...
    ├── src-tauri/                     # Rust backend (src/lib.rs, src/convert.rs), assets, icons
    │   ├── gen/android/               # Android project (MainActivity.kt, manifest, Gradle)
    │   └── tools/build-dictionary/    # dictionary.json → dictionary.sqlite builder
    └── tools/                         # gen-licenses.mjs, dev desktop-entry script
```

## Getting started

### Prerequisites
- Node.js
- Rust and Cargo
- The Tauri system dependencies for your OS

### Install and run

```bash
cd lizard-epub-reader
```

```bash
npm install
```

```bash
npm run tauri dev
```

To make a desktop release build, run `npm run tauri build`.

**Android:** see [docs/android-testing.md](docs/android-testing.md) (emulator and phone testing) and [docs/android-release.md](docs/android-release.md) (signing, Play Store and CI). Pushes to `mobile` build an APK and pushes to `desktop` build the desktop installers in GitHub Actions (**Actions → Artifacts**); see [docs/desktop-builds.md](docs/desktop-builds.md).

### Offline dictionary

The app bundles `src-tauri/assets/dictionary.sqlite`, an indexed SQLite version of `src-tauri/assets/dictionary.json` with compressed definitions. It is generated and git-ignored. It also includes Open English WordNet tables built from `src-tauri/assets/oewn.json.gz`, and a `word_forms` table built from `src-tauri/assets/word-forms.tsv` (AGID and WordNet 3.1 irregular forms); the builder's header explains how to regenerate both. `npm run tauri dev` and `npm run tauri build` rebuild it when the JSON changes. To build it by hand:

```bash
npm run dictionary
```

**Wiktionary pack (optional, not bundled).** Download the English extract `kaikki.org-dictionary-English.jsonl.gz` from https://kaikki.org/dictionary/English/ (about 530 MB), then build the pack (about 210 MB) and add it in Settings → Dictionary:

```bash
npm run dictionary -- --build-wiktionary path/to/kaikki.org-dictionary-English.jsonl.gz lizard-wiktionary-en.lizdict
```

Wiktionary content is CC BY-SA 4.0 (and GFDL); if you share a pack, share it under the same licence with attribution.

## Branches

| Branch | Purpose |
|---|---|
| `dev` | Day-to-day work. Branch features from `dev` and merge them back by pull request. |
| `mobile` | Merge `dev` here for an Android build: every push builds an APK in GitHub Actions. |
| `desktop` | Merge `dev` here for desktop builds: every push builds Linux, Windows and macOS installers. |
| `prod` | GitHub's default branch, showing the latest finished work. Update it from `dev` by pull request. |

Pushes that only change `*.md` or `docs/` don't start a build.

## Roadmap

See [progress.md](progress.md) for the development log and next steps, and [scope.md](scope.md) for the full product scope.

## Licence

Copyright © 2026 Victor Murimi.

Lizard is free software: you can redistribute it and/or modify it under the terms of the
**GNU General Public License, version 3** (GPL-3.0-only), as published by the Free Software
Foundation. It is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY;
without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.
See [LICENSE](LICENSE) for the full text.

The leaf illustration (app icon and in-app leaf) is
[Illustration by Icons 8 Ouch!](https://icons8.com/illustrations/author/zD2oqC8lLBBA)
([source](https://icons8.com/illustrations/illustration/cherry-monstera-3)), used under the
Icons8 licence; it is not covered by the GPL.

Lizard includes third-party components under their own licences (fonts under the SIL Open
Font License, Lucide icons under ISC, DOMPurify under Apache-2.0, Open English WordNet under CC BY 4.0, AGID and WordNet word-form data under their permissive licences, and Rust crates under MIT,
Apache-2.0 and similar licences). The full notices ship inside the app and in
[`lizard-epub-reader/src/assets/third-party-licenses.txt`](lizard-epub-reader/src/assets/third-party-licenses.txt),
generated by `node tools/gen-licenses.mjs`.
