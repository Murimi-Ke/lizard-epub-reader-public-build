
/// V3: Include 'BookState' structure for backend state management, allowing for future enhancements like bookmarking and navigation.
/// V4: Added highlight persistence (color, id, delete_highlight).
mod convert;
mod dict_pack;
mod lemma;
use epub::doc::EpubDoc;
use regex::Regex;
use base64::{Engine as _, engine::general_purpose};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::fs::File;
use std::io::BufReader;
use rusqlite::Connection;
use std::fs;
use tauri::Manager; 
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub struct HighlightData {
    pub id: Option<i64>,
    pub start_path: String,
    pub start_offset: usize,
    pub end_path: String,
    pub end_offset: usize,
    pub text_content: String,
    pub color: String,
    pub style: String,
}


#[derive(Serialize)]
pub struct ReadingStats {
    pub total_pages: i32,
    pub total_seconds: i64,
    pub total_sessions: i32,
    pub total_bookmarks: i64,
    pub total_highlights: i64, // includes underlines (a highlight style)
    pub total_notes: i64,      // journal entries
}

#[derive(Serialize)]
pub struct TocItem {
    pub label: String,
    pub content: String,
}

#[derive(Serialize, Deserialize)]
pub struct BookmarkData {
    pub id: Option<i64>,
    pub spine_index: usize,
    pub label: String,
    pub created_at: Option<String>,
    /// How far into the chapter (0.0 = start, 1.0 = end); 0 for bookmarks made before positions existed
    #[serde(default)]
    pub position: f64,
}

#[derive(Serialize, Deserialize)]
pub struct JournalData {
    pub id: Option<i64>,
    pub spine_index: usize,
    pub content: String,
    pub created_at: Option<String>,
}

// NEW: Struct to map the GitHub Dictionary JSON shape
#[derive(Serialize, Deserialize, Clone)]
pub struct DictEntry {
    pub pos: String,
    pub word: String,
    pub definitions: Vec<String>,
    /// Set on entries found through a base word: e.g. "past tense of run"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub form_of: Option<String>,
    /// "wordnet" (Open English WordNet, modern) or "webster" (Webster's 1913)
    pub source: &'static str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub synonyms: Vec<String>,
}

// NEW: Struct to represent a book in the library with cover image as base64
#[derive(Serialize)]
pub struct LibraryBook {
    pub id: i64,
    pub file_path: String,
    pub title: String,
    pub author: String,
    pub cover_base64: String,
    pub status: String, // "not_started" | "in_progress" | "completed"
    pub progress: f64,  // 0..1
    pub rating: i64,    // 0 = unrated
    pub genre: String,
    pub tags: Vec<String>,
    pub format: String, // "epub" | "pdf" (MOBI/AZW3 are converted to EPUB on import)
}

// Add this command to fetch the library
#[tauri::command(async)]
fn get_library(app_state: tauri::State<AppState>) -> Result<Vec<LibraryBook>, String> {
    let db = app_state.db.lock().unwrap();
    let mut stmt = db.prepare(
        "SELECT b.id, b.file_path, b.title, b.author, b.cover_base64,
                b.completed_at IS NOT NULL, b.started, b.progress,
                IFNULL(r.rating, 0), IFNULL(r.genre, ''), IFNULL(r.tags, '[]'), b.format
         FROM books b LEFT JOIN book_reviews r ON r.book_id = b.id
         ORDER BY b.last_opened DESC"
    ).map_err(|e| e.to_string())?;

    let book_iter = stmt.query_map([], |row| {
        let completed: bool = row.get(5)?;
        let started: bool = row.get(6)?;
        let tags: String = row.get(10)?;
        Ok(LibraryBook {
            id: row.get(0)?,
            file_path: row.get(1)?,
            title: row.get(2).unwrap_or_else(|_| "Unknown Title".to_string()),
            author: row.get(3).unwrap_or_else(|_| "Unknown Author".to_string()),
            cover_base64: row.get(4).unwrap_or_else(|_| "".to_string()),
            status: book_status(completed, started).to_string(),
            progress: row.get(7)?,
            rating: row.get(8)?,
            genre: row.get(9)?,
            tags: serde_json::from_str(&tags).unwrap_or_default(),
            format: row.get(11)?,
        })
    }).map_err(|e| e.to_string())?;

    let mut books: Vec<LibraryBook> = book_iter.filter_map(Result::ok).collect();
    drop(stmt);

    // One-time migration: books added before thumbnails stored the full-size cover.
    // Shrink those once and save the thumbnail, so the list stays small from then on.
    for book in books.iter_mut().filter(|b| b.cover_base64.len() > THUMB_MIGRATE_ABOVE) {
        let Some(bytes) = book
            .cover_base64
            .split_once(";base64,")
            .and_then(|(_, b64)| general_purpose::STANDARD.decode(b64).ok())
        else { continue };
        if let Some(thumb) = cover_thumbnail(&bytes) {
            let _ = db.execute(
                "UPDATE books SET cover_base64 = ?1 WHERE id = ?2",
                rusqlite::params![thumb, book.id],
            );
            book.cover_base64 = thumb;
        }
    }

    Ok(books)
}

/// Library covers are drawn ~180px wide (2:3), so 360px tall covers 2x displays.
const THUMB_HEIGHT: u32 = 360;
/// Covers stored larger than this (as a data URI) predate thumbnails and get shrunk.
const THUMB_MIGRATE_ABOVE: usize = 80_000;

/// Shrinks a cover to a small JPEG data URI for the library grid. Transparent areas are
/// flattened onto white. Returns None for formats it can't decode (e.g. SVG); callers then
/// keep the original image.
fn cover_thumbnail(bytes: &[u8]) -> Option<String> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = if img.height() > THUMB_HEIGHT { img.thumbnail(u32::MAX, THUMB_HEIGHT) } else { img };
    let rgba = img.to_rgba8();
    let mut rgb = image::RgbImage::new(rgba.width(), rgba.height());
    for (dst, src) in rgb.pixels_mut().zip(rgba.pixels()) {
        let a = src[3] as u32;
        for c in 0..3 {
            dst[c] = ((src[c] as u32 * a + 255 * (255 - a)) / 255) as u8;
        }
    }
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82)
        .encode_image(&rgb)
        .ok()?;
    Some(data_uri(&out, "image/jpeg"))
}

#[tauri::command(async)]
fn get_toc(state: tauri::State<BookState>) -> Result<Vec<TocItem>, String> {
    let mut doc_slot = state.doc.lock().unwrap();

    if let Some(doc) = doc_slot.as_mut() {
        let mut toc_items = Vec::new();

        for item in &doc.toc {
            toc_items.push(TocItem {
                label: item.label.clone(),
                content: item.content.to_string_lossy().to_string(),
            });
        }

        Ok(toc_items)
    } else {
        Err("No book is currently open.".to_string())
    }
}

pub struct BookState {
    doc: Mutex<Option<EpubDoc<BufReader<File>>>>,
    file_path: Mutex<Option<String>>,
    resources: Mutex<ResourceCache>,
    /// Current page (0-based) when the open book is a PDF; PDFs have no EpubDoc.
    pdf_page: Mutex<Option<usize>>,
}

// UPDATED: Now maps a word to a Vector of Dictionary Entries
/// Read-only connection to the bundled dictionary.sqlite (`None` if it couldn't be opened)
pub struct DictionaryState {
    pub conn: Mutex<Option<Connection>>,
}

/// Version of the bundled dictionary data (2: word_forms table, 3: Open English WordNet).
#[cfg(target_os = "android")]
const DICTIONARY_DATA: u32 = 3;

/// Copies the bundled dictionary out of the APK into the app's private data dir.
/// Re-copies only when the app version changes, so later launches open it directly.
#[cfg(target_os = "android")]
fn extract_android_dictionary(
    app: &tauri::AppHandle,
    bundled: &std::path::Path,
) -> Result<std::path::PathBuf, String> {
    use tauri_plugin_fs::FsExt;
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = dir.join("dictionary.sqlite");
    let stamp_path = dir.join("dictionary.version");
    // Bump DICTIONARY_DATA when dictionary.sqlite changes without an app version change
    let version = format!("{}+dict{}", app.package_info().version, DICTIONARY_DATA);
    let current = dest.exists() && fs::read_to_string(&stamp_path).ok().as_deref() == Some(version.as_str());
    if !current {
        let bytes = app
            .fs()
            .read(bundled)
            .map_err(|e| format!("Failed to read bundled dictionary: {}", e))?;
        // Write to a temp file first so an interrupted copy never leaves a half-written DB.
        let tmp = dir.join("dictionary.sqlite.tmp");
        fs::write(&tmp, &bytes).map_err(|e| format!("Failed to extract dictionary: {}", e))?;
        fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
        fs::write(&stamp_path, &version).map_err(|e| e.to_string())?;
    }
    Ok(dest)
}

const MAX_BOOK_BYTES: usize = 300 * 1024 * 1024;

#[derive(Serialize, Debug, PartialEq)]
pub struct ImportedBook {
    pub path: String,
    pub format: String, // "epub" | "pdf"
}

/// What kind of book `head` (the first bytes of a file) is, from its signature, not its name.
fn sniff_format(head: &[u8]) -> Option<&'static str> {
    if convert::is_mobi(head) {
        Some("mobi")
    } else if head.starts_with(b"%PDF-") {
        Some("pdf")
    } else if head.starts_with(b"PK\x03\x04") {
        Some("epub")
    } else {
        None
    }
}

fn content_hash(bytes: &[u8]) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// Writes `bytes` into app storage as books/<hash>.<ext> (once; reused if already there).
fn store_book(app: &tauri::AppHandle, hash: &str, ext: &str, bytes: &[u8]) -> Result<String, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?.join("books");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let dest = dir.join(format!("{hash}.{ext}"));
    if !dest.exists() {
        let tmp = dir.join(format!("{hash}.{ext}.tmp"));
        fs::write(&tmp, bytes).map_err(|e| format!("Could not save the book: {}", e))?;
        fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
    }
    Ok(dest.to_string_lossy().into_owned())
}

/// Turns a picked file into something the reader can open, and says which reader to use.
/// - EPUB and PDF open in place on desktop; Android's content:// picks are copied into app
///   storage (the read grant expires, and parsers can't open URIs).
/// - MOBI/AZW3 are converted once into an EPUB in app storage (see convert.rs).
/// The format comes from the file's signature, not its extension.
/// Async so it runs off the main thread, which the fs plugin needs on Android.
#[tauri::command]
async fn import_book(app: tauri::AppHandle, app_state: tauri::State<'_, AppState>, path: String) -> Result<ImportedBook, String> {
    let is_uri = path.starts_with("content://");

    // Read the whole file only when it has to be copied or converted; otherwise just the header
    let read_all = |p: &str| -> Result<Vec<u8>, String> {
        #[cfg(target_os = "android")]
        if p.starts_with("content://") {
            use tauri_plugin_fs::{FilePath, FsExt};
            let uri: FilePath = p.parse().map_err(|_| "Invalid book location.".to_string())?;
            return app.fs().read(uri).map_err(|e| format!("Could not read the selected book: {}", e));
        }
        let meta = fs::metadata(p).map_err(|e| format!("Could not read the selected book: {}", e))?;
        if meta.len() as usize > MAX_BOOK_BYTES {
            return Err("This book is too large to open (over 300 MB).".into());
        }
        fs::read(p).map_err(|e| format!("Could not read the selected book: {}", e))
    };

    let (format, bytes) = if is_uri {
        let bytes = read_all(&path)?;
        (sniff_format(&bytes), Some(bytes))
    } else {
        let mut head = [0u8; 80];
        let n = {
            use std::io::Read;
            let mut f = File::open(&path).map_err(|e| format!("Could not read the selected book: {}", e))?;
            f.read(&mut head).map_err(|e| e.to_string())?
        };
        (sniff_format(&head[..n]), None)
    };
    if bytes.as_ref().is_some_and(|b| b.len() > MAX_BOOK_BYTES) {
        return Err("This book is too large to open (over 300 MB).".into());
    }

    match format {
        Some("mobi") => {
            let bytes = match bytes { Some(b) => b, None => read_all(&path)? };
            let hash = content_hash(&bytes);
            // Versioned name: improving the converter re-converts books added by older versions
            let name = format!("{hash}-k{}", convert::CONVERTER_VERSION);
            let epub = convert::read_kindle(&bytes)?.to_epub()?;
            let new_path = store_book(&app, &name, "epub", &epub)?;
            upgrade_converted(&app, &app_state, &hash, &new_path);
            Ok(ImportedBook { path: new_path, format: "epub".into() })
        }
        Some(kind @ ("epub" | "pdf")) => match bytes {
            Some(b) => Ok(ImportedBook { path: store_book(&app, &content_hash(&b), kind, &b)?, format: kind.into() }),
            None => Ok(ImportedBook { path, format: kind.into() }),
        },
        _ => Err("Lizard can open EPUB, PDF, MOBI and AZW3 books. This file isn't one of those.".into()),
    }
}

