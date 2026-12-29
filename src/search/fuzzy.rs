/// Normalize text for case-insensitive, punctuation-tolerant, whitespace-collapsed matching.
///
/// Examples:
/// - `"You-Tube  Web!"` -> `"you tube web"`
/// - `"  YT_Music "` -> `"yt music"`
pub fn normalize(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut last_space = true;
    for ch in input.chars() {
        if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Remove all whitespace from normalized text for compact comparisons (`"you tube"` == `"youtube"`).
pub fn compact(normalized: &str) -> String {
    normalized.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Optimal String Alignment (restricted Damerau-Levenshtein) edit distance.
///
/// Treats adjacent character transpositions (e.g. `yuotube` vs `youtube`, `monkeytyep` vs `monkeytype`)
/// as a single edit, making typo matching much more accurate than plain Levenshtein.
pub fn damerau_levenshtein(a: &str, b: &str) -> usize {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let m = a_chars.len();
    let n = b_chars.len();

    if m == 0 {
        return n;
    }
    if n == 0 {
        return m;
    }

    let mut d = vec![vec![0usize; n + 1]; m + 1];
    for (i, row) in d.iter_mut().enumerate().take(m + 1) {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate().take(n + 1) {
        *cell = j;
    }

    for i in 1..=m {
        for j in 1..=n {
            let cost = usize::from(a_chars[i - 1] != b_chars[j - 1]);
            let mut val = (d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1)
                .min(d[i - 1][j - 1] + cost);

            if i > 1
                && j > 1
                && a_chars[i - 1] == b_chars[j - 2]
                && a_chars[i - 2] == b_chars[j - 1]
            {
                val = val.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = val;
        }
    }

    d[m][n]
}

/// Normalized similarity in `[0.0, 1.0]` based on Damerau-Levenshtein distance.
pub fn similarity(a: &str, b: &str) -> f64 {
    if a.is_empty() && b.is_empty() {
        return 1.0;
    }
    let max_len = a.chars().count().max(b.chars().count());
    if max_len == 0 {
        return 0.0;
    }
    let dist = damerau_levenshtein(a, b);
    1.0 - (dist as f64 / max_len as f64)
}

/// Token-aware fuzzy similarity between a multi-word query and a candidate string.
///
/// Combines direct string similarity, space-stripped similarity, and per-token best matches
/// so misspellings like `"yutbe music"` cleanly match `"youtube music"`.
pub fn fuzzy_score(query_norm: &str, candidate_norm: &str) -> f64 {
    if query_norm.is_empty() || candidate_norm.is_empty() {
        return 0.0;
    }

    let direct = similarity(query_norm, candidate_norm);
    let compact_score = similarity(&compact(query_norm), &compact(candidate_norm));

    let q_tokens: Vec<&str> = query_norm.split_whitespace().collect();
    let c_tokens: Vec<&str> = candidate_norm.split_whitespace().collect();

    let token_score = if q_tokens.len() > 1 && !c_tokens.is_empty() {
        let mut sum = 0.0;
        for qt in &q_tokens {
            let best_for_qt = c_tokens
                .iter()
                .map(|ct| {
                    if ct.starts_with(qt) && qt.len() >= 2 {
                        0.85 + 0.15 * (qt.len() as f64 / ct.len() as f64)
                    } else {
                        similarity(qt, ct)
                    }
                })
                .fold(0.0_f64, f64::max);
            sum += best_for_qt;
        }
        // Mild penalty if candidate has many extra unmatched tokens.
        let avg = sum / q_tokens.len() as f64;
        let coverage = (q_tokens.len().min(c_tokens.len()) as f64) / (c_tokens.len() as f64);
        avg * (0.85 + 0.15 * coverage)
    } else if q_tokens.len() == 1 && c_tokens.len() > 1 {
        // Single-word query compared against individual tokens of candidate.
        let qt = q_tokens[0];
        let best = c_tokens
            .iter()
            .map(|ct| similarity(qt, ct))
            .fold(0.0_f64, f64::max);
        best * 0.9
    } else {
        0.0
    };

    let subseq = if is_ordered_subsequence(&compact(query_norm), &compact(candidate_norm))
        && query_norm.len() >= 3
    {
        let ratio = compact(query_norm).len() as f64 / compact(candidate_norm).len().max(1) as f64;
        0.55 + 0.30 * ratio
    } else {
        0.0
    };

    direct.max(compact_score).max(token_score).max(subseq)
}

fn is_ordered_subsequence(needle: &str, haystack: &str) -> bool {
    let mut h_iter = haystack.chars();
    for nc in needle.chars() {
        if !h_iter.any(|hc| hc == nc) {
            return false;
        }
    }
    true
}
