use serde::{Deserialize, Serialize};
use spellbook::Dictionary;
use std::borrow::Cow;
use std::sync::OnceLock;
use unicode_normalization::{IsNormalized, UnicodeNormalization, is_nfc_quick};

const MAX_SUGGESTIONS: usize = 8;

pub const NOTICES: &str = concat!(
    "Spelling dictionaries\n\nen_US (LibreOffice, from SCOWL)\n\n",
    include_str!("../dictionaries/README_en_US.txt"),
    "\n\nru_RU (LibreOffice)\n\n",
    include_str!("../dictionaries/README_ru_RU.txt"),
);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub enum SpellLanguage {
    #[serde(rename = "en_US")]
    EnUs,
    #[serde(rename = "ru_RU")]
    RuRu,
}

impl SpellLanguage {
    fn covers(self, word: &str) -> bool {
        let mut letters = word.chars().filter(|ch| ch.is_alphabetic()).peekable();
        letters.peek().is_some()
            && letters.all(|ch| match self {
                Self::EnUs => ch.is_ascii_alphabetic(),
                Self::RuRu => is_cyrillic(ch),
            })
    }

    fn dictionary(self) -> Option<&'static Dictionary> {
        static EN_US: OnceLock<Option<Dictionary>> = OnceLock::new();
        static RU_RU: OnceLock<Option<Dictionary>> = OnceLock::new();
        let (cell, aff, dic, extra) = match self {
            Self::EnUs => (
                &EN_US,
                include_str!("../dictionaries/en_US.aff"),
                include_str!("../dictionaries/en_US.dic"),
                include_str!("../dictionaries/en_US_dev.dic"),
            ),
            Self::RuRu => (
                &RU_RU,
                include_str!("../dictionaries/ru_RU.aff"),
                include_str!("../dictionaries/ru_RU.dic"),
                include_str!("../dictionaries/ru_RU_dev.dic"),
            ),
        };
        cell.get_or_init(|| {
            let started = std::time::Instant::now();
            match Dictionary::new(aff, dic) {
                Ok(mut dictionary) => {
                    for entry in extra.lines().filter(|line| !line.is_empty()) {
                        if let Err(err) = dictionary.add(entry) {
                            tracing::error!(error = ?err, entry, context = "spelling supplement");
                        }
                    }
                    tracing::info!(language = ?self, elapsed = ?started.elapsed(), "spelling dictionary loaded");
                    Some(dictionary)
                }
                Err(err) => {
                    tracing::error!(error = ?err, language = ?self, context = "spelling dictionary");
                    None
                }
            }
        })
        .as_ref()
    }
}

fn is_cyrillic(ch: char) -> bool {
    matches!(ch, '\u{0400}'..='\u{04FF}')
}

fn normalized(word: &str) -> Cow<'_, str> {
    if word.is_ascii() || is_nfc_quick(word.chars()) == IsNormalized::Yes {
        Cow::Borrowed(word)
    } else {
        Cow::Owned(word.nfc().collect())
    }
}

fn covering<'a>(
    languages: &'a [SpellLanguage],
    word: &'a str,
) -> impl Iterator<Item = &'a Dictionary> {
    languages
        .iter()
        .filter(move |language| language.covers(word))
        .filter_map(|language| -> Option<&'a Dictionary> { language.dictionary() })
}

#[must_use]
pub fn misspelled(languages: &[SpellLanguage], words: &[String]) -> Vec<String> {
    check_with(languages, words, &[])
}

pub fn check_with(
    languages: &[SpellLanguage],
    words: &[String],
    custom: &[Dictionary],
) -> Vec<String> {
    words
        .iter()
        .filter(|word| {
            let word = normalized(word);
            let mut dictionaries = covering(languages, &word).chain(custom).peekable();
            dictionaries.peek().is_some() && !dictionaries.any(|dictionary| dictionary.check(&word))
        })
        .cloned()
        .collect()
}

#[must_use]
pub fn suggestions(languages: &[SpellLanguage], word: &str) -> Vec<String> {
    suggest_with(languages, word, &[])
}

pub fn suggest_with(languages: &[SpellLanguage], word: &str, custom: &[Dictionary]) -> Vec<String> {
    let word = normalized(word);
    let mut out = Vec::new();
    for dictionary in covering(languages, &word).chain(custom) {
        let mut found = Vec::new();
        dictionary.suggest(&word, &mut found);
        for suggestion in found {
            if !out.contains(&suggestion) {
                out.push(suggestion);
            }
        }
    }
    out.truncate(MAX_SUGGESTIONS);
    out
}

#[derive(Default)]
struct Custom {
    files: Vec<(std::path::PathBuf, u64)>,
    dictionaries: std::sync::Arc<Vec<Dictionary>>,
}