/// Moves a book converted by an older converter (books/<hash>.epub or <hash>-k<N>.epub) to the
/// new conversion: its library entry, bookmarks, highlights and notes follow, the old file goes.
fn upgrade_converted(app: &tauri::AppHandle, app_state: &AppState, hash: &str, new_path: &str) {
    let Ok(dir) = app.path().app_data_dir().map(|d| d.join("books")) else { return };
    let mut olds = vec![dir.join(format!("{hash}.epub"))];
    for v in 1..convert::CONVERTER_VERSION {
        olds.push(dir.join(format!("{hash}-k{v}.epub")));
    }
    let db = app_state.db.lock().unwrap();
    for old in olds.into_iter().filter(|p| p.exists()) {
        let old_s = old.to_string_lossy().to_string();
        let taken: bool = db.query_row("SELECT COUNT(*) FROM books WHERE file_path = ?1", rusqlite::params![new_path], |r| r.get::<_, i64>(0)).unwrap_or(0) > 0;
        if !taken {
            for table in ["books", "bookmarks", "highlights", "journal_entries"] {
                let _ = db.execute(&format!("UPDATE {table} SET file_path = ?1 WHERE file_path = ?2"), rusqlite::params![new_path, old_s]);
            }
        }
        let _ = fs::remove_file(&old);
    }
}

/// Removes a book from the library with its bookmarks, highlights, notes, review and reading
/// history. Lizard's own copy (in its books folder: Android imports, converted Kindle books) is
/// deleted; a file elsewhere (the user's own folders on desktop) is never touched.
#[tauri::command]
fn remove_book(app: tauri::AppHandle, book_id: i64, state: tauri::State<BookState>, app_state: tauri::State<AppState>) -> Result<(), String> {
    let path: String = {
        let db = app_state.db.lock().unwrap();
        db.query_row("SELECT file_path FROM books WHERE id = ?1", rusqlite::params![book_id], |r| r.get(0))
            .map_err(|_| "This book isn't in the library.".to_string())?
    };
    // If it's the open book, close it first
    {
        let mut open = state.file_path.lock().unwrap();
        if open.as_deref() == Some(path.as_str()) {
            *state.doc.lock().unwrap() = None;
            *state.pdf_page.lock().unwrap() = None;
            *open = None;
        }
    }
    {
        let mut db = app_state.db.lock().unwrap();
        let tx = db.transaction().map_err(|e| e.to_string())?;
        for table in ["bookmarks", "highlights", "journal_entries"] {
            tx.execute(&format!("DELETE FROM {table} WHERE file_path = ?1"), rusqlite::params![path]).map_err(|e| e.to_string())?;
        }
        tx.execute("DELETE FROM book_reviews WHERE book_id = ?1", rusqlite::params![book_id]).map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM reading_sessions WHERE book_id = ?1", rusqlite::params![book_id]).map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM books WHERE id = ?1", rusqlite::params![book_id]).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
    }
    if let Ok(books_dir) = app.path().app_data_dir().map(|d| d.join("books")) {
        let file = std::path::Path::new(&path);
        if file.parent() == Some(books_dir.as_path()) && file.is_file() {
            let _ = fs::remove_file(file);
        }
    }
    Ok(())
}

/// Raw bytes of a PDF in the library (for pdf.js). Only paths already registered as books
/// can be read, so the page can't use this to read arbitrary files.
#[tauri::command(async)]
fn read_pdf(path: String, app_state: tauri::State<AppState>) -> Result<tauri::ipc::Response, String> {
    {
        let db = app_state.db.lock().unwrap();
        let known: Option<String> = db
            .query_row("SELECT format FROM books WHERE file_path = ?1", rusqlite::params![path], |r| r.get(0))
            .ok();
        if known.as_deref() != Some("pdf") {
            return Err("This PDF isn't in your library.".into());
        }
    }
    let meta = fs::metadata(&path).map_err(|e| format!("Could not open the PDF: {}", e))?;
    if meta.len() as usize > MAX_BOOK_BYTES {
        return Err("This PDF is too large to open (over 300 MB).".into());
    }
    fs::read(&path).map(tauri::ipc::Response::new).map_err(|e| format!("Could not open the PDF: {}", e))
}

/// Adds (or refreshes) a PDF in the library and makes it the open book. Returns the saved page.
#[tauri::command]
fn open_pdf(path: String, title: String, author: String, cover: String,
            state: tauri::State<BookState>, app_state: tauri::State<AppState>) -> Result<usize, String> {
    let head = {
        use std::io::Read;
        let mut head = [0u8; 8];
        File::open(&path).and_then(|mut f| f.read(&mut head)).map(|_| head).unwrap_or([0; 8])
    };
    if sniff_format(&head) != Some("pdf") {
        return Err("This file isn't a PDF.".into());
    }
    let title: String = title.trim().chars().take(300).collect();
    let author: String = author.trim().chars().take(300).collect();
    // Only a small image data URI is accepted as a cover
    let cover = if cover.starts_with("data:image/") && cover.len() < 400_000 { cover } else { String::new() };
    let page: usize = {
        let db = app_state.db.lock().unwrap();
        let known: Option<usize> = db
            .query_row("SELECT current_spine_index FROM books WHERE file_path = ?1", rusqlite::params![path], |r| r.get(0))
            .ok();
        match known {
            Some(p) => {
                db.execute("UPDATE books SET last_opened = CURRENT_TIMESTAMP, format = 'pdf' WHERE file_path = ?1", rusqlite::params![path])
                    .map_err(|e| e.to_string())?;
                p
            }
            None => {
                db.execute(
                    "INSERT INTO books (file_path, title, author, cover_base64, format) VALUES (?1, ?2, ?3, ?4, 'pdf')",
                    rusqlite::params![path, if title.is_empty() { "Untitled PDF".to_string() } else { title }, if author.is_empty() { "Unknown Author".to_string() } else { author }, cover],
                ).map_err(|e| format!("Failed to register book in database: {}", e))?;
                0
            }
        }
    };
    *state.doc.lock().unwrap() = None;
    *state.file_path.lock().unwrap() = Some(path);
    *state.pdf_page.lock().unwrap() = Some(page);
    Ok(page)
}

/// Saves the open PDF's title, author and cover (read from the document after import).
#[tauri::command]
fn set_pdf_info(title: String, author: String, cover: String, state: tauri::State<BookState>, app_state: tauri::State<AppState>) -> Result<(), String> {
    if state.pdf_page.lock().unwrap().is_none() {
        return Err("The open book isn't a PDF.".into());
    }
    let path = state.file_path.lock().unwrap().clone().ok_or_else(|| "No book is currently open.".to_string())?;
    let title: String = title.trim().chars().take(300).collect();
    let author: String = author.trim().chars().take(300).collect();
    let cover = if cover.starts_with("data:image/") && cover.len() < 400_000 { cover } else { String::new() };
    let db = app_state.db.lock().unwrap();
    db.execute(
        "UPDATE books SET title = CASE WHEN ?1 = '' THEN title ELSE ?1 END,
                          author = CASE WHEN ?2 = '' THEN author ELSE ?2 END,
                          cover_base64 = CASE WHEN ?3 = '' THEN cover_base64 ELSE ?3 END
         WHERE file_path = ?4",
        rusqlite::params![title, author, cover, path],
    ).map_err(|e| e.to_string())?;
    Ok(())
}

/// Remembers the current PDF page (0-based) for reopening, bookmarks and notes.
#[tauri::command]
fn set_pdf_page(page: usize, state: tauri::State<BookState>, app_state: tauri::State<AppState>) -> Result<(), String> {
    let path = state.file_path.lock().unwrap().clone().ok_or_else(|| "No book is currently open.".to_string())?;
    let mut slot = state.pdf_page.lock().unwrap();
    if slot.is_none() {
        return Err("The open book isn't a PDF.".into());
    }
    *slot = Some(page);
    let db = app_state.db.lock().unwrap();
    db.execute("UPDATE books SET current_spine_index = ?1 WHERE file_path = ?2", rusqlite::params![page, path])
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn open_dictionary(app: &tauri::AppHandle) -> Result<Connection, String> {
    use tauri::path::BaseDirectory;
    let path = app
        .path()
        .resolve("assets/dictionary.sqlite", BaseDirectory::Resource)
        .map_err(|e| format!("Failed to resolve dictionary path: {}", e))?;
    // Android keeps resources packed inside the APK (asset://), which SQLite can't open.
    #[cfg(target_os = "android")]
    let path = extract_android_dictionary(app, &path)?;
    Connection::open_with_flags(
        &path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("Failed to open dictionary at {}: {}", path.display(), e))
}

fn query_dictionary(conn: &Connection, word: &str) -> Result<Vec<DictEntry>, String> {
    use std::io::Read;
    let mut stmt = conn
        .prepare_cached("SELECT word, pos, defs FROM entries WHERE key = ?1 ORDER BY rowid")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(rusqlite::params![word.trim().to_lowercase()], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, Vec<u8>>(2)?))
        })
        .map_err(|e| e.to_string())?;

    let mut entries = Vec::new();
    for row in rows {
        let (word, pos, compressed) = row.map_err(|e| e.to_string())?;
        let mut json = String::new();
        flate2::read::ZlibDecoder::new(&compressed[..])
            .read_to_string(&mut json)
            .map_err(|e| format!("Corrupt dictionary entry: {}", e))?;
        let definitions: Vec<String> =
            serde_json::from_str(&json).map_err(|e| format!("Corrupt dictionary entry: {}", e))?;
        entries.push(DictEntry { pos, word, definitions, form_of: None, source: "webster", synonyms: Vec::new() });
    }
    Ok(entries)
}

/// Most synonyms shown for one word and part of speech
const MAX_SYNONYMS: usize = 8;

/// Open English WordNet entries for `key` (lowercase): one per part of speech, each sense's
/// definition with its first example, and synonyms from the senses' other words.
/// Empty for an older dictionary without the wn_* tables.
fn query_wordnet(conn: &Connection, key: &str) -> Result<Vec<DictEntry>, String> {
    let Ok(mut words) = conn.prepare_cached("SELECT word, pos, synsets FROM wn_words WHERE key = ?1 ORDER BY rowid")
    else {
        return Ok(Vec::new());
    };
    let rows: Vec<(String, String, String)> = words
        .query_map(rusqlite::params![key], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .collect();
    let mut synset = conn
        .prepare_cached("SELECT def, example, words FROM wn_synsets WHERE id = ?1")
        .map_err(|e| e.to_string())?;
    let mut entries = Vec::new();
    for (word, pos, ids) in rows {
        let (mut definitions, mut synonyms) = (Vec::new(), Vec::<String>::new());
        for id in ids.split(',').filter_map(|i| i.parse::<i64>().ok()) {
            let Ok((def, example, members)) = synset.query_row(rusqlite::params![id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
            }) else {
                continue;
            };
            definitions.push(if example.is_empty() { def } else { format!("{def} — “{example}”") });
            for m in members.split('|') {
                if synonyms.len() < MAX_SYNONYMS && !m.eq_ignore_ascii_case(&word) && !synonyms.iter().any(|s| s == m) {
                    synonyms.push(m.to_string());
                }
            }
        }
        if !definitions.is_empty() {
            entries.push(DictEntry { pos, word, definitions, form_of: None, source: "wordnet", synonyms });
        }
    }
    Ok(entries)
}

/// Both sources for one word: modern (WordNet) first, then Webster's 1913.
fn query_all(conn: &Connection, key: &str) -> Result<Vec<DictEntry>, String> {
    let mut entries = query_wordnet(conn, key)?;
    entries.extend(query_dictionary(conn, key)?);
    Ok(entries)
}

/// Base words of an inflected word from the word_forms table: [(lemma, labels)].
/// Empty for an older dictionary without the table.
fn query_word_forms(conn: &Connection, form: &str) -> Vec<(String, String)> {
    let Ok(mut stmt) = conn.prepare_cached("SELECT lemma, labels FROM word_forms WHERE form = ?1 ORDER BY rowid")
    else {
        return Vec::new();
    };
    stmt.query_map(rusqlite::params![form], |r| Ok((r.get(0)?, r.get(1)?)))
        .map(|rows| rows.filter_map(Result::ok).collect())
        .unwrap_or_default()
}

/// Most base words shown for one inflected form ("leaves" → leaf, leave)
const MAX_BASE_WORDS: usize = 2;

/// Entries for `word`: the word itself, then its base word(s) — from the word_forms table,
/// or, when neither finds anything, from suffix rules (kept only if the dictionary has them).
fn lookup_entries(conn: &Connection, word: &str) -> Result<Vec<DictEntry>, String> {
    lookup_with(conn, word, query_all)
}

/// Entries for `word` from one dictionary (`query` reads its entries for a lowercase key):
/// the word itself, then its base word(s) from the word_forms table, or, when neither finds
/// anything, from suffix rules (kept only if the dictionary has them).
fn lookup_with(
    conn: &Connection,
    word: &str,
    query: fn(&Connection, &str) -> Result<Vec<DictEntry>, String>,
) -> Result<Vec<DictEntry>, String> {
    let key = word.trim().to_lowercase();
    let mut entries = query(conn, &key)?;
    let mut bases: Vec<(String, String)> = query_word_forms(conn, &key)
        .into_iter()
        .map(|(lemma, labels)| (lemma, lemma::describe(&labels)))
        .collect();
    if entries.is_empty() && bases.is_empty() {
        for (base, label) in lemma::candidates(&key) {
            if bases.len() < MAX_BASE_WORDS && !query(conn, &base)?.is_empty() {
                bases.push((base, lemma::describe(label)));
            }
        }
    }
    for (lemma, label) in bases.into_iter().take(MAX_BASE_WORDS) {
        let note = format!("{} of {}", label, lemma);
        for mut e in query(conn, &lemma)? {
            e.form_of = Some(note.clone());
            entries.push(e);
        }
    }
    Ok(entries)
}

pub struct AppState {
    pub db: Mutex<Connection>,
}

/// Looks a word up: in the dictionary pack first when one is installed and `use_pack` is on,
/// otherwise (or when the pack lacks the word) in the bundled dictionary.
#[tauri::command(async)]
fn lookup_word(
    word: String,
    use_pack: Option<bool>,
    dict_state: tauri::State<DictionaryState>,
    pack_state: tauri::State<dict_pack::DictPackState>,
) -> Result<Vec<DictEntry>, String> {
    if use_pack.unwrap_or(true) {
        if let Some(pack) = pack_state.conn.lock().unwrap().as_ref() {
            let entries = lookup_with(pack, &word, dict_pack::query_pack)?;
            if !entries.is_empty() {
                return Ok(entries);
            }
        }
    }
    let guard = dict_state.conn.lock().unwrap();
    let conn = guard.as_ref().ok_or_else(|| "The offline dictionary is not available.".to_string())?;

    let entries = lookup_entries(conn, &word)?;
    if entries.is_empty() {
        Err("Word not found in local dictionary.".to_string())
    } else {
        Ok(entries)
    }
}

/// Title of the chapter currently open: the table-of-contents entry (searched recursively)
/// whose file matches the current spine item, or "Chapter N" when the TOC has no match.
#[tauri::command(async)]
fn current_chapter_title(state: tauri::State<BookState>) -> Result<String, String> {
    let doc_slot = state.doc.lock().unwrap();
    let doc = doc_slot.as_ref().ok_or_else(|| "No book is currently open.".to_string())?;
    let index = doc.get_current_chapter();
    let path = doc
        .spine
        .get(index)
        .and_then(|item| doc.resources.get(&item.idref))
        .map(|res| res.path.to_string_lossy().replace('\\', "/"))
        .unwrap_or_default();

    fn find(points: &[epub::doc::NavPoint], path: &str) -> Option<String> {
        for p in points {
            let content = p.content.to_string_lossy().replace('\\', "/");
            let file = content.split('#').next().unwrap_or("");
            if !file.is_empty() && !path.is_empty() && (path.ends_with(file) || file.ends_with(path)) {
                let label = p.label.trim();
                if !label.is_empty() { return Some(label.to_string()); }
            }
            if let Some(found) = find(&p.children, path) { return Some(found); }
        }
        None
    }

    Ok(find(&doc.toc, &path).unwrap_or_else(|| format!("Chapter {}", index + 1)))
}

/// Where the reader is: spine index and spine length (for the footer and the bookmark toggle).
#[derive(Serialize)]
pub struct ChapterPosition {
    pub index: usize,
    pub total: usize,
}

#[tauri::command]
fn chapter_position(state: tauri::State<BookState>) -> Result<ChapterPosition, String> {
    let doc_slot = state.doc.lock().unwrap();
    let doc = doc_slot.as_ref().ok_or_else(|| "No book is currently open.".to_string())?;
    Ok(ChapterPosition { index: doc.get_current_chapter(), total: doc.spine.len() })
}

#[derive(Serialize, Debug, PartialEq)]
pub struct SearchHit {
    pub spine_index: usize,
    /// Text around the match; `match_start..match_end` are char offsets of the match inside it
    pub snippet: String,
    pub match_start: usize,
    pub match_end: usize,
    /// Which occurrence of the query this is within its chapter (0-based), so the reader can find it
    pub occurrence: usize,
}

const SEARCH_MAX_HITS: usize = 200;
const SNIPPET_CONTEXT: usize = 40; // chars either side

static TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<head[\s>].*?</head>|<script.*?</script>|<style.*?</style>|<[^>]*>").unwrap());
static WS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

/// Visible text of a chapter: tags dropped, common entities decoded, whitespace collapsed
/// (the same way the browser collapses it, so occurrences line up with the rendered page).
fn chapter_plain_text(html: &str) -> String {
    let text = TAG_RE.replace_all(html, ""); // "" not " ": inline tags mustn't split words (matches the DOM text)
    let text = text
        .replace("&nbsp;", " ").replace("&#160;", " ")
        .replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"")
        .replace("&#39;", "'").replace("&apos;", "'").replace("&amp;", "&");
    WS_RE.replace_all(&text, " ").trim().to_string()
}

