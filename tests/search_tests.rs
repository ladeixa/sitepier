use tempfile::tempdir;

use sitepier::catalog::predefined::predefined_apps;
use sitepier::config::SearchConfig;
use sitepier::search::aliases::AliasStore;
use sitepier::search::{MatchKind, SearchEngine};

fn top_id(query: &str, store: &AliasStore) -> Option<String> {
    let apps = predefined_apps();
    let refs: Vec<_> = apps.iter().collect();
    let results = SearchEngine::search(query, &refs, store, &SearchConfig::default());
    results.first().map(|r| r.entry.id.clone())
}

#[test]
fn alias_and_abbreviation_matching() {
    let store = AliasStore::default();
    assert_eq!(top_id("yt", &store).as_deref(), Some("youtube"));
    assert_eq!(top_id("ytm", &store).as_deref(), Some("youtube-music"));
    assert_eq!(top_id("wa", &store).as_deref(), Some("whatsapp"));
    assert_eq!(top_id("ms outlook", &store).as_deref(), Some("outlook"));
    assert_eq!(top_id("monkey", &store).as_deref(), Some("monkeytype"));
    assert_eq!(top_id("yt-music", &store).as_deref(), Some("youtube-music"));
    assert_eq!(top_id("WA WEB", &store).as_deref(), Some("whatsapp"));
}

#[test]
fn misspelling_and_typo_matching() {
    let store = AliasStore::default();
    // Explicit typo aliases
    assert_eq!(top_id("yuotube", &store).as_deref(), Some("youtube"));
    assert_eq!(
        top_id("yutbe music", &store).as_deref(),
        Some("youtube-music")
    );
    assert_eq!(top_id("whatapp", &store).as_deref(), Some("whatsapp"));
    assert_eq!(top_id("outlok", &store).as_deref(), Some("outlook"));
    assert_eq!(top_id("monkeytyep", &store).as_deref(), Some("monkeytype"));

    // Novel misspellings NOT in the static alias list (handled by Damerau-Levenshtein fuzzy matcher)
    assert_eq!(top_id("youutbe", &store).as_deref(), Some("youtube"));
    assert_eq!(top_id("whtsapp", &store).as_deref(), Some("whatsapp"));
    assert_eq!(top_id("outllook", &store).as_deref(), Some("outlook"));
    assert_eq!(top_id("mnkeytype", &store).as_deref(), Some("monkeytype"));
}

#[test]
fn exact_matches_always_rank_above_prefix_and_fuzzy() {
    let store = AliasStore::default();
    let apps = predefined_apps();
    let refs: Vec<_> = apps.iter().collect();
    let cfg = SearchConfig::default();

    // "youtube" is exact canonical name for YouTube and prefix for YouTube Music.
    let yt_results = SearchEngine::search("youtube", &refs, &store, &cfg);
    assert!(yt_results.len() >= 2);
    assert_eq!(yt_results[0].entry.id, "youtube");
    assert_eq!(yt_results[0].match_kind, MatchKind::ExactName);
    assert_eq!(yt_results[1].entry.id, "youtube-music");
    assert!(yt_results[0].score > yt_results[1].score);

    // "yt" is exact alias for YouTube and prefix for YouTube Music's "yt music".
    let abbr_results = SearchEngine::search("yt", &refs, &store, &cfg);
    assert_eq!(abbr_results[0].entry.id, "youtube");
    assert_eq!(abbr_results[0].match_kind, MatchKind::ExactAlias);
    assert!(abbr_results[0].score > abbr_results[1].score);

    // Keyword search ("email" -> Outlook, "typing" -> Monkeytype)
    assert_eq!(top_id("email", &store).as_deref(), Some("outlook"));
    assert_eq!(top_id("typing", &store).as_deref(), Some("monkeytype"));
}

#[test]
fn punctuation_and_whitespace_normalization() {
    let store = AliasStore::default();
    assert_eq!(
        top_id("  You---Tube!! ", &store).as_deref(),
        Some("youtube")
    );
    assert_eq!(
        top_id("YouTube_Music", &store).as_deref(),
        Some("youtube-music")
    );
    assert_eq!(top_id("Whats.App", &store).as_deref(), Some("whatsapp"));
}

#[test]
fn custom_aliases_persist_and_are_never_overwritten() {
    let tmp = tempdir().unwrap();
    let alias_file = tmp.path().join("aliases.toml");

    let mut store = AliasStore::load(&alias_file).unwrap();
    assert!(store.add_alias("youtube", "qzx99", &alias_file).unwrap());
    assert!(store.add_alias("youtube", "tubebox", &alias_file).unwrap());
    // Duplicate normalized alias returns false without error.
    assert!(!store.add_alias("youtube", "QZX99", &alias_file).unwrap());

    // Reload from disk simulating an app update/restart.
    let mut reloaded = AliasStore::load(&alias_file).unwrap();
    assert_eq!(top_id("qzx99", &reloaded).as_deref(), Some("youtube"));
    assert_eq!(top_id("tubebox", &reloaded).as_deref(), Some("youtube"));

    // Edit alias
    let apps = predefined_apps();
    let yt_builtin = &apps.iter().find(|a| a.id == "youtube").unwrap().aliases;
    reloaded
        .edit_alias("youtube", "qzx99", "myvideos", yt_builtin, &alias_file)
        .unwrap();

    let reloaded2 = AliasStore::load(&alias_file).unwrap();
    assert_eq!(top_id("myvideos", &reloaded2).as_deref(), Some("youtube"));
    assert_eq!(top_id("qzx99", &reloaded2), None);

    // Remove alias
    let mut reloaded3 = reloaded2;
    assert!(reloaded3
        .remove_alias("youtube", "tubebox", yt_builtin, &alias_file)
        .unwrap());
    let reloaded4 = AliasStore::load(&alias_file).unwrap();
    assert!(!reloaded4
        .custom_aliases("youtube")
        .iter()
        .any(|a| a == "tubebox"));
}
