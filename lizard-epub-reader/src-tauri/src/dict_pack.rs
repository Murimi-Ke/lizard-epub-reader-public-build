//! The optional dictionary pack (e.g. English Wiktionary): a SQLite file the user adds in
//! Settings → Dictionary. It's copied into the app's private storage, checked, and then used
//! for lookups before the bundled dictionary. Built by `npm run dictionary -- --build-wiktionary`.
//!
//! The file comes from outside the app, so it's treated as untrusted: opened read-only with
//! trusted_schema off, and accepted only with the expected format, version and tables (no
//! triggers or views), after SQLite's quick integrity check.

use crate::DictEntry;
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use std::{fs, io::Read, path::{Path, PathBuf}, sync::Mutex};
use tauri::Manager;

/// Must match PACK_FORMAT / PACK_VERSION in tools/build-dictionary/src/wiktionary.rs
const DICT_PACK_FORMAT: &str = "lizard-dictionary-pack";
const DICT_PACK_VERSION: &str = "1";
const PACK_FILE: &str = "dictionary-pack.lizdict";
const MAX_PACK_BYTES: u64 = 2 * 1024 * 1024 * 1024;

pub struct DictPackState {
    pub conn: Mutex<Option<Connection>>,
}

#[derive(Serialize, Clone)]
pub struct PackInfo {
    pub name: String,
    pub entries: u64,
    pub source: String,
    pub licence: String,
    pub size_mb: u64,
}

fn pack_path(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    Ok(app.path().app_data_dir().map_err(|e| e.to_string())?.join(PACK_FILE))
}

fn open_checked(path: &Path) -> Result<Connection, String> {
    let bad = |why: &str| format!("This isn't a Lizard dictionary pack ({why}).");
    let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(|_| bad("not a database"))?;
    conn.execute_batch("PRAGMA trusted_schema = OFF; PRAGMA cell_size_check = ON;").map_err(|e| e.to_string())?;

    // Exactly the tables and indexes the builder writes
    let mut objects: Vec<(String, String)> = conn
        .prepare("SELECT type, name FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%'")
        .and_then(|mut s| s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect())
        .map_err(|_| bad("not a database"))?;
    objects.sort();
    let expected = [
        ("index", "idx_entries_key"),
        ("index", "idx_word_forms_form"),
        ("table", "entries"),
        ("table", "meta"),
        ("table", "word_forms"),
    ];
    if objects.iter().map(|(t, n)| (t.as_str(), n.as_str())).ne(expected) {
        return Err(bad("unexpected contents"));
    }
    let meta = |k: &str| -> Option<String> {
        conn.query_row("SELECT value FROM meta WHERE key = ?1", [k], |r| r.get(0)).ok()
    };
    if meta("format").as_deref() != Some(DICT_PACK_FORMAT) {
        return Err(bad("wrong format"));
    }
    if meta("version").as_deref() != Some(DICT_PACK_VERSION) {
        return Err("This dictionary pack was made for a different version of Lizard.".into());
    }
    // Columns the lookups use
    conn.prepare("SELECT key, word, pos, defs, syns FROM entries LIMIT 1")
        .and_then(|_| conn.prepare("SELECT form, lemma, labels FROM word_forms LIMIT 1"))
        .map_err(|_| bad("unexpected contents"))?;
    let check: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0)).map_err(|_| bad("damaged"))?;
    if check != "ok" {
        return Err("This dictionary pack is damaged. Try copying it again.".into());
    }
    Ok(conn)
}

fn info_of(conn: &Connection, path: &Path) -> PackInfo {
    let meta = |k: &str| -> String {
        conn.query_row("SELECT value FROM meta WHERE key = ?1", [k], |r| r.get(0)).unwrap_or_default()
    };
    PackInfo {
        name: meta("name"),
        entries: meta("entries").parse().unwrap_or(0),
        source: meta("source"),
        licence: meta("licence"),
        size_mb: fs::metadata(path).map(|m| m.len() / 1_000_000).unwrap_or(0),
    }
}

/// Opens the installed pack at startup, if there is one (a bad file is set aside, not used).
pub fn open_installed(app: &tauri::AppHandle) -> Option<Connection> {
    let path = pack_path(app).ok()?;
    if !path.exists() {
        return None;
    }
    match open_checked(&path) {
        Ok(c) => Some(c),
        Err(e) => {
            eprintln!("Dictionary pack not used: {e}");
            None
        }
    }
}