/// Case-insensitive search of one chapter's text. Appends to `hits`; returns false once the cap is hit.
fn search_text(text: &str, query_lower: &[char], spine_index: usize, hits: &mut Vec<SearchHit>) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let lower: Vec<char> = chars.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let n = query_lower.len();
    if n == 0 || lower.len() < n { return true; }
    let mut occurrence = 0;
    let mut i = 0;
    while i + n <= lower.len() {
        if lower[i..i + n] == *query_lower {
            if hits.len() >= SEARCH_MAX_HITS { return false; }
            let start = i.saturating_sub(SNIPPET_CONTEXT);
            let end = (i + n + SNIPPET_CONTEXT).min(chars.len());
            hits.push(SearchHit {
                spine_index,
                snippet: chars[start..end].iter().collect(),
                match_start: i - start,
                match_end: i - start + n,
                occurrence,
            });
            occurrence += 1;
            i += n;
        } else {
            i += 1;
        }
    }
    true
}

/// Searches every chapter of the open book. Runs off the main thread; capped at SEARCH_MAX_HITS.
#[tauri::command(async)]
fn search_book(query: String, state: tauri::State<BookState>) -> Result<Vec<SearchHit>, String> {
    let query_lower: Vec<char> = query.trim().to_lowercase().chars().collect();
    if query_lower.len() < 2 { return Ok(Vec::new()); }
    let mut doc_slot = state.doc.lock().unwrap();
    let doc = doc_slot.as_mut().ok_or_else(|| "No book is currently open.".to_string())?;
    let ids: Vec<String> = doc.spine.iter().map(|s| s.idref.clone()).collect();
    let mut hits = Vec::new();
    for (index, id) in ids.iter().enumerate() {
        let Some((html, _)) = doc.get_resource_str(id) else { continue };
        if !search_text(&chapter_plain_text(&html), &query_lower, index, &mut hits) { break; }
    }
    Ok(hits)
}

#[tauri::command(async)]
fn open_epub(path: String, state: tauri::State<BookState>, app_state: tauri::State<AppState>) -> Result<String, String> {
    *state.pdf_page.lock().unwrap() = None;
    let mut doc = EpubDoc::new(&path)
        .map_err(|e| format!("Failed to parse EPUB: {}", e))?;

    // The DB lock is scoped so it is released before the book locks are taken
    // (other commands lock doc -> db; holding db -> doc here could deadlock).
    let saved_index: usize = {
        let db = app_state.db.lock().unwrap();

        let known: Option<usize> = db
            .query_row(
                "SELECT current_spine_index FROM books WHERE file_path = ?1",
                rusqlite::params![path],
                |row| row.get(0),
            )
            .ok();

        match known {
            Some(index) => {
                // Already in the library: just bump last_opened, no cover re-encoding
                db.execute(
                    "UPDATE books SET last_opened = CURRENT_TIMESTAMP WHERE file_path = ?1",
                    rusqlite::params![path],
                ).map_err(|e| format!("Failed to update book in database: {}", e))?;
                index
            }
            None => {
                let title = doc.get_title().unwrap_or_else(|| "Unknown Title".to_string());
                let author = doc
                    .mdata("creator")
                    .map(|metadata| metadata.value.clone())
                    .unwrap_or_else(|| "Unknown Author".to_string());
                let cover_base64 = doc
                    .get_cover()
                    .map(|(bytes, mime)| cover_thumbnail(&bytes).unwrap_or_else(|| data_uri(&bytes, &mime)))
                    .unwrap_or_default();

                db.execute(
                    "INSERT INTO books (file_path, title, author, cover_base64) VALUES (?1, ?2, ?3, ?4)",
                    rusqlite::params![path, title, author, cover_base64],
                ).map_err(|e| format!("Failed to register book in database: {}", e))?;
                0
            }
        }
    };

    if saved_index > 0 {
        let _ = doc.set_current_chapter(saved_index);
    }

    let current_page = doc
        .get_current_str()
        .ok_or_else(|| "Could not extract the current chapter.".to_string())?;

    let mut cache = ResourceCache::for_doc(&doc);
    let html = process_chapter_html(&current_page.0, &mut doc, &mut cache);

    let mut doc_slot = state.doc.lock().unwrap();
    let mut path_slot = state.file_path.lock().unwrap();
    *doc_slot = Some(doc);
    *path_slot = Some(path);
    *state.resources.lock().unwrap() = cache;

    Ok(html)
}

#[tauri::command(async)]
fn next_chapter(state: tauri::State<BookState>, app_state: tauri::State<AppState>) -> Result<String, String> {
    let mut doc_slot = state.doc.lock().unwrap();
    let path_slot = state.file_path.lock().unwrap();

    if let (Some(doc), Some(path)) = (doc_slot.as_mut(), path_slot.as_ref()) {
        if doc.go_next() {
            let current_index = doc.get_current_chapter();

            let db = app_state.db.lock().unwrap();
            let _ = db.execute(
                "UPDATE books SET current_spine_index = ?1 WHERE file_path = ?2",
                rusqlite::params![current_index, path],
            );

            drop(db); // don't hold the DB while rendering
            let current_page = doc.get_current_str().ok_or_else(|| "Could not extract the chapter.".to_string())?;
            let html = process_chapter_html(&current_page.0, doc, &mut state.resources.lock().unwrap());
            Ok(html)
        } else {
            Err("You have reached the end of the book.".to_string())
        }
    } else {
        Err("No book is currently open.".to_string())
    }
}

#[tauri::command(async)]
fn previous_chapter(state: tauri::State<BookState>, app_state: tauri::State<AppState>) -> Result<String, String> {
    let mut doc_slot = state.doc.lock().unwrap();
    let path_slot = state.file_path.lock().unwrap();

    if let (Some(doc), Some(path)) = (doc_slot.as_mut(), path_slot.as_ref()) {
        if doc.go_prev() {
            let current_index = doc.get_current_chapter();

            let db = app_state.db.lock().unwrap();
            let _ = db.execute(
                "UPDATE books SET current_spine_index = ?1 WHERE file_path = ?2",
                rusqlite::params![current_index, path],
            );

            drop(db); // don't hold the DB while rendering
            let current_page = doc.get_current_str().ok_or_else(|| "Could not extract the chapter.".to_string())?;
            let html = process_chapter_html(&current_page.0, doc, &mut state.resources.lock().unwrap());
            Ok(html)
        } else {
            Err("You are already at the beginning of the book.".to_string())
        }
    } else {
        Err("No book is currently open.".to_string())
    }
}

#[tauri::command(async)]
fn goto_chapter(path: String, state: tauri::State<BookState>, app_state: tauri::State<AppState>) -> Result<String, String> {
    let mut doc_slot = state.doc.lock().unwrap();
    let path_slot = state.file_path.lock().unwrap();

    if let (Some(doc), Some(book_file_path)) = (doc_slot.as_mut(), path_slot.as_ref()) {
        let clean_path = path.split('#').next().unwrap_or(&path);

        let mut target_id = None;
        for (id, resource) in &doc.resources {
            let normalized_res = resource.path.to_string_lossy().replace("\\", "/");
            if normalized_res.ends_with(clean_path) {
                target_id = Some(id.clone());
                break;
            }
        }

        if let Some(id) = target_id {
            if let Some(index) = doc.spine.iter().position(|x| x.idref == id) {
                if !doc.set_current_chapter(index) {
                    return Err("Failed to navigate to the chapter index.".to_string());
                }

                let db = app_state.db.lock().unwrap();
                let _ = db.execute(
                    "UPDATE books SET current_spine_index = ?1 WHERE file_path = ?2",
                    rusqlite::params![index, book_file_path],
                );

                drop(db); // don't hold the DB while rendering
            let current_page = doc.get_current_str().ok_or_else(|| "Could not extract the chapter.".to_string())?;
                let html = process_chapter_html(&current_page.0, doc, &mut state.resources.lock().unwrap());
                return Ok(html);
            } else {
                return Err("Chapter found in resources, but not in the reading spine.".to_string());
            }
        } else {
            return Err("Could not locate the requested chapter file in the EPUB archive.".to_string());
        }
    } else {
        Err("No book is currently open.".to_string())
    }
}

#[tauri::command(async)]
fn goto_chapter_by_index(index: usize, state: tauri::State<BookState>, app_state: tauri::State<AppState>) -> Result<String, String> {
    let mut doc_slot = state.doc.lock().unwrap();
    let path_slot = state.file_path.lock().unwrap();

    if let (Some(doc), Some(book_file_path)) = (doc_slot.as_mut(), path_slot.as_ref()) {
        if !doc.set_current_chapter(index) {
            return Err("Failed to navigate to the chapter index.".to_string());
        }

        let db = app_state.db.lock().unwrap();
        let _ = db.execute(
            "UPDATE books SET current_spine_index = ?1 WHERE file_path = ?2",
            rusqlite::params![index, book_file_path],
        );

        drop(db); // don't hold the DB while rendering
            let current_page = doc.get_current_str().ok_or_else(|| "Could not extract the chapter.".to_string())?;
        let html = process_chapter_html(&current_page.0, doc, &mut state.resources.lock().unwrap());
        Ok(html)
    } else {
        Err("No book is currently open.".to_string())
    }
}

#[tauri::command]
fn save_highlight(
    highlight: HighlightData,
    state: tauri::State<BookState>,
    app_state: tauri::State<AppState>
) -> Result<i64, String> {
    let doc_slot = state.doc.lock().unwrap();
    let path_slot = state.file_path.lock().unwrap();

    if let (Some(doc), Some(file_path)) = (doc_slot.as_ref(), path_slot.as_ref()) {
        let current_spine_index = doc.get_current_chapter();
        let db = app_state.db.lock().unwrap();
        insert_highlight(&db, file_path, current_spine_index, &highlight)
            .map_err(|e| format!("Failed to save highlight: {}", e))
    } else {
        Err("No book is currently open.".to_string())
    }
}

