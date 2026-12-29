pub mod aliases;
pub mod fuzzy;

use crate::catalog::CatalogEntry;
use crate::config::SearchConfig;
use crate::search::aliases::AliasStore;
use crate::search::fuzzy::{compact, fuzzy_score, normalize};

/// How a search result matched the user's query.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MatchKind {
    ExactName,
    ExactAlias,
    Prefix,
    Substring,
    Fuzzy,
    Keyword,
}

impl MatchKind {
    pub fn label(&self) -> &'static str {
        match self {
            MatchKind::ExactName => "exact",
            MatchKind::ExactAlias => "alias",
            MatchKind::Prefix => "prefix",
            MatchKind::Substring => "substring",
            MatchKind::Fuzzy => "fuzzy",
            MatchKind::Keyword => "keyword",
        }
    }
}

/// A ranked search match for a catalog application.
#[derive(Debug, Clone)]
pub struct SearchResult<'a> {
    pub entry: &'a CatalogEntry,
    pub score: u32,
    pub match_kind: MatchKind,
    pub matched_term: String,
}

/// Multi-strategy search engine supporting exact canonical names, exact aliases,
/// prefix/substring matching, Damerau-Levenshtein fuzzy typo matching, and keyword search.
pub struct SearchEngine;

impl SearchEngine {
    /// Search catalog entries with alias resolution and configurable ranking.
    ///
    /// Exact matches always rank above prefix/substring matches, which always rank above
    /// fuzzy and keyword matches.
    pub fn search<'a>(
        query: &str,
        entries: &[&'a CatalogEntry],
        alias_store: &AliasStore,
        config: &SearchConfig,
    ) -> Vec<SearchResult<'a>> {
        let q_norm = normalize(query);
        if q_norm.is_empty() {
            return entries
                .iter()
                .map(|entry| SearchResult {
                    entry,
                    score: 100,
                    match_kind: MatchKind::ExactName,
                    matched_term: entry.name.clone(),
                })
                .collect();
        }

        let q_compact = compact(&q_norm);
        let mut results = Vec::new();

        for &entry in entries {
            if let Some(best) = Self::score_entry(entry, &q_norm, &q_compact, alias_store, config) {
                results.push(best);
            }
        }

