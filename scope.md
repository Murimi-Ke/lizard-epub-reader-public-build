# Lizard (EPUB Reader) - Scope & Technical Definition
## 1. Product Vision
A hyper-lightweight, offline-first, and privacy-centric reading application designed for power readers. It bridges the gap between pure utility (like Lithium) and modern gamification, without relying on cloud infrastructure, subscriptions, or bloated external dependencies (including AI).

## 2. Core Constraints & Tenets
*   **Target Platforms:** Mobile (Android) and Desktop (Windows executable).
*   **Footprint:** Ultra-lightweight base installation (under 15MB).
*   **Connectivity:** 100% offline-first. No cloud accounts, no forced sync, no telemetry.
*   **Monetization:** Ad-free.

## 3. In-Scope Features (MVP)

### 3.1. Parsing & Format Support
*   **Supported Formats:** EPUB (primary focus), MOBI, AZW3.
*   **Engine:** Local parsing of HTML/CSS within the ebook containers.

### 3.2. Typography & Reading Experience
*   **Layout Modes:** 
    *   Pagination with lightweight, native 2D page-curl animations.
    *   Continuous vertical scrolling.
*   **Customization:** Font size, line spacing, margins, and custom font sideloading.
*   **Themes:** Dark Mode, Light Mode, and Sepia/Eye-care (implemented via lightweight CSS injection).

### 3.3. Modular Dictionary & Thesaurus
*   **Architecture:** Download-on-demand model to preserve the lightweight base app.
*   **Storage:** Highly compressed local SQLite database utilizing FTS5 (Full-Text Search) for instantaneous offline word lookups.
*   **Fallback:** Integration with native OS dictionary/TTS intents if the module is not downloaded.

### 3.4. The Personal Reading Journal
*   **Note-Taking:** Inline highlighting and commenting.
*   **End-of-Book Review:** Private 5-star rating, tag system (e.g., #SciFi, #DNF), and summary reflections.
*   **Data Portability:** One-click bulk export of all notes and highlights to Markdown (`.md`) for seamless integration with PKM tools like Obsidian or Notion.

### 3.5. Local-First Stats & Streaks
*   **Tracking:** Local SQLite logging of session start/end times, dates, and character counts.
*   **Visualizations:** On-device generation of "Reading Wrapped" summary cards (tracking reading velocity, total time, and daily streaks).

## 4. Out of Scope (Deliberately Excluded)
*   **PDF-to-EPUB Conversion:** Excluded due to C++ library bloat and battery drain. Users will rely on external tools (e.g., Calibre).
*   **Cloud Sync:** Syncing reading positions across devices is excluded for the MVP to maintain a zero-backend architecture.
*   **Social Reviews:** No integration with Goodreads or external community platforms.
*   **Bundled Audio TTS:** Excluded to save space; relying entirely on OS-level Text-to-Speech engines.

## 5. Technical Architecture Overview
*   **Data Storage:** SQLite (for metadata, journal entries, and stats telemetry).
*   **Rendering:** Native OS WebViews injected with custom CSS for styling and layout controls.