#[tauri::command(async)]
fn get_chapter_highlights(state: tauri::State<BookState>, app_state: tauri::State<AppState>) -> Result<Vec<HighlightData>, String> {
    let doc_slot = state.doc.lock().unwrap();
    let path_slot = state.file_path.lock().unwrap();

    if let (Some(doc), Some(file_path)) = (doc_slot.as_ref(), path_slot.as_ref()) {
        let current_spine_index = doc.get_current_chapter();
        let db = app_state.db.lock().unwrap();
        chapter_highlights(&db, file_path, current_spine_index)
            .map_err(|e| format!("Failed to load highlights: {}", e))
    } else {
        Err("No book is currently open.".to_string())
    }
}

#[tauri::command]
fn delete_highlight(id: i64, app_state: tauri::State<AppState>) -> Result<(), String> {
    let db = app_state.db.lock().unwrap();
    db.execute(
        "DELETE FROM highlights WHERE id = ?1",
        rusqlite::params![id],
    ).map_err(|e| format!("Failed to delete highlight: {}", e))?;

    Ok(())
}

#[tauri::command]
fn save_bookmark(label: String, position: Option<f64>, state: tauri::State<BookState>, app_state: tauri::State<AppState>) -> Result<i64, String> {
    let doc_slot = state.doc.lock().unwrap();
    let path_slot = state.file_path.lock().unwrap();

    let pdf_page = *state.pdf_page.lock().unwrap();
    let current = doc_slot.as_ref().map(|d| d.get_current_chapter()).or(pdf_page);
    if let (Some(current_index), Some(file_path)) = (current, path_slot.as_ref()) {
        let db = app_state.db.lock().unwrap();
        
        db.execute(
            "INSERT INTO bookmarks (file_path, spine_index, label, position) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![file_path, current_index, label, position.unwrap_or(0.0).clamp(0.0, 1.0)],
        ).map_err(|e| e.to_string())?;

        Ok(db.last_insert_rowid())
    } else {
        Err("No book is currently open.".to_string())
    }
}

#[tauri::command]
fn delete_bookmark(id: i64, app_state: tauri::State<AppState>) -> Result<(), String> {
    let db = app_state.db.lock().unwrap();
    db.execute("DELETE FROM bookmarks WHERE id = ?1", rusqlite::params![id])
        .map_err(|e| format!("Failed to delete bookmark: {}", e))?;
    Ok(())
}

#[tauri::command]
fn get_bookmarks(state: tauri::State<BookState>, app_state: tauri::State<AppState>) -> Result<Vec<BookmarkData>, String> {
    let path_slot = state.file_path.lock().unwrap();
    if let Some(file_path) = path_slot.as_ref() {
        let db = app_state.db.lock().unwrap();
        let mut stmt = db.prepare("SELECT id, spine_index, label, datetime(created_at, 'localtime'), position FROM bookmarks WHERE file_path = ?1 ORDER BY spine_index ASC, position ASC").unwrap();
        
        let bookmark_iter = stmt.query_map(rusqlite::params![file_path], |row| {
            Ok(BookmarkData {
                id: row.get(0)?,
                spine_index: row.get(1)?,
                label: row.get(2)?,
                created_at: row.get(3)?,
                position: row.get(4)?,
            })
        }).unwrap();

        Ok(bookmark_iter.filter_map(Result::ok).collect())
    } else {
        Err("No book is open.".to_string())
    }
}

#[tauri::command]
fn save_journal(content: String, state: tauri::State<BookState>, app_state: tauri::State<AppState>) -> Result<i64, String> {
    let doc_slot = state.doc.lock().unwrap();
    let path_slot = state.file_path.lock().unwrap();

    let pdf_page = *state.pdf_page.lock().unwrap();
    let current = doc_slot.as_ref().map(|d| d.get_current_chapter()).or(pdf_page);
    if let (Some(current_index), Some(file_path)) = (current, path_slot.as_ref()) {
        let db = app_state.db.lock().unwrap();
        
        db.execute(
            "INSERT INTO journal_entries (file_path, spine_index, content) VALUES (?1, ?2, ?3)",
            rusqlite::params![file_path, current_index, content],
        ).map_err(|e| e.to_string())?;

        Ok(db.last_insert_rowid())
    } else {
        Err("No book is currently open.".to_string())
    }
}

#[tauri::command]
fn get_journals(state: tauri::State<BookState>, app_state: tauri::State<AppState>) -> Result<Vec<JournalData>, String> {
    let path_slot = state.file_path.lock().unwrap();
    if let Some(file_path) = path_slot.as_ref() {
        let db = app_state.db.lock().unwrap();
        let mut stmt = db.prepare("SELECT id, spine_index, content, datetime(created_at, 'localtime') FROM journal_entries WHERE file_path = ?1 ORDER BY created_at DESC").unwrap();
        
        let iter = stmt.query_map(rusqlite::params![file_path], |row| {
            Ok(JournalData {
                id: row.get(0)?,
                spine_index: row.get(1)?,
                content: row.get(2)?,
                created_at: row.get(3)?,
            })
        }).unwrap();

        Ok(iter.filter_map(Result::ok).collect())
    } else {
        Err("No book is open.".to_string())
    }
}

#[tauri::command]
fn start_session(state: tauri::State<BookState>, app_state: tauri::State<AppState>) -> Result<i64, String> {
    let path_slot = state.file_path.lock().unwrap();
    if let Some(file_path) = path_slot.as_ref() {
        let db = app_state.db.lock().unwrap();
        
        let book_id: i64 = db.query_row(
            "SELECT id FROM books WHERE file_path = ?1",
            rusqlite::params![file_path],
            |row| row.get(0)
        ).map_err(|e| format!("Book not found in DB: {}", e))?;

        db.execute(
            "INSERT INTO reading_sessions (book_id, start_time, end_time) VALUES (?1, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)",
            rusqlite::params![book_id],
        ).map_err(|e| format!("Failed to start session: {}", e))?;

        Ok(db.last_insert_rowid())
    } else {
        Err("No book is currently open.".to_string())
    }
}

