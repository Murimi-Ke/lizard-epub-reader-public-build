//! Converts assets/dictionary.json into assets/dictionary.sqlite, which the app bundles.
//!
//! Each row keeps a lowercase lookup key (indexed), the original word, its part of speech
//! and its definitions as zlib-compressed JSON. Lookups then use an index instead of
//! holding the whole dictionary in memory.
//!
//! It also fills a `word_forms(form, lemma, labels)` table from assets/word-forms.tsv, so
//! inflected words ("ran", "mice", "stopped") find their base word.
//!
//! Usage (from the app folder): npm run dictionary   (add `-- -- --force` to rebuild)
//! Skips the work when the .sqlite file is already newer than its sources.
//!
//! To regenerate word-forms.tsv from the upstream data (AGID infl.txt from
//! http://wordlist.aspell.net and the WordNet 3.1 `dict/` folder with its *.exc files):
//!   npm run dictionary -- --import-forms path/to/infl.txt path/to/wordnet/dict
//!
//! The optional Wiktionary pack (a separate file users add in Settings) is built with
//!   npm run dictionary -- --build-wiktionary path/to/kaikki.org-dictionary-English.jsonl.gz out.lizdict
//! (see src/wiktionary.rs).
//!
//! To regenerate oewn.json.gz from an Open English WordNet release (english-wordnet-YYYY.xml.gz
//! from https://github.com/globalwordnet/english-wordnet/releases):
//!   npm run dictionary -- --import-oewn path/to/english-wordnet-YYYY.xml.gz

mod wiktionary;

use flate2::{write::ZlibEncoder, Compression};
use rusqlite::{params, Connection};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs,
    io::Write,
    path::Path,
    time::Instant,
};

#[derive(Deserialize, serde::Serialize)]
struct Entry {
    pos: String,
    word: String,
    definitions: Vec<String>,
}

/// assets/oewn.json.gz: each meaning (synset) once, and the words that use it.
#[derive(Deserialize, serde::Serialize)]
struct Oewn {
    /// [definition, first example ("" if none)]
    synsets: Vec<(String, String)>,
    /// [word, part of speech, synset indexes in sense order]
    words: Vec<(String, String, Vec<u32>)>,
}

