use super::blocking;
use git_engine::GitError;
use spellcheck::SpellLanguage;

#[tauri::command]
#[specta::specta]
pub async fn spelling_misspelled(
    languages: Vec<SpellLanguage>,
    words: Vec<String>,
    paths: Vec<String>,
) -> Result<Vec<String>, GitError> {
    blocking("spelling_misspelled", move || {
        spellcheck::with_dictionaries(&paths, |custom| {
            spellcheck::check_with(&languages, &words, custom)
        })
        .map_err(GitError::InvalidState)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn spelling_suggestions(
    languages: Vec<SpellLanguage>,
    word: String,
    paths: Vec<String>,
) -> Result<Vec<String>, GitError> {
    blocking("spelling_suggestions", move || {
        spellcheck::with_dictionaries(&paths, |custom| {
            spellcheck::suggest_with(&languages, &word, custom)
        })
        .map_err(GitError::InvalidState)
    })
    .await
}