#[tauri::command]
fn record_page_turns(session_id: i64, count: i64, app_state: tauri::State<AppState>) -> Result<(), String> {
    if count <= 0 {
        return Ok(());
    }
    let db = app_state.db.lock().unwrap();
    db.execute(
        "UPDATE reading_sessions SET pages_turned = pages_turned + ?2, end_time = CURRENT_TIMESTAMP WHERE session_id = ?1",
        rusqlite::params![session_id, count.min(10_000)],
    ).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
fn record_page_turn(session_id: i64, app_state: tauri::State<AppState>) -> Result<(), String> {
    let db = app_state.db.lock().unwrap();
    db.execute(
        "UPDATE reading_sessions SET pages_turned = pages_turned + 1, end_time = CURRENT_TIMESTAMP WHERE session_id = ?1",
        rusqlite::params![session_id],
    ).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command(async)]
fn get_reading_stats(state: tauri::State<BookState>, app_state: tauri::State<AppState>) -> Result<ReadingStats, String> {
    let path_slot = state.file_path.lock().unwrap();
    if let Some(file_path) = path_slot.as_ref() {
        let db = app_state.db.lock().unwrap();
        
        let mut stmt = db.prepare(
            "SELECT 
                IFNULL(SUM(pages_turned), 0), 
                IFNULL(SUM(strftime('%s', end_time) - strftime('%s', start_time)), 0),
                COUNT(session_id)
             FROM reading_sessions 
             JOIN books ON reading_sessions.book_id = books.id
             WHERE books.file_path = ?1"
        ).map_err(|e| e.to_string())?;

        let (total_pages, total_seconds, total_sessions) = stmt
            .query_row(rusqlite::params![file_path], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap_or((0, 0, 0));

        // Annotation counts for this book (tables are fixed names, never user input)
        let count = |table: &str| -> i64 {
            db.query_row(
                &format!("SELECT COUNT(*) FROM {} WHERE file_path = ?1", table),
                rusqlite::params![file_path],
                |row| row.get(0),
            )
            .unwrap_or_else(|e| {
                eprintln!("Stats: could not count {}: {}", table, e);
                0
            })
        };

        let stats = ReadingStats {
            total_pages,
            total_seconds,
            total_sessions,
            total_bookmarks: count("bookmarks"),
            total_highlights: count("highlights"),
            total_notes: count("journal_entries"),
        };

        Ok(stats)
    } else {
        Err("No book is currently open.".to_string())
    }
}

// ---------- READING STATUS + END-OF-BOOK REVIEWS ----------

/// Genres offered in the review form (Reedsy's 35 popular genres, grouped as they group them).
/// Stored values are these display names, so adding genres later never breaks old reviews.
pub const GENRES: &[(&str, &[&str])] = &[
    ("Fiction", &[
        "Fantasy", "Science Fiction", "Dystopian", "Action & Adventure", "Mystery", "Horror",
        "Thriller & Suspense", "Historical Fiction", "Romance", "Women's Fiction", "LGBTQ+",
        "Contemporary Fiction", "Literary Fiction", "Magical Realism", "Graphic Novel",
        "Short Story", "Young Adult", "New Adult", "Children's Fiction",
    ]),
    ("Nonfiction", &[
        "Memoir & Autobiography", "Biography", "Food & Drink", "Art & Photography", "Self-help",
        "History", "Travel", "True Crime", "Humor", "Essays", "Guide/How-to",
        "Religion & Spirituality", "Humanities & Social Sciences", "Parenting & Families",
        "Science & Technology", "Children's Nonfiction",
    ]),
    ("Other", &["Other"]),
];

const MAX_TAGS: usize = 20;
const MAX_TAG_CHARS: usize = 40;
const MAX_COMMENT_CHARS: usize = 5000;

fn book_status(completed: bool, started: bool) -> &'static str {
    if completed { "completed" } else if started { "in_progress" } else { "not_started" }
}

/// Validates and normalises review input from the page (untrusted).
fn clean_review(rating: i64, genre: &str, tags: &[String], comment: &str) -> Result<(i64, String, Vec<String>, String), String> {
    if !(0..=5).contains(&rating) {
        return Err("Rating must be between 0 and 5 stars.".into());
    }
    let genre = genre.trim();
    if !genre.is_empty() && !GENRES.iter().any(|(_, list)| list.contains(&genre)) {
        return Err("Unknown genre.".into());
    }
    let mut clean: Vec<String> = Vec::new();
    for tag in tags {
        let t: String = tag.trim().trim_start_matches('#').trim().chars().take(MAX_TAG_CHARS).collect();
        if !t.is_empty() && !clean.iter().any(|c| c.eq_ignore_ascii_case(&t)) {
            clean.push(t);
        }
        if clean.len() == MAX_TAGS { break; }
    }
    let comment: String = comment.trim().chars().take(MAX_COMMENT_CHARS).collect();
    Ok((rating, genre.to_string(), clean, comment))
}

/// Id of the book open in the reader.
fn current_book_id(state: &BookState, db: &Connection) -> Result<i64, String> {
    let path = state.file_path.lock().unwrap().clone().ok_or_else(|| "No book is currently open.".to_string())?;
    db.query_row("SELECT id FROM books WHERE file_path = ?1", rusqlite::params![path], |r| r.get(0))
        .map_err(|_| "This book isn't in the library.".to_string())
}

fn resolve_book_id(book_id: Option<i64>, state: &BookState, db: &Connection) -> Result<i64, String> {
    match book_id {
        Some(id) => Ok(id),
        None => current_book_id(state, db),
    }
}

#[derive(Serialize)]
pub struct GenreGroup {
    pub label: String,
    pub genres: Vec<String>,
}

#[derive(Serialize)]
pub struct BookReview {
    pub book_id: i64,
    pub title: String,
    pub author: String,
    pub status: String,
    pub rating: i64,
    pub genre: String,
    pub tags: Vec<String>,
    pub comment: String,
    pub updated_at: Option<String>,
    pub has_review: bool,
    pub genres: Vec<GenreGroup>,
}

fn load_review(db: &Connection, book_id: i64) -> Result<BookReview, String> {
    db.query_row(
        "SELECT b.title, b.author, b.completed_at IS NOT NULL, b.started,
                r.book_id IS NOT NULL, IFNULL(r.rating, 0), IFNULL(r.genre, ''),
                IFNULL(r.tags, '[]'), IFNULL(r.comment, ''), r.updated_at
         FROM books b LEFT JOIN book_reviews r ON r.book_id = b.id WHERE b.id = ?1",
        rusqlite::params![book_id],
        |row| {
            let tags: String = row.get(7)?;
            Ok(BookReview {
                book_id,
                title: row.get::<_, Option<String>>(0)?.unwrap_or_else(|| "Unknown Title".into()),
                author: row.get::<_, Option<String>>(1)?.unwrap_or_else(|| "Unknown Author".into()),
                status: book_status(row.get(2)?, row.get(3)?).to_string(),
                has_review: row.get(4)?,
                rating: row.get(5)?,
                genre: row.get(6)?,
                tags: serde_json::from_str(&tags).unwrap_or_default(),
                comment: row.get(8)?,
                updated_at: row.get(9)?,
                genres: GENRES
                    .iter()
                    .map(|(label, list)| GenreGroup { label: label.to_string(), genres: list.iter().map(|g| g.to_string()).collect() })
                    .collect(),
            })
        },
    )
    .map_err(|_| "Book not found.".to_string())
}

/// Saves reading progress (0..1) for the open book; `turned` marks it started (first page turn).
#[tauri::command]
fn save_progress(progress: f64, turned: bool, state: tauri::State<BookState>, app_state: tauri::State<AppState>) -> Result<(), String> {
    let db = app_state.db.lock().unwrap();
    let id = current_book_id(&state, &db)?;
    let progress = if progress.is_finite() { progress.clamp(0.0, 1.0) } else { 0.0 };
    db.execute(
        "UPDATE books SET progress = ?1, started = CASE WHEN ?2 THEN 1 ELSE started END WHERE id = ?3",
        rusqlite::params![progress, turned, id],
    ).map_err(|e| e.to_string())?;
    Ok(())
}

/// Marks a book completed (or not). `book_id` None = the open book. Un-completing keeps the review.
#[tauri::command]
fn set_completed(book_id: Option<i64>, completed: bool, state: tauri::State<BookState>, app_state: tauri::State<AppState>) -> Result<(), String> {
    let db = app_state.db.lock().unwrap();
    let id = resolve_book_id(book_id, &state, &db)?;
    let sql = if completed {
        "UPDATE books SET completed_at = IFNULL(completed_at, CURRENT_TIMESTAMP), started = 1 WHERE id = ?1"
    } else {
        "UPDATE books SET completed_at = NULL WHERE id = ?1"
    };
    db.execute(sql, rusqlite::params![id]).map_err(|e| e.to_string())?;
    Ok(())
}

/// Review (or an empty one) plus status and the genre list. `book_id` None = the open book.
#[tauri::command]
fn get_review(book_id: Option<i64>, state: tauri::State<BookState>, app_state: tauri::State<AppState>) -> Result<BookReview, String> {
    let db = app_state.db.lock().unwrap();
    let id = resolve_book_id(book_id, &state, &db)?;
    load_review(&db, id)
}

#[tauri::command]
fn save_review(book_id: i64, rating: i64, genre: String, tags: Vec<String>, comment: String, app_state: tauri::State<AppState>) -> Result<BookReview, String> {
    let (rating, genre, tags, comment) = clean_review(rating, &genre, &tags, &comment)?;
    let db = app_state.db.lock().unwrap();
    let tags_json = serde_json::to_string(&tags).map_err(|e| e.to_string())?;
    db.execute(
        "INSERT INTO book_reviews (book_id, rating, genre, tags, comment, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, CURRENT_TIMESTAMP)
         ON CONFLICT(book_id) DO UPDATE SET rating = ?2, genre = ?3, tags = ?4, comment = ?5,
                                            updated_at = CURRENT_TIMESTAMP",
        rusqlite::params![book_id, rating, genre, tags_json, comment],
    ).map_err(|e| format!("Could not save the review: {}", e))?;
    load_review(&db, book_id)
}

#[tauri::command]
fn delete_review(book_id: i64, app_state: tauri::State<AppState>) -> Result<(), String> {
    let db = app_state.db.lock().unwrap();
    db.execute("DELETE FROM book_reviews WHERE book_id = ?1", rusqlite::params![book_id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Every tag used in any review, for suggestions (case-insensitively de-duplicated, sorted).
#[tauri::command]
fn get_all_tags(app_state: tauri::State<AppState>) -> Result<Vec<String>, String> {
    let db = app_state.db.lock().unwrap();
    let mut stmt = db.prepare("SELECT tags FROM book_reviews").map_err(|e| e.to_string())?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(|e| e.to_string())?;
    let mut all: Vec<String> = Vec::new();
    for json in rows.filter_map(Result::ok) {
        for t in serde_json::from_str::<Vec<String>>(&json).unwrap_or_default() {
            if !all.iter().any(|a| a.eq_ignore_ascii_case(&t)) { all.push(t); }
        }
    }
    all.sort_by_key(|t| t.to_lowercase());
    Ok(all)
}

// ---------- CHAPTER RENDERING ----------
// Resources are read from the EPUB only when a chapter actually references them.
// Stylesheets and CSS url() assets (mostly fonts) are shared by many chapters, so their
// final inlined form is cached for the lifetime of the open book.

static IMG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?:src|href|xlink:href)=["']([^"']+\.(?:jpg|jpeg|png|gif|svg))["']"#).unwrap()
});
static LINK_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"<link[^>]*href="([^"]+)"[^>]*>"#).unwrap());
static URL_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"url\(["']?([^"')]+)["']?\)"#).unwrap());

#[derive(Default)]
pub struct ResourceCache {
    /// (normalized path inside the EPUB, resource id); built once per book, no decompression
    index: Vec<(String, String)>,
    /// stylesheet id -> CSS text (None = not valid UTF-8 / unreadable)
    css: HashMap<String, Option<String>>,
    /// CSS url() id -> `url("data:...")` replacement
    css_urls: HashMap<String, Option<String>>,
}

impl ResourceCache {
    fn for_doc(doc: &EpubDoc<BufReader<File>>) -> Self {
        let index = doc
            .resources
            .iter()
            .map(|(id, res)| (res.path.to_string_lossy().replace('\\', "/"), id.clone()))
            .collect();
        ResourceCache { index, ..Default::default() }
    }

    /// Same matching rules as before: exact, normalized, by file name, then without ../ and ./
    fn resolve_id(&self, requested_path: &str) -> Option<String> {
        if requested_path.starts_with("data:") {
            return None;
        }
        let normalized = requested_path.replace('\\', "/");
        if let Some((_, id)) = self.index.iter().find(|(p, _)| p == requested_path || *p == normalized) {
            return Some(id.clone());
        }
        let filename = requested_path.split('/').last().unwrap_or(requested_path);
        let slash_name = format!("/{}", filename);
        if let Some((_, id)) = self.index.iter().find(|(p, _)| p.ends_with(filename) || p.contains(&slash_name)) {
            return Some(id.clone());
        }
        let clean_path = requested_path.replace("../", "").replace("./", "");
        if !clean_path.is_empty() {
            if let Some((_, id)) = self.index.iter().find(|(p, _)| p.ends_with(&clean_path)) {
                return Some(id.clone());
            }
        }
        None
    }
}

fn data_uri(bytes: &[u8], mime: &str) -> String {
    format!("data:{};base64,{}", mime, general_purpose::STANDARD.encode(bytes))
}

fn process_chapter_html(html: &str, doc: &mut EpubDoc<BufReader<File>>, cache: &mut ResourceCache) -> String {
    let mut processed_html = convert_images_to_data_uris(html, doc, cache);
    processed_html = inline_stylesheets(&processed_html, doc, cache);
    processed_html = convert_css_urls_in_styles(&processed_html, doc, cache);
    processed_html = wrap_content_with_styles(&processed_html);
    // Last: confine every <style> block (book stylesheets, the chapter's own styles and
    // our wrapper) to #epub-content, so a book can never restyle the app around it.
    scope_style_blocks(&processed_html)
}

// ---------- CSS SCOPING ----------
const BOOK_ROOT: &str = "#epub-content";

/// Finds each <style ...>...</style> block (case-insensitive) and scopes its CSS.
/// Plain substring search, not a capturing regex: chapters can be several MB once fonts
/// and images are inlined, and capture-group regex matching was ~30x slower on them.
fn scope_style_blocks(html: &str) -> String {
    let b = html.as_bytes();
    let mut out = String::with_capacity(html.len() + 1024);
    let mut pos = 0;
    while let Some(open_start) = find_tag_ci(b, pos, b"<style") {
        let Some(open_end) = memchr::memchr(b'>', &b[open_start..]).map(|i| open_start + i) else { break };
        let content_start = open_end + 1;
        let Some(content_end) = find_tag_ci(b, content_start, b"</style>") else { break };
        out.push_str(&html[pos..content_start]);
        out.push_str(&scope_css(&html[content_start..content_end]));
        pos = content_end; // "</style>" is copied with the next chunk
    }
    out.push_str(&html[pos..]);
    out
}

/// Rewrites CSS so every rule only applies inside the book container:
/// `body`/`html`/`:root` become `#epub-content`, other selectors get `#epub-content ` in front.
/// Recurses into @media/@supports/@container/@layer; leaves @font-face, @keyframes, @page,
/// @import etc. untouched. Strings and comments are respected; declarations are copied as-is.
fn scope_css(css: &str) -> String {
    let b = css.as_bytes();
    let mut out = String::with_capacity(css.len() + css.len() / 8);
    let mut i = 0;
    while i < b.len() {
        // Find the end of the prelude: '{' starts a block, ';' ends a statement (@import, @charset)
        let start = i;
        let mut end = None;
        let mut is_block = false;
        while i < b.len() {
            match b[i] {
                b'/' if b.get(i + 1) == Some(&b'*') => i = skip_comment(b, i),
                b'"' | b'\'' => i = skip_string(b, i),
                b'{' => { end = Some(i); is_block = true; break; }
                b';' => { end = Some(i); break; }
                b'}' => { end = Some(i); break; } // stray closer: copy through
                _ => i += 1,
            }
        }
        let Some(end) = end else { out.push_str(&css[start..]); break; };
        let prelude = &css[start..end];
        if !is_block {
            out.push_str(&css[start..=end]);
            i = end + 1;
            continue;
        }
        let close = matching_brace(b, end);
        let body = &css[end + 1..close.min(b.len())];
        // Leading whitespace and comments are copied through, not treated as selector text
        let pb = prelude.as_bytes();
        let mut k = 0;
        loop {
            while k < pb.len() && pb[k].is_ascii_whitespace() { k += 1; }
            if k + 1 < pb.len() && pb[k] == b'/' && pb[k + 1] == b'*' { k = skip_comment(pb, k); } else { break; }
        }
        let lead_ws = &prelude[..k];
        let trimmed = &prelude[k..];
        out.push_str(lead_ws);
        if let Some(at) = trimmed.strip_prefix('@') {
            let name: String = at.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-').collect::<String>().to_ascii_lowercase();
            out.push_str(trimmed);
            out.push('{');
            if matches!(name.as_str(), "media" | "supports" | "container" | "layer" | "document" | "-moz-document") {
                out.push_str(&scope_css(body));
            } else {
                out.push_str(body);
            }
        } else {
            out.push_str(&scope_selectors(trimmed));
            out.push('{');
            out.push_str(body);
        }
        if close < b.len() { out.push('}'); }
        i = close + 1;
    }
    out
}

/// Case-insensitive search for an ASCII tag like b"<style" (needle given in lowercase),
/// jumping between '<' characters with memchr instead of copying/lowercasing the input.
fn find_tag_ci(b: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    let mut i = from;
    while let Some(rel) = memchr::memchr(b'<', &b[i..]) {
        let at = i + rel;
        if b.len() - at >= needle.len() && b[at..at + needle.len()].eq_ignore_ascii_case(needle) {
            return Some(at);
        }
        i = at + 1;
    }
    None
}

fn skip_comment(b: &[u8], i: usize) -> usize {
    let mut j = i + 2;
    while j + 1 < b.len() && !(b[j] == b'*' && b[j + 1] == b'/') { j += 1; }
    (j + 2).min(b.len())
}

fn skip_string(b: &[u8], i: usize) -> usize {
    // Strings can be megabytes (inlined data: URIs), so jump with memchr rather than
    // stepping one byte at a time.
    let q = b[i];
    let mut j = i + 1;
    while let Some(rel) = memchr::memchr2(q, b'\\', &b[j.min(b.len())..]) {
        let at = j + rel;
        if b[at] == q { return at + 1; }
        j = at + 2; // skip the escaped character
    }
    b.len()
}

/// Index of the '}' matching the '{' at `open` (or b.len() if unbalanced).
fn matching_brace(b: &[u8], open: usize) -> usize {
    let mut depth = 0usize;
    let mut j = open;
    while j < b.len() {
        match b[j] {
            b'/' if b.get(j + 1) == Some(&b'*') => { j = skip_comment(b, j); continue; }
            b'"' | b'\'' => { j = skip_string(b, j); continue; }
            b'{' => depth += 1,
            b'}' => { depth -= 1; if depth == 0 { return j; } }
            _ => {}
        }
        j += 1;
    }
    b.len()
}

fn scope_selectors(prelude: &str) -> String {
    // Split on top-level commas only (not inside :is(a, b) or [attr="a,b"])
    let mut parts = Vec::new();
    let (mut depth, mut quote, mut last) = (0i32, None::<char>, 0usize);
    for (idx, ch) in prelude.char_indices() {
        match (quote, ch) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"') | (None, '\'') => quote = Some(ch),
            (None, '(') | (None, '[') => depth += 1,
            (None, ')') | (None, ']') => depth -= 1,
            (None, ',') if depth == 0 => { parts.push(&prelude[last..idx]); last = idx + 1; }
            _ => {}
        }
    }
    parts.push(&prelude[last..]);
    parts
        .into_iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .map(scope_selector)
        .collect::<Vec<_>>()
        .join(", ")
        + " "
}

fn scope_selector(sel: &str) -> String {
    if sel.starts_with(BOOK_ROOT) { return sel.to_string(); }
    // Drop leading html/body/:root compounds (with any classes/ids on them): they map to the book root
    let mut rest = sel;
    loop {
        let compound_end = rest.find(|c: char| c.is_whitespace() || c == '>' || c == '+' || c == '~').unwrap_or(rest.len());
        let compound = &rest[..compound_end];
        let tag: String = compound.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == ':' || *c == '-').collect::<String>().to_ascii_lowercase();
        if matches!(tag.as_str(), "html" | "body" | ":root") {
            rest = rest[compound_end..].trim_start_matches(|c: char| c.is_whitespace() || c == '>');
            if rest.is_empty() { return BOOK_ROOT.to_string(); }
        } else {
            break;
        }
    }
    format!("{} {}", BOOK_ROOT, rest)
}