fn read_oewn(path: &Path) -> Result<Oewn, Box<dyn std::error::Error>> {
    let mut json = String::new();
    std::io::Read::read_to_string(&mut flate2::read::GzDecoder::new(fs::File::open(path)?), &mut json)?;
    Ok(serde_json::from_str(&json)?)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let json_path = assets.join("dictionary.json");
    let db_path = assets.join("dictionary.sqlite");
    let forms_path = assets.join("word-forms.tsv");
    let oewn_path = assets.join("oewn.json.gz");
    let args: Vec<String> = std::env::args().collect();
    let force = args.iter().any(|a| a == "--force");

    if let Some(i) = args.iter().position(|a| a == "--import-forms") {
        let (infl, wn) = match (args.get(i + 1), args.get(i + 2)) {
            (Some(a), Some(b)) => (a, b),
            _ => return Err("usage: --import-forms <infl.txt> <wordnet dict dir>".into()),
        };
        return import_forms(&json_path, &oewn_path, Path::new(infl), Path::new(wn), &forms_path);
    }
    if let Some(i) = args.iter().position(|a| a == "--build-wiktionary") {
        let (src, out) = match (args.get(i + 1), args.get(i + 2)) {
            (Some(a), Some(b)) => (a, b),
            _ => return Err("usage: --build-wiktionary <kaikki English .jsonl.gz> <out.lizdict>".into()),
        };
        return wiktionary::build(Path::new(src), Path::new(out));
    }
    if let Some(i) = args.iter().position(|a| a == "--import-oewn") {
        let src = args.get(i + 1).ok_or("usage: --import-oewn <english-wordnet-YYYY.xml.gz>")?;
        return import_oewn(Path::new(src), &oewn_path);
    }

    if !force {
        if let Ok(out) = fs::metadata(&db_path).and_then(|m| m.modified()) {
            let newer = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).map(|t| t > out).unwrap_or(false);
            if !newer(&json_path) && !newer(&forms_path) && !newer(&oewn_path) {
                println!("dictionary.sqlite is up to date");
                return Ok(());
            }
        }
    }

    let start = Instant::now();
    let entries: Vec<Entry> = serde_json::from_str(&fs::read_to_string(&json_path)?)?;
    let oewn = if oewn_path.exists() {
        read_oewn(&oewn_path)?
    } else {
        println!("warning: {} not found; building without modern definitions", oewn_path.display());
        Oewn { synsets: Vec::new(), words: Vec::new() }
    };

    // Build into a temp file and rename, so a failed run never leaves a half-written DB
    let tmp_path = assets.join("dictionary.sqlite.tmp");
    let _ = fs::remove_file(&tmp_path);
    let mut conn = Connection::open(&tmp_path)?;
    conn.execute_batch(
        "PRAGMA journal_mode = OFF;
         PRAGMA synchronous = OFF;
         PRAGMA user_version = 3;
         CREATE TABLE entries (
             key  TEXT NOT NULL,
             word TEXT NOT NULL,
             pos  TEXT NOT NULL,
             defs BLOB NOT NULL
         );
         -- Open English WordNet: plain text (short glosses barely compress one by one, and
         -- the APK compresses the whole file anyway); synonyms are a synset's other words
         CREATE TABLE wn_synsets (
             id      INTEGER PRIMARY KEY,
             def     TEXT NOT NULL,
             example TEXT NOT NULL,
             words   TEXT NOT NULL  -- '|'-separated, in sense order
         );
         CREATE TABLE wn_words (
             key     TEXT NOT NULL,
             word    TEXT NOT NULL,
             pos     TEXT NOT NULL,
             synsets TEXT NOT NULL
         );
         CREATE TABLE word_forms (
             form   TEXT NOT NULL,
             lemma  TEXT NOT NULL,
             labels TEXT NOT NULL
         );",
    )?;

    let tx = conn.transaction()?;
    {
        let mut insert = tx.prepare("INSERT INTO entries (key, word, pos, defs) VALUES (?1, ?2, ?3, ?4)")?;
        for e in &entries {
            let mut enc = ZlibEncoder::new(Vec::new(), Compression::best());
            enc.write_all(serde_json::to_string(&e.definitions)?.as_bytes())?;
            insert.execute(params![e.word.to_lowercase(), e.word, e.pos, enc.finish()?])?;
        }
        let mut members: Vec<Vec<&str>> = vec![Vec::new(); oewn.synsets.len()];
        let mut word = tx.prepare("INSERT INTO wn_words (key, word, pos, synsets) VALUES (?1, ?2, ?3, ?4)")?;
        for (w, pos, ids) in &oewn.words {
            let list: Vec<String> = ids.iter().map(u32::to_string).collect();
            word.execute(params![w.to_lowercase(), w, pos, list.join(",")])?;
            for &id in ids {
                members[id as usize].push(w);
            }
        }
        let mut syn = tx.prepare("INSERT INTO wn_synsets (id, def, example, words) VALUES (?1, ?2, ?3, ?4)")?;
        for (i, (def, ex)) in oewn.synsets.iter().enumerate() {
            syn.execute(params![i as i64, def, ex, members[i].join("|")])?;
        }
    }
    let mut forms = 0;
    if let Ok(tsv) = fs::read_to_string(&forms_path) {
        let mut insert = tx.prepare("INSERT INTO word_forms (form, lemma, labels) VALUES (?1, ?2, ?3)")?;
        for line in tsv.lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
            let mut cols = line.split('\t');
            if let (Some(f), Some(l), Some(t)) = (cols.next(), cols.next(), cols.next()) {
                insert.execute(params![f, l, t])?;
                forms += 1;
            }
        }
    } else {
        println!("warning: {} not found; inflected forms won't be recognised", forms_path.display());
    }
    tx.commit()?;
    conn.execute_batch(
        "CREATE INDEX idx_entries_key ON entries(key);
         CREATE INDEX idx_word_forms_form ON word_forms(form);
         CREATE INDEX idx_wn_words_key ON wn_words(key);
         VACUUM;",
    )?;
    drop(conn);
    fs::rename(&tmp_path, &db_path)?;

    println!(
        "Wrote {} Webster entries, {} OEWN words ({} meanings) and {} word forms to {} ({} KB) in {:?}",
        entries.len(),
        oewn.words.len(),
        oewn.synsets.len(),
        forms,
        db_path.display(),
        fs::metadata(&db_path)?.len() / 1024,
        start.elapsed()
    );
    Ok(())
}