        results.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.entry.name.len().cmp(&b.entry.name.len()))
                .then_with(|| {
                    a.entry
                        .name
                        .to_lowercase()
                        .cmp(&b.entry.name.to_lowercase())
                })
        });

        if config.max_results > 0 && results.len() > config.max_results {
            results.truncate(config.max_results);
        }

        results
    }

    fn score_entry<'a>(
        entry: &'a CatalogEntry,
        q_norm: &str,
        q_compact: &str,
        alias_store: &AliasStore,
        config: &SearchConfig,
    ) -> Option<SearchResult<'a>> {
        let mut best: Option<SearchResult<'a>> = None;
        let mut consider = |score: u32, kind: MatchKind, term: String| {
            if best.as_ref().map(|b| score > b.score).unwrap_or(true) {
                best = Some(SearchResult {
                    entry,
                    score,
                    match_kind: kind,
                    matched_term: term,
                });
            }
        };

        let name_norm = normalize(&entry.name);
        let name_compact = compact(&name_norm);
        let id_norm = normalize(&entry.id);

        // 1. Exact canonical name or ID match (1000)
        if name_norm == q_norm || name_compact == q_compact || id_norm == q_norm {
            consider(1000, MatchKind::ExactName, entry.name.clone());
        }

        // Gather effective aliases (user custom + non-suppressed built-ins)
        let effective_aliases = alias_store.effective_aliases(&entry.id, &entry.aliases);
        let custom_norms: Vec<String> = alias_store
            .custom_aliases(&entry.id)
            .iter()
            .map(|a| normalize(a))
            .collect();

        // 2. Exact alias match (940 for user custom alias, 920 for built-in alias)
        for alias in &effective_aliases {
            let a_norm = normalize(alias);
            let a_compact = compact(&a_norm);
            if a_norm == q_norm || a_compact == q_compact {
                let score = if custom_norms.contains(&a_norm) {
                    940
                } else {
                    920
                };
                consider(score, MatchKind::ExactAlias, alias.clone());
            }
        }

        // 3. Prefix match on canonical name or alias (760..860)
        if name_norm.starts_with(q_norm) || name_compact.starts_with(q_compact) {
            let ratio = q_compact.len() as f64 / name_compact.len().max(1) as f64;
            let score = 800 + (ratio * 60.0) as u32;
            consider(score, MatchKind::Prefix, entry.name.clone());
        }
        for alias in &effective_aliases {
            let a_norm = normalize(alias);
            let a_compact = compact(&a_norm);
            if a_norm.starts_with(q_norm) || a_compact.starts_with(q_compact) {
                let ratio = q_compact.len() as f64 / a_compact.len().max(1) as f64;
                let score = 760 + (ratio * 55.0) as u32;
                consider(score, MatchKind::Prefix, alias.clone());
            }
        }

        // 4. Substring match on canonical name or alias (620..720)
        if q_norm.len() >= 2 && (name_norm.contains(q_norm) || name_compact.contains(q_compact)) {
            let ratio = q_compact.len() as f64 / name_compact.len().max(1) as f64;
            let score = 660 + (ratio * 50.0) as u32;
            consider(score, MatchKind::Substring, entry.name.clone());
        }
        for alias in &effective_aliases {
            let a_norm = normalize(alias);
            let a_compact = compact(&a_norm);
            if q_norm.len() >= 2 && (a_norm.contains(q_norm) || a_compact.contains(q_compact)) {
                let ratio = q_compact.len() as f64 / a_compact.len().max(1) as f64;
                let score = 620 + (ratio * 45.0) as u32;
                consider(score, MatchKind::Substring, alias.clone());
            }
        }

        // 5. Fuzzy matching for misspellings (420..600)
        // Require query length >= 3 to avoid noisy fuzzy hits on 1-2 char abbreviations.
        if q_compact.len() >= 3 {
            let name_sim = fuzzy_score(q_norm, &name_norm);
            if name_sim >= config.fuzzy_threshold {
                let score = 440 + (name_sim * 160.0) as u32;
                consider(score, MatchKind::Fuzzy, entry.name.clone());
            }

            for alias in &effective_aliases {
                let a_norm = normalize(alias);
                if compact(&a_norm).len() < 3 {
                    continue;
                }
                let sim = fuzzy_score(q_norm, &a_norm);
                if sim >= config.fuzzy_threshold {
                    let score = 420 + (sim * 155.0) as u32;
                    consider(score, MatchKind::Fuzzy, alias.clone());
                }
            }
        }

        // 6. Keyword & description matching (220..400)
        let q_tokens: Vec<&str> = q_norm.split_whitespace().collect();
        for kw in &entry.keywords {
            let kw_norm = normalize(kw);
            if kw_norm == q_norm {
                consider(400, MatchKind::Keyword, kw.clone());
            } else if kw_norm.starts_with(q_norm) && q_norm.len() >= 2 {
                consider(360, MatchKind::Keyword, kw.clone());
            } else if q_tokens.iter().any(|t| *t == kw_norm) {
                consider(340, MatchKind::Keyword, kw.clone());
            } else if q_compact.len() >= 4 && fuzzy_score(q_norm, &kw_norm) >= 0.72 {
                consider(300, MatchKind::Keyword, kw.clone());
            }
        }

        if config.match_descriptions && q_norm.len() >= 3 {
            let desc_norm = normalize(&entry.description);
            if desc_norm.contains(q_norm) {
                consider(260, MatchKind::Keyword, entry.description.clone());
            } else if q_tokens.len() > 1
                && q_tokens
                    .iter()
                    .all(|t| t.len() >= 2 && desc_norm.contains(t))
            {
                consider(240, MatchKind::Keyword, entry.description.clone());
            }
        }

        // Also match domain/URL substring as a low-tier keyword match.
        let url_norm = normalize(&entry.url);
        if q_norm.len() >= 3 && url_norm.contains(q_norm) {
            consider(230, MatchKind::Keyword, entry.url.clone());
        }

        best
    }
}