fn convert_images_to_data_uris(html: &str, doc: &mut EpubDoc<BufReader<File>>, cache: &ResourceCache) -> String {
    let mut result = html.to_string();
    // Chapter images are rarely shared, so they are read on demand but not cached
    let mut seen: HashMap<String, Option<String>> = HashMap::new();

    for cap in IMG_RE.captures_iter(html) {
        let full_attr = &cap[0];
        let path = &cap[1];

        let uri = seen
            .entry(path.to_string())
            .or_insert_with(|| {
                cache
                    .resolve_id(path)
                    .and_then(|id| doc.get_resource(&id))
                    .map(|(bytes, mime)| data_uri(&bytes, &mime))
            })
            .clone();

        if let Some(uri) = uri {
            let new_attr = full_attr.replace(path, &uri);
            result = result.replace(full_attr, &new_attr);
        }
    }

    result
}

fn inline_stylesheets(html: &str, doc: &mut EpubDoc<BufReader<File>>, cache: &mut ResourceCache) -> String {
    let mut stylesheets = String::new();

    for cap in LINK_RE.captures_iter(html) {
        let href = &cap[1];
        let Some(id) = cache.resolve_id(href) else { continue };

        let css = cache
            .css
            .entry(id.clone())
            .or_insert_with(|| doc.get_resource(&id).and_then(|(bytes, _)| String::from_utf8(bytes).ok()));

        if let Some(css_text) = css {
            stylesheets.push_str("<style>");
            stylesheets.push_str(css_text);
            stylesheets.push_str("</style>");
        }
    }

    let mut result = LINK_RE.replace_all(html, "").to_string();

    if !stylesheets.is_empty() {
        if let Some(head_pos) = result.find("</head>") {
            result.insert_str(head_pos, &stylesheets);
        } else if let Some(body_pos) = result.find("<body") {
            if let Some(body_close) = result[body_pos..].find('>') {
                result.insert_str(body_pos + body_close + 1, &stylesheets);
            }
        } else {
            result = format!("{}{}", stylesheets, result);
        }
    }

    result
}

fn convert_css_urls_in_styles(html: &str, doc: &mut EpubDoc<BufReader<File>>, cache: &mut ResourceCache) -> String {
    let mut result = html.to_string();
    let mut done: std::collections::HashSet<String> = std::collections::HashSet::new();

    for cap in URL_RE.captures_iter(html) {
        let old_url = &cap[0];
        if !done.insert(old_url.to_string()) {
            continue; // replace() below already handled every occurrence
        }
        let Some(id) = cache.resolve_id(&cap[1]) else { continue };

        let replacement = cache
            .css_urls
            .entry(id.clone())
            .or_insert_with(|| doc.get_resource(&id).map(|(bytes, mime)| format!("url(\"{}\")", data_uri(&bytes, &mime))));

        if let Some(replacement) = replacement {
            result = result.replace(old_url, replacement);
        }
    }

    result
}

fn wrap_content_with_styles(html: &str) -> String {
    let wrapper = r#"<style>
        body {
            margin: 0;
            padding: 0;
            font-family: Georgia, serif;
            line-height: 1.6;
        }
        img {
            max-width: 100%;
            height: auto;
            display: block;
            margin: 10px 0;
        }
        table {
            width: 100%;
            border-collapse: collapse;
        }
        th, td {
            border: 1px solid #ddd;
            padding: 8px;
            text-align: left;
        }
        th {
            background-color: #f0f0f0;
        }
    </style>"#;

    format!("{}{}", wrapper, html)
}

fn init_db(app_handle: &tauri::AppHandle) -> Result<Connection, String> {
    let app_data_dir = app_handle
        .path()
        .app_data_dir()
        .map_err(|e| format!("Failed to resolve app data dir: {}", e))?;

    fs::create_dir_all(&app_data_dir)
        .map_err(|e| format!("Failed to create app data directory: {}", e))?;

    let db_path = app_data_dir.join("lizard_reader.sqlite");
    let conn = Connection::open(db_path)
        .map_err(|e| format!("Failed to open database: {}", e))?;

    // WAL + NORMAL sync: much cheaper small writes, still crash-safe for app data
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")
        .map_err(|e| format!("Failed to configure database: {}", e))?;

    create_schema(&conn)?;
    Ok(conn)
}

/// Only two annotation looks exist; anything else is stored as a plain highlight.
fn normalize_style(style: &str) -> &'static str {
    if style == "underline" { "underline" } else { "highlight" }
}

fn insert_highlight(db: &Connection, file_path: &str, spine_index: usize, h: &HighlightData) -> rusqlite::Result<i64> {
    db.execute(
        "INSERT INTO highlights (file_path, spine_index, start_path, start_offset, end_path, end_offset, text_content, color, style)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        rusqlite::params![
            file_path,
            spine_index,
            h.start_path,
            h.start_offset,
            h.end_path,
            h.end_offset,
            h.text_content,
            h.color,
            normalize_style(&h.style),
        ],
    )?;
    Ok(db.last_insert_rowid())
}

fn chapter_highlights(db: &Connection, file_path: &str, spine_index: usize) -> rusqlite::Result<Vec<HighlightData>> {
    let mut stmt = db.prepare(
        "SELECT id, start_path, start_offset, end_path, end_offset, text_content, color, style
         FROM highlights
         WHERE file_path = ?1 AND spine_index = ?2
         ORDER BY id",
    )?;
    let rows = stmt.query_map(rusqlite::params![file_path, spine_index], |row| {
        Ok(HighlightData {
            id: row.get(0)?,
            start_path: row.get(1)?,
            start_offset: row.get(2)?,
            end_path: row.get(3)?,
            end_offset: row.get(4)?,
            text_content: row.get(5)?,
            color: row.get(6)?,
            style: row.get(7)?,
        })
    })?;
    // Fail loudly: silently skipping bad rows is what hid the missing `style` column before
    rows.collect()
}

fn all_highlights(db: &Connection, file_path: &str) -> rusqlite::Result<Vec<SidebarHighlight>> {
    let mut stmt = db.prepare(
        "SELECT id, spine_index, text_content, color, style
         FROM highlights
         WHERE file_path = ?1
         ORDER BY spine_index ASC, id ASC",
    )?;
    let rows = stmt.query_map(rusqlite::params![file_path], |row| {
        Ok(SidebarHighlight {
            id: row.get(0)?,
            spine_index: row.get(1)?,
            text_content: row.get(2)?,
            color: row.get(3)?,
            style: row.get(4)?,
        })
    })?;
    rows.collect()
}

/// Creates/migrates every table and index. Separate from init_db so tests can build an
/// in-memory database with the real schema.
fn create_schema(conn: &Connection) -> Result<(), String> {

    conn.execute(
        "CREATE TABLE IF NOT EXISTS books (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            file_path TEXT UNIQUE NOT NULL,
            title TEXT,
            author TEXT,
            cover_base64 TEXT,
            current_spine_index INTEGER DEFAULT 0,
            last_opened DATETIME DEFAULT CURRENT_TIMESTAMP
        )",
        (),
    ).map_err(|e| format!("Failed to create books table: {}", e))?;

    // Fallback migrations for existing dev DBs
    let _ = conn.execute("ALTER TABLE books ADD COLUMN author TEXT DEFAULT 'Unknown Author'", ());
    let _ = conn.execute("ALTER TABLE books ADD COLUMN cover_base64 TEXT DEFAULT ''", ());

    conn.execute(
        "CREATE TABLE IF NOT EXISTS reading_sessions (
            session_id INTEGER PRIMARY KEY AUTOINCREMENT,
            book_id INTEGER NOT NULL,
            start_time DATETIME DEFAULT CURRENT_TIMESTAMP,
            end_time DATETIME,
            pages_turned INTEGER DEFAULT 0,
            FOREIGN KEY(book_id) REFERENCES books(id)
        )",
        (),
    ).map_err(|e| format!("Failed to create reading_sessions table: {}", e))?;

    // let _ = conn.execute("DROP TABLE IF EXISTS journal_entries", ());

    conn.execute(
        "CREATE TABLE IF NOT EXISTS journal_entries (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            file_path TEXT NOT NULL,
            spine_index INTEGER NOT NULL,
            content TEXT NOT NULL,
            created_at DATETIME DEFAULT CURRENT_TIMESTAMP
        )",
        (),
    ).map_err(|e| format!("Failed to create journal_entries table: {}", e))?;

    conn.execute(
        "CREATE TABLE IF NOT EXISTS bookmarks (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            file_path TEXT NOT NULL,
            spine_index INTEGER NOT NULL,
            label TEXT NOT NULL,
            created_at DATETIME DEFAULT CURRENT_TIMESTAMP
        )",
        (),
    ).map_err(|e| format!("Failed to create bookmarks table: {}", e))?;
    // Bookmarks used to mark a whole chapter; now they also store the position within it
    let _ = conn.execute("ALTER TABLE bookmarks ADD COLUMN position REAL NOT NULL DEFAULT 0", ());

    let existing_columns: Vec<String> = {
        let mut stmt = conn
            .prepare("PRAGMA table_info(highlights)")
            .map_err(|e| format!("Failed to inspect highlights table: {}", e))?;

        let rows = stmt
            .query_map((), |row| row.get::<_, String>(1))
            .map_err(|e| format!("Failed to inspect highlights table: {}", e))?;

        let columns = rows
            .filter_map(|c| c.ok())
            .collect();

        columns
    };

    let table_exists = !existing_columns.is_empty();
    let has_expected_shape = existing_columns.contains(&"start_path".to_string());

    if table_exists && !has_expected_shape {
        conn.execute("DROP TABLE highlights", ())
            .map_err(|e| format!("Failed to drop outdated highlights table: {}", e))?;
    }

    conn.execute(
        "CREATE TABLE IF NOT EXISTS highlights (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            file_path TEXT NOT NULL,
            spine_index INTEGER NOT NULL,
            start_path TEXT NOT NULL,
            start_offset INTEGER NOT NULL,
            end_path TEXT NOT NULL,
            end_offset INTEGER NOT NULL,
            text_content TEXT NOT NULL,
            color TEXT NOT NULL DEFAULT '#ffeb3b',
            style TEXT NOT NULL DEFAULT 'highlight',
            created_at DATETIME DEFAULT CURRENT_TIMESTAMP
        )",
        (),
    ).map_err(|e| format!("Failed to create highlights table: {}", e))?;

    let _ = conn.execute(
        "ALTER TABLE highlights ADD COLUMN style TEXT NOT NULL DEFAULT 'highlight'",
        (),
    );

    // Reading status + progress (journaling). Status is derived: completed_at set → completed,
    // started → in progress, otherwise not started.
    let _ = conn.execute("ALTER TABLE books ADD COLUMN progress REAL NOT NULL DEFAULT 0", ());
    let _ = conn.execute("ALTER TABLE books ADD COLUMN completed_at DATETIME", ());
    let _ = conn.execute("ALTER TABLE books ADD COLUMN format TEXT NOT NULL DEFAULT 'epub'", ());
    if conn.execute("ALTER TABLE books ADD COLUMN started INTEGER NOT NULL DEFAULT 0", ()).is_ok() {
        // First run after upgrading: books already being read count as started
        let _ = conn.execute(
            "UPDATE books SET started = 1
             WHERE current_spine_index > 0
                OR id IN (SELECT book_id FROM reading_sessions WHERE pages_turned > 0)",
            (),
        );
    }

    // End-of-book reviews, keyed by book id so restores (which move file paths) keep them
    conn.execute(
        "CREATE TABLE IF NOT EXISTS book_reviews (
            book_id INTEGER PRIMARY KEY REFERENCES books(id),
            rating INTEGER NOT NULL DEFAULT 0,
            genre TEXT NOT NULL DEFAULT '',
            tags TEXT NOT NULL DEFAULT '[]',
            comment TEXT NOT NULL DEFAULT '',
            updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
        )",
        (),
    ).map_err(|e| format!("Failed to create reviews table: {}", e))?;

    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_sessions_book ON reading_sessions(book_id);
         CREATE INDEX IF NOT EXISTS idx_highlights_book ON highlights(file_path, spine_index);
         CREATE INDEX IF NOT EXISTS idx_bookmarks_book ON bookmarks(file_path);
         CREATE INDEX IF NOT EXISTS idx_journal_book ON journal_entries(file_path);",
    ).map_err(|e| format!("Failed to create indexes: {}", e))?;

    Ok(())
}

// NEW: Struct to represent a highlight in the sidebar with id, spine_index, text_content, and color
#[derive(Serialize)]
pub struct SidebarHighlight {
    pub id: i64,
    pub spine_index: usize,
    pub text_content: String,
    pub color: String,
    pub style: String,
}

#[tauri::command(async)]
fn get_all_highlights(state: tauri::State<BookState>, app_state: tauri::State<AppState>) -> Result<Vec<SidebarHighlight>, String> {
    let path_slot = state.file_path.lock().unwrap();
    if let Some(file_path) = path_slot.as_ref() {
        let db = app_state.db.lock().unwrap();
        all_highlights(&db, file_path).map_err(|e| format!("Failed to load highlights: {}", e))
    } else {
        Err("No book is open.".to_string())
    }
}