/// Builds assets/word-forms.tsv (form, lemma, labels) from AGID and the WordNet exception
/// lists, keeping only base words the dictionary has. Labels: past, pp (past participle),
/// ing, 3sg, pl, cmp, sup, or form (WordNet irregulars, which carry no label).
fn import_forms(json: &Path, oewn: &Path, infl: &Path, wn: &Path, out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let entries: Vec<Entry> = serde_json::from_str(&fs::read_to_string(json)?)?;
    let mut known: HashSet<String> = entries.iter().map(|e| e.word.to_lowercase()).collect();
    if oewn.exists() {
        known.extend(read_oewn(oewn)?.words.into_iter().map(|w| w.0.to_lowercase()));
    }
    // (form, lemma) -> labels
    let mut map: BTreeMap<(String, String), BTreeSet<&'static str>> = BTreeMap::new();
    let mut add = |form: &str, lemma: &str, label: &'static str| {
        let (form, lemma) = (form.to_lowercase(), lemma.to_lowercase());
        let ok = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_alphabetic() || c == '\'' || c == '-');
        if form != lemma && ok(&form) && ok(&lemma) && known.contains(&lemma) {
            map.entry((form, lemma)).or_default().insert(label);
        }
    };

    // AGID lines: "run V: ran | run | running | runs", "leaf N: leaves, leafs 2"
    for line in fs::read_to_string(infl)?.lines() {
        let Some((head, rest)) = line.split_once(": ") else { continue };
        let Some((lemma, pos)) = head.rsplit_once(' ') else { continue };
        if pos.ends_with('?') || lemma.chars().any(|c| c.is_uppercase()) {
            continue; // unsure part of speech, or a proper noun / abbreviation
        }
        let slots: Vec<&str> = rest.split(" | ").collect();
        let labels: &[&'static str] = match (pos, slots.len()) {
            ("V", 4) => &["past", "pp", "ing", "3sg"],
            ("V", 3) => &["past", "ing", "3sg"], // past tense doubles as past participle
            ("N", 1) => &["pl"],
            ("A", 2) => &["cmp", "sup"],
            _ => continue, // "be" and "wit" have their own layout; WordNet covers them
        };
        for (slot, &label) in slots.iter().zip(labels) {
            for item in slot.split(", ") {
                // "<word><tags> [level] [{explanation}]": skip doubtful tags and rare forms
                let mut parts = item.split(' ');
                let word = parts.next().unwrap_or("");
                if word.ends_with(['~', '!', '?']) {
                    continue;
                }
                let level: f32 = parts.next().and_then(|l| l.parse().ok()).unwrap_or(0.0);
                if level >= 2.0 {
                    continue;
                }
                let word = word.trim_end_matches('<');
                add(word, lemma, label);
                if pos == "V" && slots.len() == 3 && label == "past" {
                    add(word, lemma, "pp");
                }
            }
        }
    }

    // WordNet irregulars: "mice mouse", "went go", "analyses analysis"
    for file in ["noun.exc", "verb.exc", "adj.exc", "adv.exc"] {
        for line in fs::read_to_string(wn.join(file))?.lines() {
            let mut cols = line.split(' ');
            let Some(form) = cols.next() else { continue };
            for lemma in cols {
                if form.contains('_') || lemma.contains('_') {
                    continue; // multi-word entries
                }
                add(form, lemma, "form"); // dropped on output when AGID already labelled it
            }
        }
    }

    let mut f = fs::File::create(out)?;
    writeln!(f, "# Word forms for Lizard's dictionary: form<TAB>lemma<TAB>labels")?;
    writeln!(f, "# Generated by `npm run dictionary -- --import-forms`. Sources: AGID 2016.01.19")?;
    writeln!(f, "# (c) Kevin Atkinson, and WordNet 3.1 exception lists (c) Princeton University.")?;
    writeln!(f, "# See third-party-licenses.txt for the full notices.")?;
    for ((form, lemma), labels) in &map {
        let labels: Vec<&str> = labels.iter().copied().filter(|l| *l != "form" || labels.len() == 1).collect();
        writeln!(f, "{}\t{}\t{}", form, lemma, labels.join(","))?;
    }
    println!("Wrote {} word forms to {}", map.len(), out.display());
    Ok(())
}

