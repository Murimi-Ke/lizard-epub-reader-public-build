//! Base-word guesses for inflected English words ("walked" → "walk", "cities" → "city").
//!
//! A port of WordNet's "morphy" detachment rules plus doubled consonants ("stopped" →
//! "stop"). These are only the last resort: the dictionary's `word_forms` table (AGID and
//! WordNet irregulars) is tried first, and callers keep only guesses the dictionary has.

/// (suffix, replacement, label) — label as in the word_forms table.
const RULES: &[(&str, &str, &str)] = &[
    // nouns
    ("ses", "s", "pl"),
    ("xes", "x", "pl"),
    ("zes", "z", "pl"),
    ("ches", "ch", "pl"),
    ("shes", "sh", "pl"),
    ("men", "man", "pl"),
    ("ies", "y", "pl"),
    ("s", "", "s"),
    // verbs
    ("es", "e", "3sg"),
    ("es", "", "3sg"),
    ("ied", "y", "past"),
    ("ed", "e", "past"),
    ("ed", "", "past"),
    ("ing", "e", "ing"),
    ("ing", "", "ing"),
    // adjectives
    ("ier", "y", "cmp"),
    ("iest", "y", "sup"),
    ("er", "", "cmp"),
    ("est", "", "sup"),
    ("er", "e", "cmp"),
    ("est", "e", "sup"),
];

/// Shortest base word a rule may produce: keeps "bus" from becoming "bu", "is" from "i".
const MIN_BASE: usize = 3;

/// Candidate base words for `word` (lowercase), most likely first, without duplicates.
pub fn candidates(word: &str) -> Vec<(String, &'static str)> {
    let mut out: Vec<(String, &'static str)> = Vec::new();
    let mut push = |base: String, label: &'static str| {
        if base.chars().count() >= MIN_BASE && base != word && !out.iter().any(|(b, _)| *b == base) {
            out.push((base, label));
        }
    };
    for &(suffix, repl, label) in RULES {
        let Some(stem) = word.strip_suffix(suffix) else { continue };
        // "glass", "bus", "analysis" aren't plurals
        if suffix == "s" && (word.ends_with("ss") || word.ends_with("us") || word.ends_with("is")) {
            continue;
        }
        push(format!("{stem}{repl}"), label);
        // "stopped" → "stopp" → "stop", "bigger" → "bigg" → "big"
        if repl.is_empty() && matches!(suffix, "ed" | "ing" | "er" | "est") {
            let b = stem.as_bytes();
            if b.len() >= 2 && b[b.len() - 1] == b[b.len() - 2] && !b"aeiou".contains(&b[b.len() - 1]) {
                push(stem[..stem.len() - 1].to_string(), label);
            }
        }
    }
    out
}

/// Readable description of a word_forms label list: "past tense", "plural", …
pub fn describe(labels: &str) -> String {
    let parts: Vec<&str> = labels.split(',').map(str::trim).collect();
    let has = |l: &str| parts.contains(&l);
    if has("past") && has("pp") {
        return "past tense and past participle".into();
    }
    let names: Vec<&str> = parts
        .iter()
        .map(|l| match *l {
            "past" => "past tense",
            "pp" => "past participle",
            "ing" => "present participle",
            "3sg" => "present tense",
            "pl" => "plural",
            "s" => "plural or present tense",
            "cmp" => "comparative",
            "sup" => "superlative",
            _ => "form",
        })
        .collect();
    if names.is_empty() { "form".into() } else { names.join(" and ") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bases(w: &str) -> Vec<String> {
        candidates(w).into_iter().map(|(b, _)| b).collect()
    }

    #[test]
    fn regular_forms() {
        assert!(bases("walked").contains(&"walk".into()));
        assert!(bases("hoped").contains(&"hope".into()));
        assert!(bases("cities").contains(&"city".into()));
        assert!(bases("churches").contains(&"church".into()));
        assert!(bases("making").contains(&"make".into()));
        assert!(bases("carried").contains(&"carry".into()));
        assert!(bases("happier").contains(&"happy".into()));
        assert!(bases("fishermen").contains(&"fisherman".into()));
    }

    #[test]
    fn doubled_consonants() {
        assert!(bases("stopped").contains(&"stop".into()));
        assert!(bases("running").contains(&"run".into()));
        assert!(bases("biggest").contains(&"big".into()));
        assert!(!bases("seeing").contains(&"se".into()));
    }

    #[test]
    fn leaves_non_plurals_alone() {
        assert!(bases("bus").is_empty());
        assert!(bases("glass").is_empty());
        assert!(bases("analysis").is_empty());
        assert!(bases("is").is_empty());
    }

    #[test]
    fn labels() {
        assert_eq!(describe("past,pp"), "past tense and past participle");
        assert_eq!(describe("pl"), "plural");
        assert_eq!(describe("3sg,pl"), "present tense and plural");
        assert_eq!(describe("form"), "form");
    }
}
