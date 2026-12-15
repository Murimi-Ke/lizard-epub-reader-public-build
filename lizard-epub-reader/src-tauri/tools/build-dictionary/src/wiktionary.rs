//! Builds the optional Wiktionary dictionary pack from a Wiktextract English extract
//! (kaikki.org-dictionary-English.jsonl.gz from https://kaikki.org/dictionary/English/).
//!
//! Usage: npm run dictionary -- --build-wiktionary path/to/kaikki.org-dictionary-English.jsonl.gz out.lizdict
//!
//! The pack is a SQLite file the app copies in through Settings → Dictionary. Tables:
//!   meta(key, value)                      format, version, name, source, licence, counts
//!   entries(key, word, pos, defs, syns)   defs: zlib-compressed JSON list; syns: '|'-separated
//!   word_forms(form, lemma, labels)       same layout as the bundled dictionary
//! Wiktionary content is CC BY-SA 4.0 (and GFDL); the pack carries that notice in `meta`.

use flate2::{write::ZlibEncoder, Compression};
use rusqlite::{params, Connection};
use serde::Deserialize;
use std::{
    collections::{BTreeSet, HashMap},
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    time::Instant,
};

/// Must match DICT_PACK_FORMAT / DICT_PACK_VERSION in the app (src-tauri/src/dict_pack.rs)
pub const PACK_FORMAT: &str = "lizard-dictionary-pack";
pub const PACK_VERSION: &str = "1";

const MAX_SENSES: usize = 30;
const MAX_SYNONYMS: usize = 8;
const MAX_EXAMPLE_CHARS: usize = 140;

#[derive(Deserialize)]
struct Item {
    word: String,
    pos: String,
    #[serde(default)]
    lang_code: String,
    #[serde(default)]
    senses: Vec<Sense>,
    #[serde(default)]
    forms: Vec<Form>,
    #[serde(default)]
    synonyms: Vec<Link>,
}

#[derive(Deserialize)]
struct Sense {
    #[serde(default)]
    glosses: Vec<String>,
    #[serde(default)]
    raw_glosses: Vec<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    examples: Vec<Example>,
    #[serde(default)]
    synonyms: Vec<Link>,
}

#[derive(Deserialize)]
struct Example {
    #[serde(default)]
    text: String,
    #[serde(default, rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct Form {
    form: String,
    #[serde(default)]
    tags: Vec<String>,
}

#[derive(Deserialize)]
struct Link {
    word: String,
}

/// Wiktextract part of speech → the names the app shows
fn pos_name(pos: &str) -> &str {
    match pos {
        "adj" => "adjective",
        "adv" => "adverb",
        "name" => "proper noun",
        "num" => "numeral",
        "pron" => "pronoun",
        "prep" => "preposition",
        "conj" => "conjunction",
        "intj" => "interjection",
        "det" => "determiner",
        "abbrev" => "abbreviation",
        other => other,
    }
}

/// Inflection tags → word_forms labels (see lemma.rs in the app)
fn form_label(tags: &[String]) -> Option<&'static str> {
    let has = |t: &str| tags.iter().any(|x| x == t);
    if has("table-tags") || has("inflection-template") || has("romanization") || has("alternative") {
        return None;
    }
    Some(if has("past") && has("participle") {
        "pp"
    } else if has("past") {
        "past"
    } else if has("present") && has("participle") {
        "ing"
    } else if has("third-person") && has("singular") {
        "3sg"
    } else if has("plural") {
        "pl"
    } else if has("comparative") {
        "cmp"
    } else if has("superlative") {
        "sup"
    } else {
        return None;
    })
}

fn ok_word(w: &str) -> bool {
    !w.is_empty() && w.len() <= 60 && !w.contains(['\n', '\t', '|'])
}