/// Converts an Open English WordNet WN-LMF release (.xml.gz) into assets/oewn.json.gz:
/// each synset's definition and first example once, and every word with its synsets in
/// sense order (a synset's words are each other's synonyms).
fn import_oewn(src: &Path, out_path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use quick_xml::events::Event;
    let gz = flate2::read::GzDecoder::new(fs::File::open(src)?);
    let mut reader = quick_xml::Reader::from_reader(std::io::BufReader::new(gz));
    let mut buf = Vec::new();

    let attr = |e: &quick_xml::events::BytesStart, name: &[u8]| -> Option<String> {
        e.try_get_attribute(name).ok().flatten().and_then(|a| a.unescape_value().ok()).map(|v| v.into_owned())
    };
    // (lemma, pos) -> synset ids in sense order; synset id -> (definition, example)
    let mut senses: Vec<((String, String), Vec<String>)> = Vec::new();
    let mut synsets: std::collections::HashMap<String, (String, String)> = Default::default();
    let mut cur_synset = None::<String>;
    let mut text_target: Option<&'static str> = None;
    let pos_name = |p: &str| match p {
        "n" => "noun",
        "v" => "verb",
        "a" | "s" => "adjective",
        "r" => "adverb",
        _ => "",
    };

    loop {
        match reader.read_event_into(&mut buf)? {
            Event::Eof => break,
            Event::Start(e) | Event::Empty(e) => match e.name().as_ref() {
                b"Lemma" => {
                    let w = attr(&e, b"writtenForm").unwrap_or_default();
                    let p = pos_name(&attr(&e, b"partOfSpeech").unwrap_or_default()).to_string();
                    senses.push(((w, p), Vec::new()));
                }
                b"Sense" => {
                    if let (Some(s), Some(last)) = (attr(&e, b"synset"), senses.last_mut()) {
                        last.1.push(s);
                    }
                }
                b"Synset" => {
                    let id = attr(&e, b"id").unwrap_or_default();
                    synsets.insert(id.clone(), (String::new(), String::new()));
                    cur_synset = Some(id);
                }
                b"Definition" => text_target = Some("def"),
                b"Example" => text_target = Some("ex"),
                _ => {}
            },
            Event::Text(t) => {
                if let (Some(target), Some(id)) = (text_target, &cur_synset) {
                    let text = t.unescape()?.trim().to_string();
                    let s = synsets.get_mut(id).unwrap();
                    match target {
                        "def" if s.0.is_empty() => s.0 = text,
                        "ex" if s.1.is_empty() => s.1 = text,
                        _ => {}
                    }
                }
            }
            Event::End(e) => match e.name().as_ref() {
                b"Definition" | b"Example" => text_target = None,
                b"Synset" => cur_synset = None,
                _ => {}
            },
            _ => {}
        }
        buf.clear();
    }

    // Number synsets that have a definition, in file order; merge senses of the same
    // word + part of speech (case-sensitive forms stay separate)
    let mut index: std::collections::HashMap<&str, u32> = Default::default();
    let mut out = Oewn { synsets: Vec::new(), words: Vec::new() };
    let mut ids: Vec<&String> = synsets.keys().collect();
    ids.sort();
    for id in ids {
        let (def, ex) = &synsets[id];
        if !def.is_empty() {
            index.insert(id, out.synsets.len() as u32);
            out.synsets.push((def.clone(), ex.clone()));
        }
    }
    let mut slot_of: std::collections::HashMap<(String, String), usize> = Default::default();
    for ((word, pos), sids) in senses {
        let n = *slot_of.entry((word.clone(), pos.clone())).or_insert_with(|| {
            out.words.push((word, pos, Vec::new()));
            out.words.len() - 1
        });
        for sid in sids {
            if let Some(&i) = index.get(sid.as_str()) {
                if !out.words[n].2.contains(&i) {
                    out.words[n].2.push(i);
                }
            }
        }
    }
    out.words.retain(|w| !w.2.is_empty());
    let mut gz = flate2::write::GzEncoder::new(fs::File::create(out_path)?, Compression::best());
    serde_json::to_writer(&mut gz, &out)?;
    gz.finish()?;
    println!(
        "Wrote {} OEWN words and {} meanings to {} ({} KB)",
        out.words.len(),
        out.synsets.len(),
        out_path.display(),
        fs::metadata(out_path)?.len() / 1024
    );
    Ok(())
}