// use std::fs::{self, File};
use std::io::{Read, Write};
use zip::write::FileOptions;
// use tauri::Manager;

/// Android's save/open pickers return content:// URIs, which std::fs can't open. These copy a
/// local file to such a URI, or a URI's contents to a local file, through the fs plugin.
#[cfg(target_os = "android")]
fn is_content_uri(path: &str) -> bool {
    path.starts_with("content://")
}

#[cfg(target_os = "android")]
fn copy_to_content_uri(app: &tauri::AppHandle, uri: &str, src: &std::path::Path) -> Result<(), String> {
    use tauri_plugin_fs::{FilePath, FsExt, OpenOptions};
    let target: FilePath = uri.parse().map_err(|_| "Invalid save location.".to_string())?;
    let mut opts = OpenOptions::new();
    opts.write(true).truncate(true);
    let mut out = app.fs().open(target, opts).map_err(|e| format!("Could not write to the chosen file: {}", e))?;
    let mut input = File::open(src).map_err(|e| e.to_string())?;
    std::io::copy(&mut input, &mut out).map_err(|e| format!("Could not write to the chosen file: {}", e))?;
    Ok(())
}

#[cfg(target_os = "android")]
fn copy_from_content_uri(app: &tauri::AppHandle, uri: &str, dest: &std::path::Path) -> Result<(), String> {
    use tauri_plugin_fs::{FilePath, FsExt};
    let source: FilePath = uri.parse().map_err(|_| "Invalid file location.".to_string())?;
    let bytes = app.fs().read(source).map_err(|e| format!("Could not read the chosen file: {}", e))?;
    fs::write(dest, bytes).map_err(|e| e.to_string())
}

#[tauri::command]
async fn create_backup(app_handle: tauri::AppHandle, app_state: tauri::State<'_, AppState>, target_path: String, config_json: String) -> Result<(), String> {
    let app_data_dir = app_handle.path().app_data_dir().map_err(|e| e.to_string())?;
    
    // ⚠️ Check this filename! Does it match what you named your database when you initialized rusqlite?
    let db_path = app_data_dir.join("lizard_reader.sqlite");

    // On Android the target is a content:// URI: build the ZIP in the app's cache, then copy it
    // there at the end (ZipWriter needs a seekable local file).
    #[cfg(target_os = "android")]
    let staged = if is_content_uri(&target_path) {
        let dir = app_handle.path().app_cache_dir().map_err(|e| e.to_string())?;
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        Some(dir.join("backup.lizardbak.tmp"))
    } else {
        None
    };
    #[cfg(not(target_os = "android"))]
    let staged: Option<std::path::PathBuf> = None;
    let zip_path = staged.clone().unwrap_or_else(|| std::path::PathBuf::from(&target_path));

    // Detailed error if the ZIP itself fails to create
    let file = File::create(&zip_path)
        .map_err(|e| format!("Failed to create backup ZIP at {}: {}", target_path, e))?;
        
    let mut zip = zip::ZipWriter::new(file);
    let options = FileOptions::default().compression_method(zip::CompressionMethod::Stored);

    // 1. Pack LocalStorage Configurations
    zip.start_file("config.json", options.clone()).map_err(|e| e.to_string())?;
    zip.write_all(config_json.as_bytes()).map_err(|e| e.to_string())?;

    // 2. Pack the SQLite Database
    zip.start_file("lizard_reader.sqlite", options.clone()).map_err(|e| e.to_string())?;
    
    {
        // The DB runs in WAL mode: recent writes live in lizard_reader.sqlite-wal until a
        // checkpoint. Fold them into the main file first, and hold the lock while copying
        // so nothing is written mid-copy; otherwise the backup could miss recent changes.
        let db = app_state.db.lock().unwrap();
        db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .map_err(|e| format!("Failed to prepare database for backup: {}", e))?;

        // Detailed error if the Database file is missing
        let mut db_file = File::open(&db_path)
            .map_err(|e| format!("Could not find database at {:?}. Did you name your DB 'lizard_reader.sqlite'? Error: {}", db_path, e))?;

        std::io::copy(&mut db_file, &mut zip).map_err(|e| format!("Failed to copy DB into ZIP: {}", e))?;
    }

    // 3. Pack the EPUB Files
    let books = {
        let db = app_state.db.lock().unwrap();
        let mut stmt = db.prepare("SELECT id, file_path FROM books").map_err(|e| e.to_string())?;
        let iter = stmt.query_map([], |row| {
            Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
        }).map_err(|e| e.to_string())?;
        iter.filter_map(Result::ok).collect::<Vec<(i64, String)>>()
    };

    for (id, path) in books {
        // If a physical book file is missing from the user's hard drive, we safely skip it
        if let Ok(mut book_file) = File::open(&path) {
            let zip_path = format!("books/{}.epub", id);
            if zip.start_file(zip_path, options.clone()).is_ok() {
                std::io::copy(&mut book_file, &mut zip).ok(); 
            }
        }
    }

    zip.finish().map_err(|e| format!("Failed to finalize ZIP archive: {}", e))?;

    if let Some(local) = staged {
        #[cfg(target_os = "android")]
        {
            let result = copy_to_content_uri(&app_handle, &target_path, &local);
            let _ = fs::remove_file(&local);
            result?;
        }
        #[cfg(not(target_os = "android"))]
        let _ = local;
    }
    Ok(())
}

#[tauri::command]
async fn import_backup(app_handle: tauri::AppHandle, app_state: tauri::State<'_, AppState>, archive_path: String) -> Result<String, String> {
    let app_data_dir = app_handle.path().app_data_dir().map_err(|e| e.to_string())?;
    let db_path = app_data_dir.join("lizard_reader.sqlite");
    
    // Create a localized books directory to safely store extracted EPUBs
    let local_books_dir = app_data_dir.join("books");
    fs::create_dir_all(&local_books_dir).map_err(|e| e.to_string())?;

    // On Android the picked backup is a content:// URI: copy it into the cache first
    #[cfg(target_os = "android")]
    let staged = if is_content_uri(&archive_path) {
        let dir = app_handle.path().app_cache_dir().map_err(|e| e.to_string())?;
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let local = dir.join("restore.lizardbak.tmp");
        copy_from_content_uri(&app_handle, &archive_path, &local)?;
        Some(local)
    } else {
        None
    };
    #[cfg(not(target_os = "android"))]
    let staged: Option<std::path::PathBuf> = None;
    let archive_file = staged.clone().unwrap_or_else(|| std::path::PathBuf::from(&archive_path));

    let file = File::open(&archive_file).map_err(|e| e.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;

    let mut config_json = String::new();
    let new_db_path = app_data_dir.join("lizard_reader.sqlite.temp");

    // Extract files
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| e.to_string())?;
        let outpath = match file.enclosed_name() {
            Some(path) => path.to_owned(),
            None => continue,
        };

        if (*file.name()).ends_with('/') { continue; }

        if outpath.starts_with("books/") {
            let file_name = outpath.file_name().unwrap();
            let dest = local_books_dir.join(file_name);
            let mut outfile = File::create(&dest).map_err(|e| e.to_string())?;
            std::io::copy(&mut file, &mut outfile).map_err(|e| e.to_string())?;
        } else if outpath.as_path() == std::path::Path::new("config.json") {
            file.read_to_string(&mut config_json).map_err(|e| e.to_string())?;
        } else if outpath.as_path() == std::path::Path::new("lizard_reader.sqlite") {
            let mut outfile = File::create(&new_db_path).map_err(|e| e.to_string())?;
            std::io::copy(&mut file, &mut outfile).map_err(|e| e.to_string())?;
        }
    }

    // Hot-Swap the Database
    {
        let mut db_guard = app_state.db.lock().unwrap();
        
        // 1. Swap connection to memory to release the OS file lock on lizard_reader.sqlite
        *db_guard = rusqlite::Connection::open_in_memory().map_err(|e| e.to_string())?;

        // 2. Overwrite the file with the extracted backup
        fs::rename(&new_db_path, &db_path).map_err(|e| e.to_string())?;

        // 3. Re-open the newly extracted database
        *db_guard = rusqlite::Connection::open(&db_path).map_err(|e| e.to_string())?;
        // Backups made by older versions lack newer tables/columns: bring them up to date
        create_schema(&db_guard)?;

        // 4. Remap all book file paths so they connect to the newly extracted local directory.
        // Bookmarks, highlights and notes are keyed by the book's file path, so move them with it.
        let books: Vec<(i64, String)> = {
            let mut stmt = db_guard.prepare("SELECT id, file_path FROM books").map_err(|e| e.to_string())?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).map_err(|e| e.to_string())?;
            rows.filter_map(Result::ok).collect()
        };

        for (id, old_path) in books {
            let new_path = local_books_dir.join(format!("{}.epub", id));
            if !new_path.exists() { continue; }
            let path_str = new_path.to_string_lossy().to_string();
            if path_str == old_path { continue; }
            db_guard.execute("UPDATE books SET file_path = ?1 WHERE id = ?2", rusqlite::params![path_str, id])
                .map_err(|e| e.to_string())?;
            for table in ["bookmarks", "highlights", "journal_entries"] {
                db_guard.execute(
                    &format!("UPDATE {} SET file_path = ?1 WHERE file_path = ?2", table),
                    rusqlite::params![path_str, old_path],
                ).map_err(|e| e.to_string())?;
            }
            // An earlier copy inside Lizard's own books folder (e.g. an Android import) is now a
            // duplicate; remove it. Files elsewhere (the user's own folders) are never touched.
            let old = std::path::Path::new(&old_path);
            if old.parent() == Some(local_books_dir.as_path()) && old.exists() {
                let _ = fs::remove_file(old);
            }
        }
    }

    if let Some(local) = staged {
        let _ = fs::remove_file(local); // the cached copy of a content:// backup
    }
    Ok(config_json)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // 1. Initialize SQLite Database
            let conn = init_db(app.handle()).expect("Failed to initialize database schema.");
            app.manage(AppState {
                db: Mutex::new(conn),
            });

            // 2. Open the bundled dictionary (indexed SQLite, nothing loaded into memory)
            // Android needs the fs plugin to read it out of the APK. Rust uses it directly,
            // so no fs permissions are granted to the frontend.
            #[cfg(target_os = "android")]
            app.handle().plugin(tauri_plugin_fs::init())?;
            // Opened on a background thread: on Android the first launch copies ~19 MB out of
            // the APK, and the fs plugin's asset read needs the main thread, which setup() is
            // blocking. Doing it inline froze the app (ANR). Lookups report the dictionary as
            // unavailable until the connection is in place.
            app.manage(DictionaryState { conn: Mutex::new(None) });
            app.manage(dict_pack::DictPackState { conn: Mutex::new(None) });
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                match open_dictionary(&handle) {
                    Ok(conn) => {
                        if let Ok(mut guard) = handle.state::<DictionaryState>().conn.lock() {
                            *guard = Some(conn);
                        }
                    }
                    Err(e) => eprintln!("{}", e),
                }
                // The optional pack (checked with a quick integrity scan) after the bundled one
                if let Some(pack) = dict_pack::open_installed(&handle) {
                    if let Ok(mut guard) = handle.state::<dict_pack::DictPackState>().conn.lock() {
                        *guard = Some(pack);
                    }
                }
            });

            Ok(())
        })
        .manage(BookState {
            doc: Mutex::new(None),
            file_path: Mutex::new(None),
            resources: Mutex::new(ResourceCache::default()),
            pdf_page: Mutex::new(None),
        })
        .invoke_handler(tauri::generate_handler![
            import_book,
            dict_pack::install_dictionary_pack,
            dict_pack::remove_dictionary_pack,
            dict_pack::dictionary_pack_info,
            remove_book,
            read_pdf,
            open_pdf,
            set_pdf_page,
            set_pdf_info,
            open_epub,
            next_chapter,
            previous_chapter,
            get_toc,
            current_chapter_title,
            chapter_position,
            search_book,
            delete_bookmark,
            goto_chapter,
            goto_chapter_by_index,
            save_highlight,
            get_chapter_highlights,
            delete_highlight,
            save_bookmark,
            get_bookmarks,
            save_journal,
            get_journals,
            start_session,
            record_page_turn,
            record_page_turns,
            get_reading_stats,
            save_progress,
            set_completed,
            get_review,
            save_review,
            delete_review,
            get_all_tags,
            lookup_word,
            get_library,
            get_all_highlights,
            create_backup,
            import_backup
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
#[cfg(test)]
mod highlights {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        create_schema(&conn).unwrap();
        conn
    }

    fn mark(text: &str, color: &str, style: &str) -> HighlightData {
        HighlightData {
            id: None,
            start_path: "[0,1]".into(),
            start_offset: 3,
            end_path: "[0,2]".into(),
            end_offset: 7,
            text_content: text.into(),
            color: color.into(),
            style: style.into(),
        }
    }

    #[test]
    fn highlight_and_underline_round_trip() {
        let db = db();
        let book = "/books/a.epub";
        let h = insert_highlight(&db, book, 2, &mark("first", "#ffeb3b", "highlight")).unwrap();
        let u = insert_highlight(&db, book, 2, &mark("second", "#90caf9", "underline")).unwrap();
        insert_highlight(&db, book, 3, &mark("third", "#a5d6a7", "highlight")).unwrap();
        insert_highlight(&db, "/books/other.epub", 2, &mark("elsewhere", "#fff", "highlight")).unwrap();

        let ch2 = chapter_highlights(&db, book, 2).unwrap();
        assert_eq!(ch2.len(), 2);
        assert_eq!((ch2[0].id, ch2[0].style.as_str(), ch2[0].color.as_str()), (Some(h), "highlight", "#ffeb3b"));
        assert_eq!((ch2[1].id, ch2[1].style.as_str(), ch2[1].color.as_str()), (Some(u), "underline", "#90caf9"));
        assert_eq!((ch2[1].start_path.as_str(), ch2[1].start_offset, ch2[1].end_path.as_str(), ch2[1].end_offset), ("[0,1]", 3, "[0,2]", 7));
        assert_eq!(ch2[1].text_content, "second");

        let all = all_highlights(&db, book).unwrap();
        assert_eq!(all.iter().map(|x| (x.spine_index, x.style.as_str())).collect::<Vec<_>>(),
                   vec![(2, "highlight"), (2, "underline"), (3, "highlight")]);
    }

    #[test]
    fn unknown_style_is_stored_as_highlight() {
        let db = db();
        insert_highlight(&db, "/b.epub", 0, &mark("x", "#fff", "strikethrough")).unwrap();
        assert_eq!(chapter_highlights(&db, "/b.epub", 0).unwrap()[0].style, "highlight");
    }
}

#[cfg(test)]
mod thumbnails {
    use super::*;

    #[test]
    fn sample_covers_shrink() {
        let samples = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples");
        for entry in fs::read_dir(samples).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("epub") { continue; }
            let mut doc = EpubDoc::new(&path).unwrap();
            let Some((bytes, mime)) = doc.get_cover() else { continue };
            let full = data_uri(&bytes, &mime).len();
            match cover_thumbnail(&bytes) {
                Some(t) => {
                    println!("{}: {} KB -> {} KB", path.file_name().unwrap().to_string_lossy(), full / 1024, t.len() / 1024);
                    assert!(t.starts_with("data:image/jpeg;base64,"));
                    assert!(t.len() <= full.max(60_000), "thumbnail should not be bigger than the original");
                }
                None => println!("{}: {} not decodable, original kept", path.display(), mime),
            }
        }
    }
}