/// Days since 1970-01-01 → "YYYY-MM-DD" (Howard Hinnant's civil-from-days)
fn ymd(days: i64) -> String {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn build(src: &Path, out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let start = Instant::now();
    let reader = BufReader::with_capacity(1 << 20, flate2::read::GzDecoder::new(fs::File::open(src)?));

    let tmp = out.with_extension("tmp");
    let _ = fs::remove_file(&tmp);
    let mut conn = Connection::open(&tmp)?;
    conn.execute_batch(
        "PRAGMA journal_mode = OFF;
         PRAGMA synchronous = OFF;
         PRAGMA page_size = 4096;
         CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE entries (
             key  TEXT NOT NULL,
             word TEXT NOT NULL,
             pos  TEXT NOT NULL,
             defs BLOB NOT NULL,
             syns TEXT
         );
         CREATE TABLE word_forms (form TEXT NOT NULL, lemma TEXT NOT NULL, labels TEXT NOT NULL);",
    )?;

    let (mut entries, mut senses_total) = (0u64, 0u64);
    // senses per lowercase word: ranks base words, so "went" lists "go" before "ween"
    let mut weight: HashMap<String, usize> = HashMap::new();
    // (form, lemma) -> labels
    let mut forms: HashMap<(String, String), BTreeSet<&'static str>> = HashMap::new();
    let tx = conn.transaction()?;
    {
        let mut insert = tx.prepare("INSERT INTO entries (key, word, pos, defs, syns) VALUES (?1, ?2, ?3, ?4, ?5)")?;
        for line in reader.lines() {
            let line = line?;
            let Ok(item) = serde_json::from_str::<Item>(&line) else { continue };
            if item.lang_code != "en" || !ok_word(&item.word) {
                continue;
            }
            let mut defs: Vec<String> = Vec::new();
            let mut syns: Vec<String> = Vec::new();
            let add_syn = |w: &str, syns: &mut Vec<String>| {
                if syns.len() < MAX_SYNONYMS && w != item.word && ok_word(w) && !syns.iter().any(|s| s == w) {
                    syns.push(w.to_string());
                }
            };
            for s in &item.senses {
                if s.tags.iter().any(|t| t == "no-gloss") || defs.len() >= MAX_SENSES {
                    continue;
                }
                // Last gloss is the sense itself (earlier ones are its parent senses);
                // raw_glosses keep labels such as "(transitive, programming)"
                let Some(gloss) = s.raw_glosses.last().or(s.glosses.last()) else { continue };
                let example = s
                    .examples
                    .iter()
                    .find(|e| e.kind == "example" && !e.text.is_empty() && e.text.chars().count() <= MAX_EXAMPLE_CHARS)
                    .map(|e| e.text.trim());
                defs.push(match example {
                    Some(ex) => format!("{} — “{}”", gloss.trim(), ex),
                    None => gloss.trim().to_string(),
                });
                for l in &s.synonyms {
                    add_syn(&l.word, &mut syns);
                }
            }
            for l in &item.synonyms {
                add_syn(&l.word, &mut syns);
            }
            for f in &item.forms {
                if let Some(label) = form_label(&f.tags) {
                    let form = f.form.to_lowercase();
                    let lemma = item.word.to_lowercase();
                    if form != lemma && ok_word(&form) && !form.contains(' ') {
                        forms.entry((form, lemma)).or_default().insert(label);
                    }
                }
            }
            if defs.is_empty() {
                continue;
            }
            let mut enc = ZlibEncoder::new(Vec::new(), Compression::best());
            enc.write_all(serde_json::to_string(&defs)?.as_bytes())?;
            let syns = (!syns.is_empty()).then(|| syns.join("|"));
            insert.execute(params![item.word.to_lowercase(), item.word, pos_name(&item.pos), enc.finish()?, syns])?;
            *weight.entry(item.word.to_lowercase()).or_default() += defs.len();
            entries += 1;
            senses_total += defs.len() as u64;
        }
        let mut insert = tx.prepare("INSERT INTO word_forms (form, lemma, labels) VALUES (?1, ?2, ?3)")?;
        let mut sorted: Vec<_> = forms.iter().filter(|((_, lemma), _)| weight.contains_key(lemma)).collect();
        // Rows are read in rowid order: per form, the base word with the most senses first
        sorted.sort_by(|((fa, la), _), ((fb, lb), _)| fa.cmp(fb).then(weight[lb].cmp(&weight[la])).then(la.cmp(lb)));
        for ((form, lemma), labels) in sorted {
            let labels: Vec<&str> = labels.iter().copied().collect();
            insert.execute(params![form, lemma, labels.join(",")])?;
        }
        let source = src.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let secs = fs::metadata(src)?.modified()?.duration_since(std::time::UNIX_EPOCH)?.as_secs();
        let built = ymd(secs as i64 / 86_400);
        let mut meta = tx.prepare("INSERT INTO meta (key, value) VALUES (?1, ?2)")?;
        for (k, v) in [
            ("format", PACK_FORMAT.to_string()),
            ("version", PACK_VERSION.to_string()),
            ("name", "English Wiktionary".to_string()),
            ("source", format!("Wiktionary via Wiktextract/kaikki.org ({source}, downloaded {built})")),
            (
                "licence",
                "Wiktionary content by Wiktionary contributors, CC BY-SA 4.0 and GFDL \
                 (https://creativecommons.org/licenses/by-sa/4.0/). Converted for Lizard: \
                 definitions trimmed to 30 senses with one short example, synonyms limited to 8."
                    .to_string(),
            ),
            ("entries", entries.to_string()),
            ("forms", forms.len().to_string()),
            ("built", built.clone()),
        ] {
            meta.execute(params![k, v])?;
        }
    }
    tx.commit()?;
    conn.execute_batch(
        "CREATE INDEX idx_entries_key ON entries(key);
         CREATE INDEX idx_word_forms_form ON word_forms(form);
         VACUUM;",
    )?;
    drop(conn);
    fs::rename(&tmp, out)?;
    println!(
        "Wrote {} entries ({} senses) and {} word forms to {} ({} MB) in {:?}",
        entries,
        senses_total,
        forms.len(),
        out.display(),
        fs::metadata(out)?.len() / 1_000_000,
        start.elapsed()
    );
    Ok(())
}
