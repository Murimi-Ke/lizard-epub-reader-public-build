# Project Progress & Development Log

## Phase 1: Initialization and Tauri Bridge

- Goal: Establish secure IPC communication between the JavaScript frontend and the Rust backend.
- Action: Created the basic `open_epub` command using Tauri dialog support.
- Issue: The first implementation returned a raw ZIP dump instead of readable chapter HTML.
- Resolution: Integrated the `epub` crate to parse the archive and extract each chapter's HTML content.

## Phase 2: Asset Resolution & Broken Images

- Goal: Render embedded EPUB graphics correctly.
- Issue: Relative image paths inside the book package were not resolving in the browser.
- Resolution: Added logic to rewrite asset references and inject base64 data URIs for images, SVGs, and stylesheets.

## Phase 3: Memory & State Management

- Goal: Keep the book session alive while navigating chapters.
- Resolution: Stored the active `EpubDoc` in Tauri state and added chapter navigation commands to move forward and backward through the EPUB spine.

## Phase 4: TOC, Bookmarks, and Non-Linear Navigation

- Goal: Allow deeper navigation beyond simple chapter stepping.
- Action: Added TOC extraction, bookmark persistence, and navigation through the EPUB manifest and spine.
- Resolution: Mapped chapter indices and navigation targets to the current reader state without breaking the renderer.

## Phase 5: UI Polish & Theming

- Goal: Make the reader feel comfortable for long sessions.
- Action: Added Light, Sepia, and Dark themes, font-size controls, and a cleaner reader layout.
- Resolution: Stored reading preferences in local storage so they persist between sessions.

## Phase 6: Database Architecture & Persistent State

- Goal: Remember the user's current reading position and metadata.
- Action: Added SQLite-backed persistence for reading sessions, bookmarks, journal entries, and highlights.
- Resolution: Wired page-turn updates and book state to persist safely across launches.

## Phase 7: Advanced Highlighting Engine

- Goal: Enable text selection, highlighting, and annotation persistence.
- Issue: Standard DOM range wrapping broke when selections crossed mixed HTML nodes.
- Resolution: Replaced naive range handling with a TreeWalker-based text-splitting approach that safely surrounds only text nodes.
- Final polish: Added a floating color picker and click-to-delete highlight actions.

## Phase 8: KISS Navigation Model

- Goal: Remove complexity and make page-turning feel smooth and predictable.
- Decision: Removed the 3D page-flip/WebGL approach in favor of a simpler interaction model.
- Result: The reader now uses a slide-style swipe gesture with momentum snapping, plus an optional tap-left/right-edge mode for page turns.
- Benefit: Less code, fewer runtime dependencies, simpler UX, and easier maintenance.

## Phase 9: Reading Utilities

- Goal: Add more practical reading tools without overcrowding the experience.
- Delivered: Journal sidebar, dictionary popup, and reading statistics.
- Current state: The reader now focuses on a clean, efficient reading workflow rather than visual gimmicks.

## Phase 10: Settings, Slider & Session Accuracy

- Delivered: Settings for the page-turn method and the page-turn sound effect. The page slider is now synced with page turns.
- Fix: Time read is now end_time minus start_time for each session, with end_time updated on every page turn.
- Fix: Page-turn tracking only fires on forward moves (not on retreatPage or backward chapter jumps).

## Phase 11: Library Search & Highlight Styles

- Delivered: A library search box that filters books by title or author.
- Delivered: An underline style alongside highlights. A `style` column was added through a DB migration that falls back to ALTER TABLE for existing databases. Highlights also gained select-to-copy.

## Phase 12: Literature Settings Consolidation

- Delivered: The old reading controls were replaced by one literature settings panel covering font, size, line spacing, side margins and text alignment.
- Major fix pass: Broken HTML nesting meant the toolbar never closed, so the sidebars, library and reader all sat inside it. Fixing that, adding missing element ids and resolving runtime errors cleared up the Add Book, highlight popup, underline and pagination bugs.

## Phase 13: Backup & Restore

- Delivered: `create_backup` and `import_backup` commands that package library data into a `.lizardbak` ZIP and restore from one, plus Backup and Restore buttons in Settings.
- Fixes: Corrected DB file names and made the backup flow easier to follow. A later fix also covers SQLite WAL files in backups.

## Phase 14: Keyboard Navigation

- Delivered: Left and Right arrows turn pages, and Up and Down arrows change chapters. PageUp, PageDown and Esc were added later.

## Phase 15: Theme Engine & Custom Themes

- Delivered: Colour maths and an HSV/HEX/RGB picker with regex validation. Hue is preserved for greys and blacks.
- Delivered: A theme engine that derives, applies and stores user-generated themes, and a frontend wizard to create, apply and manage them.

## Phase 16: Performance, SQLite Dictionary & Accessibility

- Delivered: The JSON dictionary is now an indexed, compressed SQLite database, built by `tools/build-dictionary` and regenerated automatically on dev and build.
- Delivered: Fixes to the theme engine, performance patches and accessibility improvements.

## Phase 17: Redesign & Brand