#[cfg(test)]
mod css_scoping {
    use super::*;

    #[test]
    fn body_and_html_map_to_book_root() {
        assert_eq!(scope_css("body{margin:0}"), "#epub-content {margin:0}");
        assert_eq!(scope_css("html body p{color:red}"), "#epub-content p {color:red}");
        assert_eq!(scope_css("body.calibre{x:1}"), "#epub-content {x:1}");
        assert_eq!(scope_css(":root{--a:1}"), "#epub-content {--a:1}");
        assert_eq!(scope_css("body > div{x:1}"), "#epub-content div {x:1}");
    }

    #[test]
    fn plain_and_comma_selectors_are_prefixed() {
        assert_eq!(scope_css("p.x, h1:hover{a:b}"), "#epub-content p.x, #epub-content h1:hover {a:b}");
        assert_eq!(scope_css("a:is(.b, .c){x:1}"), "#epub-content a:is(.b, .c) {x:1}");
        assert_eq!(scope_css("[title=\"a,b\"]{x:1}"), "#epub-content [title=\"a,b\"] {x:1}");
        assert_eq!(scope_css("*{x:1}"), "#epub-content * {x:1}");
    }

    #[test]
    fn at_rules() {
        assert_eq!(scope_css("@media screen{p{x:1}}"), "@media screen{#epub-content p {x:1}}");
        let ff = "@font-face{font-family:\"A\";src:url(data:font/woff2;base64,AA,BB)}";
        assert_eq!(scope_css(ff), ff);
        let kf = "@keyframes spin{from{a:1}to{a:2}}";
        assert_eq!(scope_css(kf), kf);
        assert_eq!(scope_css("@import url(x.css);p{x:1}"), "@import url(x.css);#epub-content p {x:1}");
    }

    #[test]
    fn comments_strings_and_declarations_survive() {
        assert_eq!(scope_css("/* {not a rule} */p{content:\"}\"}"), "/* {not a rule} */#epub-content p {content:\"}\"}");
        assert_eq!(scope_css("img{background:url(data:image/png;base64,iVB,OR)}"), "#epub-content img {background:url(data:image/png;base64,iVB,OR)}");
    }

    #[test]
    fn style_blocks_in_html_are_scoped() {
        let html = "<style>body{font-family:Georgia}</style><p>x</p><STYLE type=\"text/css\">td{x:1}</STYLE>";
        assert_eq!(
            scope_style_blocks(html),
            "<style>#epub-content {font-family:Georgia}</style><p>x</p><STYLE type=\"text/css\">#epub-content td {x:1}</STYLE>"
        );
    }
}

#[cfg(test)]
mod perf {
    use super::*;
    use std::time::Instant;

    // Times rendering of every chapter in the sample books.
    // Run with: cargo test --release perf -- --ignored --nocapture
    #[test]
    #[ignore]
    fn chapter_render_timing() {
        let samples = concat!(env!("CARGO_MANIFEST_DIR"), "/../../samples");
        for entry in fs::read_dir(samples).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("epub") { continue; }
            let mut doc = EpubDoc::new(&path).unwrap();
            let mut cache = ResourceCache::for_doc(&doc);
            let chapters = doc.spine.len();
            let start = Instant::now();
            let mut bytes = 0usize;
            for i in 0..chapters {
                doc.set_current_chapter(i);
                let (html, _) = doc.get_current_str().unwrap();
                bytes += process_chapter_html(&html, &mut doc, &mut cache).len();
            }
            let total = start.elapsed();
            println!(
                "{}: {} chapters, total {:?}, avg {:?}/chapter, {} KB output",
                path.file_name().unwrap().to_string_lossy(), chapters, total,
                total / chapters as u32, bytes / 1024
            );
        }
    }

    // Needs assets/dictionary.sqlite: run `npm run dictionary` first
    #[test]
    #[ignore]
    fn dictionary_lookup() {
        let p = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/dictionary.sqlite");
        let start = Instant::now();
        let conn = Connection::open_with_flags(p, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        println!("dictionary: opened in {:?}", start.elapsed());

        for word in ["Queen", "wonderland", "the", "  Queen ", "zzzznotaword"] {
            let start = Instant::now();
            let entries = query_dictionary(&conn, word).unwrap();
            println!("dictionary: {:?} -> {} entries in {:?}", word, entries.len(), start.elapsed());
        }
        assert!(!query_dictionary(&conn, "  QUEEN ").unwrap().is_empty());
        assert!(query_dictionary(&conn, "zzzznotaword").unwrap().is_empty());
    }

    // Needs assets/dictionary.sqlite: run `npm run dictionary` first
    #[test]
    #[ignore]
    fn dictionary_word_forms() {
        let p = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/dictionary.sqlite");
        let conn = Connection::open_with_flags(p, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        let notes = |w: &str| -> Vec<String> {
            let start = Instant::now();
            let e = lookup_entries(&conn, w).unwrap();
            println!("forms: {:?} -> {} entries in {:?}", w, e.len(), start.elapsed());
            let mut n: Vec<String> = e.into_iter().filter_map(|e| e.form_of).collect();
            n.dedup();
            n
        };
        assert_eq!(notes("ran"), ["past tense of run"]);
        assert_eq!(notes("Mice"), ["plural of mouse"]);
        assert_eq!(notes("went"), ["past tense of go"]);
        assert!(notes("analyses").contains(&"plural of analysis".to_string())); // also "analyse"
        assert!(notes("leaves").contains(&"plural of leaf".to_string()));
        assert_eq!(notes("stopped"), ["past tense and past participle of stop"]);
        assert!(!notes("news").iter().any(|n| n.ends_with(" of new")));
        assert!(notes("bus").is_empty());
        assert!(lookup_entries(&conn, "zzzznotaword").unwrap().is_empty());
    }

    // Needs assets/dictionary.sqlite: run `npm run dictionary` first
    #[test]
    #[ignore]
    fn dictionary_wordnet() {
        let p = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/dictionary.sqlite");
        let conn = Connection::open_with_flags(p, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
        for w in ["smartphone", "run", "serendipity", "the"] {
            let start = Instant::now();
            let e = lookup_entries(&conn, w).unwrap();
            println!("wordnet: {:?} -> {} entries in {:?}", w, e.len(), start.elapsed());
        }
        let phone = lookup_entries(&conn, "smartphone").unwrap();
        assert_eq!(phone[0].source, "wordnet");
        assert!(phone[0].synonyms.contains(&"smart phone".to_string()));
        // Modern senses come before Webster's
        let run = lookup_entries(&conn, "run").unwrap();
        assert_eq!(run[0].source, "wordnet");
        assert!(run.iter().any(|e| e.source == "webster"));
        assert!(run.iter().all(|e| e.synonyms.len() <= MAX_SYNONYMS));
        // Words WordNet lacks still come from Webster
        assert!(lookup_entries(&conn, "the").unwrap().iter().all(|e| e.source == "webster"));
    }
}


#[cfg(test)]
mod search {
    use super::*;

    #[test]
    fn plain_text_strips_markup_and_entities() {
        let html = "<html><head><title>T</title><style>p{}</style></head><body><p>Fish&nbsp;&amp;\n  chips</p></body></html>";
        assert_eq!(chapter_plain_text(html), "Fish & chips");
    }

    #[test]
    fn finds_case_insensitive_occurrences_with_snippets() {
        let q: Vec<char> = "bus".chars().collect();
        let mut hits = Vec::new();
        search_text("The Bus came. Get on the bus.", &q, 3, &mut hits);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].occurrence, 0);
        assert_eq!(hits[1].occurrence, 1);
        assert_eq!(hits[1].spine_index, 3);
        let h = &hits[0];
        let m: String = h.snippet.chars().skip(h.match_start).take(h.match_end - h.match_start).collect();
        assert_eq!(m, "Bus");
    }
}

#[cfg(test)]
mod journal {
    use super::*;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        create_schema(&conn).unwrap();
        conn
    }

    #[test]
    fn status_rules() {
        assert_eq!(book_status(false, false), "not_started");
        assert_eq!(book_status(false, true), "in_progress");
        assert_eq!(book_status(true, false), "completed");
        assert_eq!(book_status(true, true), "completed");
    }

    #[test]
    fn review_validation() {
        assert!(clean_review(6, "", &[], "").is_err());
        assert!(clean_review(-1, "", &[], "").is_err());
        assert!(clean_review(3, "Not a genre", &[], "").is_err());
        let tags = vec!["  #SciFi ".into(), "scifi".into(), "".into(), "x".repeat(60)];
        let (r, g, t, c) = clean_review(4, " Fantasy ", &tags, "  great  ").unwrap();
        assert_eq!((r, g.as_str(), c.as_str()), (4, "Fantasy", "great"));
        assert_eq!(t.len(), 2, "duplicate (case-insensitive) and empty tags dropped");
        assert_eq!(t[0], "SciFi");
        assert_eq!(t[1].chars().count(), MAX_TAG_CHARS);
        let many: Vec<String> = (0..50).map(|i| format!("t{i}")).collect();
        assert_eq!(clean_review(0, "", &many, "").unwrap().2.len(), MAX_TAGS);
        let long = "a".repeat(MAX_COMMENT_CHARS + 100);
        assert_eq!(clean_review(0, "", &[], &long).unwrap().3.chars().count(), MAX_COMMENT_CHARS);
    }

    #[test]
    fn upgrade_marks_read_books_started() {
        // An "old" DB: books table without the journaling columns
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE books (id INTEGER PRIMARY KEY AUTOINCREMENT, file_path TEXT UNIQUE NOT NULL,
               title TEXT, author TEXT, cover_base64 TEXT, current_spine_index INTEGER DEFAULT 0,
               last_opened DATETIME DEFAULT CURRENT_TIMESTAMP);
             INSERT INTO books (file_path, current_spine_index) VALUES ('/a.epub', 3), ('/b.epub', 0);",
        ).unwrap();
        create_schema(&conn).unwrap();
        let started: Vec<i64> = conn.prepare("SELECT started FROM books ORDER BY id").unwrap()
            .query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        assert_eq!(started, vec![1, 0]);
        create_schema(&conn).unwrap(); // idempotent
    }

    #[test]
    fn reviews_survive_path_changes() {
        let conn = db();
        conn.execute("INSERT INTO books (file_path, title) VALUES ('/old/1.epub', 'T')", ()).unwrap();
        conn.execute("INSERT INTO book_reviews (book_id, rating, tags) VALUES (1, 5, '[\"x\"]')", ()).unwrap();
        conn.execute("UPDATE books SET file_path = '/new/1.epub' WHERE id = 1", ()).unwrap(); // what restore does
        let r = load_review(&conn, 1).unwrap();
        assert!(r.has_review);
        assert_eq!((r.rating, r.tags.clone()), (5, vec!["x".to_string()]));
        assert_eq!(r.genres.iter().map(|g| g.genres.len()).sum::<usize>(), 36);
    }
}

#[cfg(test)]
mod formats {
    use super::*;

    #[test]
    fn sniffs_by_signature_not_name() {
        let mut mobi = vec![0u8; 80];
        mobi[60..68].copy_from_slice(b"BOOKMOBI");
        assert_eq!(sniff_format(&mobi), Some("mobi"));
        assert_eq!(sniff_format(b"%PDF-1.7\n..."), Some("pdf"));
        assert_eq!(sniff_format(b"PK\x03\x04mimetypeapplication/epub+zip"), Some("epub"));
        assert_eq!(sniff_format(b"<html>not a book</html>"), None);
        assert_eq!(sniff_format(b""), None);
    }
}