fn dictionary_text(path: &std::path::Path, optional: bool) -> Result<String, String> {
    use std::io::Read as _;
    const MAX: u64 = 16 * 1024 * 1024;
    let problem = |e: std::io::Error| format!("{}: {e}", path.display());
    let invalid = || {
        format!(
            "Expected a regular dictionary file up to 16 MiB: {}",
            path.display()
        )
    };
    let size = match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() <= MAX => meta.len() as usize,
        Ok(_) => return Err(invalid()),
        Err(e) if optional && e.kind() == std::io::ErrorKind::NotFound => {
            return Ok("SET UTF-8\n".into());
        }
        Err(e) => return Err(problem(e)),
    };
    let mut text = String::with_capacity(size + 1);
    std::fs::File::open(path)
        .map_err(problem)?
        .take(MAX + 1)
        .read_to_string(&mut text)
        .map_err(problem)?;
    if text.len() as u64 > MAX {
        return Err(invalid());
    }
    Ok(text)
}

pub fn with_dictionaries<T>(
    paths: &[String],
    run: impl FnOnce(&[Dictionary]) -> T,
) -> Result<T, String> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    use std::sync::Arc;
    static CACHE: OnceLock<std::sync::Mutex<Custom>> = OnceLock::new();
    if paths.is_empty() {
        return Ok(run(&[]));
    }
    if paths.len() > 16 {
        return Err("Choose up to 16 dictionaries.".into());
    }
    let cache = CACHE.get_or_init(Default::default);
    let mut files = Vec::with_capacity(paths.len());
    let mut texts = Vec::with_capacity(paths.len());
    for path in paths {
        let dic = std::path::PathBuf::from(path);
        if !dic
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("dic"))
        {
            return Err(format!("Expected a .dic file: {path}"));
        }
        let text = dictionary_text(&dic, false)?;
        let aff = dictionary_text(&dic.with_extension("aff"), true)?;
        let mut hash = DefaultHasher::new();
        text.hash(&mut hash);
        aff.hash(&mut hash);
        files.push((dic, hash.finish()));
        texts.push((text, aff));
    }
    let cached = {
        let entry = cache.lock().map_err(|e| e.to_string())?;
        (entry.files == files).then(|| Arc::clone(&entry.dictionaries))
    };
    if let Some(cached) = cached {
        return Ok(run(&cached));
    }
    let mut dictionaries = Vec::new();
    for ((dic, aff), (path, _)) in texts.into_iter().zip(&files) {
        dictionaries.push(
            Dictionary::new(
                aff.trim_start_matches('\u{feff}'),
                dic.trim_start_matches('\u{feff}'),
            )
            .map_err(|e| format!("{}: {e}", path.display()))?,
        );
    }
    let dictionaries = Arc::new(dictionaries);
    *cache.lock().map_err(|e| e.to_string())? = Custom {
        files,
        dictionaries: Arc::clone(&dictionaries),
    };
    Ok(run(&dictionaries))
}

#[cfg(test)]
mod custom_tests {
    #[test]
    fn reads_dictionary_and_affixes_from_matching_paths() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/dictionaries/en_US.dic");
        let words = vec!["trees".to_owned(), "cogitxyzzy".to_owned()];
        let wrong = super::with_dictionaries(&[path.into()], |custom| {
            super::check_with(&[], &words, custom)
        })
        .unwrap();
        assert_eq!(wrong, ["cogitxyzzy"]);
        assert!(super::with_dictionaries(&[format!("{path}.txt")], |_| ()).is_err());
    }

    #[test]
    fn plain_dictionary_works_without_builtins() {
        let custom = spellbook::Dictionary::new("SET UTF-8\n", "1\ncogit\n").unwrap();
        let words = vec!["cogit".into(), "cogitt".into()];
        assert_eq!(super::check_with(&[], &words, &[custom]), ["cogitt"]);
    }
}

#[test]
fn review_same_timestamp_dictionary_replacement_is_visible() {
    let path = std::env::temp_dir().join(format!("cogit-test-{}.dic", std::process::id()));
    let mut file = std::fs::File::create_new(&path).unwrap();
    use std::io::Write as _;
    file.write_all(b"1\nalpha\n").unwrap();
    drop(file);
    let stamp = path.metadata().unwrap().modified().unwrap();
    let check = || {
        with_dictionaries(&[path.to_string_lossy().into_owned()], |custom| {
            check_with(&[], &["alpha".into(), "bravo".into()], custom)
        })
        .unwrap()
    };
    let first = check();
    let mut file = std::fs::File::create(&path).unwrap();
    file.write_all(b"1\nbravo\n").unwrap();
    file.set_modified(stamp).unwrap();
    drop(file);
    let second = check();
    std::fs::remove_file(path).unwrap();
    assert_eq!(first, ["bravo"]);
    assert_eq!(second, ["alpha"]);
}