- Delivered: A monstera leaf brand and icon set, overlay sidebars, themed dropdown menus, 17 bundled offline font families and a selection bar.
- Fixes: Highlight saving, WAL-mode backups, and book CSS leaking into the app UI.
- Chore: Removed unused npm packages, so `npm audit` is clean.

## Phase 18: Toolbar, Search & Layout

- Delivered: A grouped icon toolbar with separate Contents and Notes, a one-tap bookmark toggle, in-book search (Ctrl+F) and the chapter position in the footer.
- Delivered: A Page & Layout panel with one-page or two-page view and margins, plus narrower page-turn tap zones.
- Fix: Pages no longer drift when a book's body CSS sets its own margins or padding.

## Phase 19: Page Bookmarks & Help

- Delivered: Page-level bookmarks that store the in-chapter position. The footer shows the page in the chapter and progress through the book.
- Delivered: An offline Help & shortcuts page with a topic filter, opened from the toolbar, from Settings, or with F1 or ?.

## Phase 20: Android App & Phone Reader

- Delivered: a Tauri Android project tested on a real phone. Phone layout (toolbar ⋯ menu, compact footer), fixed swipe direction, Lizard's own selection bar instead of Android's, volume-key page turns, back gesture that closes panels before leaving, portrait lock.
- Fixes: dictionary loads off the main thread (startup freeze); picked `content://` books are imported into app storage; Android backup/restore through the file picker; restore keeps notes attached to their books.

## Phase 21: Design Refresh

- Delivered: Young Serif headings, Instrument Sans interface text and Lucide icons; app renamed **Lizard** with regenerated icons.

## Phase 22: Play Readiness & Licence

- Security: book HTML sanitised with DOMPurify, strict CSP, Tauri APIs no longer global (a malicious test EPUB is fully blocked).
- Privacy: Android Auto Backup off. App ID `com.imirum.lizard_epub_reader`, release signing, R8 keep rules, minSdk 28.
- Licence: relicensed to GPL-3.0 (required by the `epub` crate), with in-app licence and third-party notices.

## Phase 23: Reading Journal

- Delivered: In progress / Not started / Completed library sections, Mark as completed, an end-of-book review (stars, 35 genres, tags, comments) that can be edited any time, and a long-press / right-click details sheet. Stats count bookmarks, highlights and notes. Reviews travel in backups; old backups are upgraded on restore. Page-turn sound removed.

## Phase 24: More Formats, Splash & New Leaf

- Delivered: **PDF** (pdf.js page view with zoom, bookmarks, notes, search, progress, reviews) and **MOBI/AZW3** (Lizard's own bounds-checked converter to EPUB, versioned so improvements re-convert older imports). Links inside books stay in the reader. Launch splash screen. The Icons8 "Cherry Monstera" leaf replaces the hand-drawn leaf, with attribution.

## Phase 25: Library Management

- Delivered: remove a book from the library (details sheet), deleting its notes, review and stats, and Lizard's own copy of the file; files in the user's own folders are never touched.

## Phase 26: Dictionary Word Forms

- Delivered: inflected words find their base word ("ran" → past tense of run, "mice" → plural of mouse). A `word_forms` table (about 46,000 forms from AGID and the WordNet 3.1 irregular lists) is checked first, then suffix rules (`lemma.rs`) as a last resort. The card shows the word's own entry, then the base word's. The dictionary grows by about 1.6 MB.

## Phase 27: Modern Dictionary

- Compared GCIDE, WordNet 3.1 and Open English WordNet on four sample books. GCIDE added little over Webster; WordNet-only sources miss common words. Chose Webster + Open English WordNet: book-text coverage 86.8% → 90.0%, modern words 5/20 → 19/20.
- Delivered: OEWN 2025 (136k words, 108k meanings) shown first with examples and synonyms, then Webster's 1913; long entries fold under "More meanings". Each meaning is stored once as plain text, so the APK grows by about 9 MB (38.7 → 47.6 MB) and the dictionary file on the device by about 21 MB.

## Phase 28: Wiktionary Dictionary Pack

- Delivered: an optional English Wiktionary pack (about 1.5 million entries, 412k word forms, ~213 MB), built from the Wiktextract/kaikki.org extract by `npm run dictionary -- --build-wiktionary`. Added in Settings → Dictionary (no network: you copy the file to the device); Lizard streams it into private storage and checks it as untrusted input (format, version, only the expected tables, integrity check) before use. Lookups use the pack first, falling back to the built-in dictionary; the pack can be switched off or removed.
- Not done: an in-app download. It would need a narrow network exception, a privacy-policy and Data safety update and checksum checks, so sideloading stays the only way for now.

## Current direction

- Keep the UI simple and lightweight
- Favour clear reading flow over dramatic animations
- Stay offline-first and small, in line with `scope.md`

## Next Up

- Fine-tune swipe feel and thresholds
- Review performance and memory use over long sessions and large books
- Test AZW3 conversion with a DRM-free sample
- Re-run and polish the desktop app after the Android work
- Create the upload key and publish to Google Play internal → closed testing (see docs/android-release.md)
- Export notes and highlights to Markdown (scope 3.4)
- Continuous vertical scroll mode (scope 3.2)
- Reading streaks and "Wrapped" summary cards (scope 3.5)
- Custom font sideloading (scope 3.2)
- Windows packaging (scope 2)