/// Streams the chosen file (a path, or a content:// URI on Android) to `dest`.
fn copy_in(app: &tauri::AppHandle, src: &str, dest: &Path) -> Result<(), String> {
    let mut input: Box<dyn Read> = {
        #[cfg(target_os = "android")]
        if src.starts_with("content://") {
            use tauri_plugin_fs::{FilePath, FsExt, OpenOptions};
            let uri: FilePath = src.parse().map_err(|_| "Invalid file location.".to_string())?;
            let mut opts = OpenOptions::new();
            opts.read(true);
            Box::new(app.fs().open(uri, opts).map_err(|e| format!("Could not read the chosen file: {e}"))?)
        } else {
            Box::new(fs::File::open(src).map_err(|e| format!("Could not read the chosen file: {e}"))?)
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = app;
            Box::new(fs::File::open(src).map_err(|e| format!("Could not read the chosen file: {e}"))?)
        }
    };
    let mut out = fs::File::create(dest).map_err(|e| e.to_string())?;
    let copied = std::io::copy(&mut input.by_ref().take(MAX_PACK_BYTES + 1), &mut out)
        .map_err(|e| format!("Could not copy the dictionary pack (is the device short of space?): {e}"))?;
    if copied > MAX_PACK_BYTES {
        return Err("This file is too large to be a dictionary pack (over 2 GB).".into());
    }
    out.sync_all().map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn install_dictionary_pack(
    app: tauri::AppHandle,
    state: tauri::State<'_, DictPackState>,
    path: String,
) -> Result<PackInfo, String> {
    let dest = pack_path(&app)?;
    fs::create_dir_all(dest.parent().unwrap()).map_err(|e| e.to_string())?;
    let tmp = dest.with_extension("tmp");
    let result = copy_in(&app, &path, &tmp).and_then(|_| open_checked(&tmp).map(drop));
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    // Swap: close the old pack, move the new one in, reopen
    let mut guard = state.conn.lock().unwrap();
    *guard = None;
    fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
    let conn = open_checked(&dest)?;
    let info = info_of(&conn, &dest);
    *guard = Some(conn);
    Ok(info)
}

#[tauri::command]
pub fn remove_dictionary_pack(app: tauri::AppHandle, state: tauri::State<'_, DictPackState>) -> Result<(), String> {
    *state.conn.lock().unwrap() = None;
    let path = pack_path(&app)?;
    if path.exists() {
        fs::remove_file(&path).map_err(|e| format!("Could not remove the dictionary pack: {e}"))?;
    }
    Ok(())
}

#[tauri::command]
pub fn dictionary_pack_info(app: tauri::AppHandle, state: tauri::State<'_, DictPackState>) -> Option<PackInfo> {
    let guard = state.conn.lock().unwrap();
    Some(info_of(guard.as_ref()?, &pack_path(&app).ok()?))
}

/// Pack entries for one lowercase word.
pub fn query_pack(conn: &Connection, key: &str) -> Result<Vec<DictEntry>, String> {
    let mut stmt = conn
        .prepare_cached("SELECT word, pos, defs, syns FROM entries WHERE key = ?1 ORDER BY rowid LIMIT 12")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([key], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, Vec<u8>>(2)?, r.get::<_, Option<String>>(3)?))
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        let (word, pos, defs, syns) = row.map_err(|e| e.to_string())?;
        let mut json = String::new();
        // Bounded inflate: a hostile pack can't blow up memory with a zip bomb
        flate2::read::ZlibDecoder::new(&defs[..])
            .take(1 << 20)
            .read_to_string(&mut json)
            .map_err(|_| "Corrupt dictionary pack entry.".to_string())?;
        let definitions: Vec<String> =
            serde_json::from_str(&json).map_err(|_| "Corrupt dictionary pack entry.".to_string())?;
        let synonyms = syns.map(|s| s.split('|').take(8).map(String::from).collect()).unwrap_or_default();
        out.push(DictEntry { pos, word, definitions, form_of: None, source: "wiktionary", synonyms });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A tiny pack laid out like the builder's
    fn make_pack(path: &Path, extra_sql: &str, format: &str, version: &str) {
        let _ = fs::remove_file(path);
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(
            "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             CREATE TABLE entries (key TEXT NOT NULL, word TEXT NOT NULL, pos TEXT NOT NULL, defs BLOB NOT NULL, syns TEXT);
             CREATE TABLE word_forms (form TEXT NOT NULL, lemma TEXT NOT NULL, labels TEXT NOT NULL);
             CREATE INDEX idx_entries_key ON entries(key);
             CREATE INDEX idx_word_forms_form ON word_forms(form);",
        )
        .unwrap();
        let mut enc = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(br#"["To move swiftly on foot."]"#).unwrap();
        conn.execute(
            "INSERT INTO entries VALUES ('run', 'run', 'verb', ?1, 'sprint|dash')",
            [enc.finish().unwrap()],
        )
        .unwrap();
        conn.execute_batch(&format!(
            "INSERT INTO word_forms VALUES ('ran', 'run', 'past,pp');
             INSERT INTO meta VALUES ('format', '{format}'), ('version', '{version}'),
               ('name', 'Test pack'), ('entries', '1'), ('source', 'test'), ('licence', 'test');
             {extra_sql}"
        ))
        .unwrap();
    }

    fn tmp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("lizard-pack-test-{}-{name}", std::process::id()))
    }

    #[test]
    fn accepts_a_valid_pack_and_looks_up_forms() {
        let p = tmp("ok.lizdict");
        make_pack(&p, "", DICT_PACK_FORMAT, DICT_PACK_VERSION);
        let conn = open_checked(&p).unwrap();
        assert_eq!(info_of(&conn, &p).name, "Test pack");
        let e = crate::lookup_with(&conn, "Ran", query_pack).unwrap();
        assert_eq!(e[0].source, "wiktionary");
        assert_eq!(e[0].form_of.as_deref(), Some("past tense and past participle of run"));
        assert_eq!(e[0].synonyms, ["sprint", "dash"]);
        // Suffix rules work against the pack too
        assert_eq!(crate::lookup_with(&conn, "running", query_pack).unwrap().len(), 1);
        drop(conn);
        let _ = fs::remove_file(p);
    }

    #[test]
    fn rejects_bad_packs() {
        let cases = [
            ("trigger", "CREATE TRIGGER t AFTER INSERT ON meta BEGIN SELECT 1; END;", DICT_PACK_FORMAT, DICT_PACK_VERSION),
            ("view", "CREATE VIEW v AS SELECT * FROM entries;", DICT_PACK_FORMAT, DICT_PACK_VERSION),
            ("format", "", "something-else", DICT_PACK_VERSION),
            ("version", "", DICT_PACK_FORMAT, "99"),
        ];
        for (name, sql, format, version) in cases {
            let p = tmp(name);
            make_pack(&p, sql, format, version);
            assert!(open_checked(&p).is_err(), "{name} should be rejected");
            let _ = fs::remove_file(p);
        }
        let p = tmp("junk");
        fs::write(&p, b"definitely not sqlite").unwrap();
        assert!(open_checked(&p).is_err());
        let _ = fs::remove_file(p);
    }

    // Needs the real pack: npm run dictionary -- --build-wiktionary <extract> ~/lizard-data/wiktionary/lizard-wiktionary-en.lizdict
    #[test]
    #[ignore]
    fn real_pack() {
        let p = PathBuf::from(std::env::var("HOME").unwrap()).join("lizard-data/wiktionary/lizard-wiktionary-en.lizdict");
        let start = std::time::Instant::now();
        let conn = open_checked(&p).unwrap();
        println!("pack: opened and checked in {:?}", start.elapsed());
        for w in ["went", "yeet", "doomscrolling", "mice", "the"] {
            let start = std::time::Instant::now();
            let e = crate::lookup_with(&conn, w, query_pack).unwrap();
            println!("pack: {w:?} -> {} entries in {:?}", e.len(), start.elapsed());
        }
        let went = crate::lookup_with(&conn, "went", query_pack).unwrap();
        assert!(went.iter().any(|e| e.form_of.as_deref().is_some_and(|f| f.ends_with(" of go"))));
    }
}
