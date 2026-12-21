//! Fuzzy subsequence matcher with a deterministic, explainable score.
//!
//! The scorer is a small dynamic program over the query and candidate. It
//! keeps only two rows of state, and both are stored in [`FuzzyMatcher`] so a
//! search over thousands of items performs **no heap allocation per item**.
//!
//! Ranking intent, from strongest to weakest:
//!
//! 1. exact case-insensitive equality (`EXACT_BONUS`),
//! 2. a contiguous prefix of the candidate (`PREFIX_BONUS` + start bonus),
//! 3. consecutive matched characters (`CONSECUTIVE_BONUS`),
//! 4. matches at the start of words (`WORD_BONUS`, `START_BONUS`),
//! 5. scattered matches (base score only).
//!
//! Equal scores are resolved by the caller through the original item index.

/// Base score awarded for every matched query character.
const BASE: i64 = 10;
/// Extra score when the first matched character is at index 0.
const START_BONUS: i64 = 32;
/// Extra score when a match starts a word (after a separator or camelCase).
const WORD_BONUS: i64 = 18;
/// Extra score when this character immediately follows the previous match.
const CONSECUTIVE_BONUS: i64 = 25;
/// Bonus for a contiguous match at the very beginning of the candidate.
const PREFIX_BONUS: i64 = 300;
/// Bonus for matching the whole candidate exactly.
const EXACT_BONUS: i64 = 1_000;

const NEG: i64 = i64::MIN / 4;

/// Reusable fuzzy matcher.
#[derive(Debug)]
pub struct FuzzyMatcher {
    query: Vec<char>,
    /// Best score for matching the first `k` query chars in the processed
    /// candidate prefix.
    best: Vec<i64>,
    /// Best score for matching the first `k` query chars with the last match
    /// ending at the current candidate character.
    run: Vec<i64>,
    /// For an all-ASCII query of at most 64 characters, `ascii_masks[b]` has
    /// bit `k` set when query character `k` equals ASCII byte `b`
    /// (case-insensitively). This lets the scorer touch only the query
    /// positions that actually match the current candidate byte.
    ascii_masks: [u64; 128],
    simple_ascii: bool,
}

impl Default for FuzzyMatcher {
    fn default() -> Self {
        Self {
            query: Vec::new(),
            best: Vec::new(),
            run: Vec::new(),
            ascii_masks: [0; 128],
            simple_ascii: true,
        }
    }
}

impl FuzzyMatcher {
    /// Create an empty matcher.
    pub fn new() -> Self {
        Self::default()
    }

    /// Replace the query, reusing the internal buffers.
    pub fn set_query(&mut self, query: &str) {
        self.query.clear();
        self.query.extend(query.chars());
        let len = self.query.len() + 1;
        self.best.clear();
        self.best.resize(len, NEG);
        self.run.clear();
        self.run.resize(len, NEG);

        self.ascii_masks = [0; 128];
        self.simple_ascii = self.query.len() <= 64 && self.query.iter().all(char::is_ascii);
        if self.simple_ascii {
            for (index, ch) in self.query.iter().enumerate() {
                let byte = (*ch as u8).to_ascii_lowercase();
                self.ascii_masks[usize::from(byte)] |= 1u64 << index;
            }
        }
    }

    /// The current query as a string slice, when it is empty.
    pub fn is_empty(&self) -> bool {
        self.query.is_empty()
    }

    /// Number of Unicode scalar values in the query.
    pub fn query_len(&self) -> usize {
        self.query.len()
    }

    /// Compare the current query with `query` without allocating.
    pub fn query_eq(&self, query: &str) -> bool {
        let mut chars = query.chars();
        for &expected in &self.query {
            match chars.next() {
                Some(actual) if actual == expected => {}
                _ => return false,
            }
        }
        chars.next().is_none()
    }

    /// Score `candidate` against the current query.
    ///
    /// Returns `None` when the query is not a subsequence of the candidate.
    /// An empty query matches everything with score 0.
    pub fn score(&mut self, candidate: &str) -> Option<i64> {
        if self.query.is_empty() {
            return Some(0);
        }
        if self.simple_ascii {
            if candidate.is_ascii() {
                self.score_ascii(candidate.as_bytes())
            } else {
                self.score_ascii_candidate(candidate)
            }
        } else {
            self.score_general(candidate)
        }
    }

    /// Fast path for an ASCII query and a candidate that may contain non-ASCII
    /// UTF-8 characters.
    ///
    /// Only characters that can match the ASCII query participate in the
    /// dynamic program; other Unicode characters still advance the word
    /// boundary state with their real Unicode properties. A rare non-ASCII
    /// character whose lowercase form is a single ASCII character (for
    /// example U+212A KELVIN SIGN) falls back to the general path only when
    /// the query actually contains that character.
    fn score_ascii_candidate(&mut self, candidate: &str) -> Option<i64> {
        let m = self.query.len();
        self.best.fill(NEG);
        self.best[0] = 0;

        let mut query_index = 0usize;
        let mut prefix = true;
        let mut previous: Option<char> = None;
        let mut prev_mask = 0u64;
        let mut candidate_len = 0usize;

        for (position, ch) in candidate.chars().enumerate() {
            candidate_len += 1;
            if ch.is_ascii() {
                let byte = ch as u8;
                if prefix && query_index < m {
                    if (self.query[query_index] as u8).eq_ignore_ascii_case(&byte) {
                        query_index += 1;
                    } else {
                        prefix = false;
                    }
                }

                let matched = self.ascii_masks[usize::from(byte.to_ascii_lowercase())];
                if matched != 0 {
                    let boundary = if position == 0 {
                        START_BONUS
                    } else if let Some(prev) = previous {
                        let word_start = if prev.is_ascii() {
                            is_word_start_ascii(prev as u8, byte)
                        } else {
                            is_word_start(Some(prev), ch)
                        };
                        if word_start { WORD_BONUS } else { 0 }
                    } else {
                        0
                    };
                    let mut mask = matched;
                    while mask != 0 {
                        let bit = 63 - mask.leading_zeros() as usize;
                        mask &= !(1u64 << bit);
                        let k = bit + 1;

                        let mut prior = self.best[k - 1];
                        if bit > 0 && (prev_mask & (1u64 << (bit - 1))) != 0 {
                            let previous_run = self.run[k - 1];
                            if previous_run != NEG {
                                prior = prior.max(previous_run + CONSECUTIVE_BONUS);
                            }
                        }
                        if prior == NEG {
                            self.run[k] = NEG;
                        } else {
                            let new_run = prior + BASE + boundary;
                            self.run[k] = new_run;
                            if new_run > self.best[k] {
                                self.best[k] = new_run;
                            }
                        }
                    }
                }
                prev_mask = matched;
            } else {
                if let Some(byte) = ascii_lowercase_of_char(ch) {
                    if self.ascii_masks[usize::from(byte)] != 0 {
                        return self.score_general(candidate);
                    }
                }
                if prefix && query_index < m {
                    prefix = false;
                }
                prev_mask = 0;
            }
            previous = Some(ch);
        }

        let mut score = self.best[m];
        if score == NEG {
            return None;
        }
        if query_index == m {
            score += PREFIX_BONUS;
            if candidate_len == m {
                score += EXACT_BONUS;
            }
        }
        Some(score)
    }

    /// Fast path for an ASCII query and an ASCII candidate.
    ///
    /// The dynamic program is identical to [`Self::score_general`], but only
    /// query positions equal to the current candidate byte are visited.
    fn score_ascii(&mut self, bytes: &[u8]) -> Option<i64> {
        let m = self.query.len();
        self.best.fill(NEG);
        self.best[0] = 0;

        let mut query_index = 0usize;
        let mut prefix = true;
        let mut previous: u8 = 0;
        let mut prev_mask = 0u64;

        for (position, &byte) in bytes.iter().enumerate() {
            if prefix && query_index < m {
                if (self.query[query_index] as u8).eq_ignore_ascii_case(&byte) {
                    query_index += 1;
                } else {
                    prefix = false;
                }
            }

            let matched = self.ascii_masks[usize::from(byte.to_ascii_lowercase())];
            if matched != 0 {
                let boundary = if position == 0 {
                    START_BONUS
                } else if is_word_start_ascii(previous, byte) {
                    WORD_BONUS
                } else {
                    0
                };
                let mut mask = matched;
                while mask != 0 {
                    let bit = 63 - mask.leading_zeros() as usize;
                    mask &= !(1u64 << bit);
                    let k = bit + 1;

                    let mut prior = self.best[k - 1];
                    // `run[k - 1]` is only valid if the previous candidate
                    // character matched query position `k - 2`; otherwise the
                    // two matches are not consecutive.
                    if bit > 0 && (prev_mask & (1u64 << (bit - 1))) != 0 {
                        let previous_run = self.run[k - 1];
                        if previous_run != NEG {
                            prior = prior.max(previous_run + CONSECUTIVE_BONUS);
                        }
                    }
                    if prior == NEG {
                        self.run[k] = NEG;
                    } else {
                        let new_run = prior + BASE + boundary;
                        self.run[k] = new_run;
                        if new_run > self.best[k] {
                            self.best[k] = new_run;
                        }
                    }
                }
            }
            prev_mask = matched;
            previous = byte;
        }

        let mut score = self.best[m];
        if score == NEG {
            return None;
        }
        if query_index == m {
            score += PREFIX_BONUS;
            if bytes.len() == m {
                score += EXACT_BONUS;
            }
        }
        Some(score)
    }

    /// General path supporting non-ASCII case folding.
    fn score_general(&mut self, candidate: &str) -> Option<i64> {
        let m = self.query.len();
        self.best.fill(NEG);
        self.run.fill(NEG);
        self.best[0] = 0;

        let mut query_index = 0usize;
        let mut candidate_len = 0usize;
        let mut prefix = true;
        let mut previous: Option<char> = None;

        for (position, ch) in candidate.chars().enumerate() {
            candidate_len += 1;
            if prefix && query_index < m {
                if chars_equal(self.query[query_index], ch) {
                    query_index += 1;
                } else {
                    prefix = false;
                }
            }

            let boundary = if position == 0 {
                START_BONUS
            } else if is_word_start(previous, ch) {
                WORD_BONUS
            } else {
                0
            };

            // Descending order keeps `run[k - 1]` and `best[k - 1]` from the
            // previous candidate position while writing `run[k]`.
            for k in (1..=m).rev() {
                let q = self.query[k - 1];
                let mut new_run = NEG;
                if chars_equal(q, ch) {
                    let previous_best = self.best[k - 1];
                    let previous_run = self.run[k - 1];
                    let mut prior = previous_best;
                    if previous_run != NEG {
                        prior = prior.max(previous_run + CONSECUTIVE_BONUS);
                    }
                    if prior != NEG {
                        new_run = prior + BASE + boundary;
                    }
                }
                self.run[k] = new_run;
                if new_run > self.best[k] {
                    self.best[k] = new_run;
                }
            }
            previous = Some(ch);
        }

        let mut score = self.best[m];
        if score == NEG {
            return None;
        }

        let matched_prefix = query_index == m;
        if matched_prefix {
            score += PREFIX_BONUS;
            if candidate_len == m {
                score += EXACT_BONUS;
            }
        }
        Some(score)
    }

    /// Fill `out` with the character positions matched by a simple greedy
    /// left-to-right pass. Used only for highlighting visible rows.
    ///
    /// Returns `false` when the query is not a subsequence. Character indices
    /// (not byte offsets) are produced in ascending order.
    pub fn match_indices(&self, candidate: &str, out: &mut Vec<usize>) -> bool {
        out.clear();
        let m = self.query.len();
        if m == 0 {
            return true;
        }
        let mut next_query = 0usize;
        for (position, ch) in candidate.chars().enumerate() {
            if next_query < m && chars_equal(self.query[next_query], ch) {
                out.push(position);
                next_query += 1;
                if next_query == m {
                    return true;
                }
            }
        }
        out.clear();
        false
    }
}

/// Case-insensitive character comparison without allocating lowercased
/// strings. ASCII takes the fast path.
#[inline]
fn chars_equal(a: char, b: char) -> bool {
    if a.is_ascii() && b.is_ascii() {
        a.eq_ignore_ascii_case(&b)
    } else {
        a == b || a.to_lowercase().eq(b.to_lowercase())
    }
}

/// Return the lowercase ASCII byte of a non-ASCII character whose lowercase
/// form is a single ASCII character, such as U+212A KELVIN SIGN -> `k`.
#[inline]
fn ascii_lowercase_of_char(ch: char) -> Option<u8> {
    let mut lower = ch.to_lowercase();
    let first = lower.next()?;
    if first.is_ascii() && lower.next().is_none() {
        Some(first.to_ascii_lowercase() as u8)
    } else {
        None
    }
}

/// Whether `current` begins a new word after `previous`.
///
/// Word starts are: the first character, an alphanumeric character following a
/// separator, or a lowercase-to-uppercase camelCase transition.
#[inline]
fn is_word_start(previous: Option<char>, current: char) -> bool {
    let Some(prev) = previous else {
        return true;
    };
    (prev.is_lowercase() && current.is_uppercase())
        || (!prev.is_alphanumeric() && current.is_alphanumeric())
}

/// ASCII-only version of [`is_word_start`] used by the fast path.
#[inline]
fn is_word_start_ascii(prev: u8, current: u8) -> bool {
    (prev.is_ascii_lowercase() && current.is_ascii_uppercase())
        || (!prev.is_ascii_alphanumeric() && current.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score(query: &str, candidate: &str) -> Option<i64> {
        let mut matcher = FuzzyMatcher::new();
        matcher.set_query(query);
        matcher.score(candidate)
    }

    #[test]
    fn fast_ascii_path_matches_general_scorer() {
        let queries = [
            "app",
            "app1234",
            "tool",
            "Tool",
            "a",
            "aa",
            "o",
            "t",
            "fire",
            "ff",
            "devcon",
            "launcher 099",
        ];
        let candidates = [
            "Application 01234 Viewer",
            "Application 00000 Launcher",
            "System Tool 00001",
            "Developer Console 00003",
            "Firefox",
            "Fast Internet Radio Engine",
            "xfxixrxex",
            "tool",
            "Tool",
            "xxToyyoooll",
            "aaaa",
            "",
        ];
        for query in queries {
            let mut fast = FuzzyMatcher::new();
            fast.set_query(query);
            let mut general = FuzzyMatcher::new();
            general.set_query(query);
            // A sequence of candidates also checks that no stale run/best
            // state leaks between calls to the fast path.
            for candidate in candidates {
                assert_eq!(
                    fast.score_ascii(candidate.as_bytes()),
                    general.score_general(candidate),
                    "query {query:?}, candidate {candidate:?}"
                );
            }
        }
    }

    #[test]
    fn empty_query_matches_everything() {
        assert_eq!(score("", "Firefox"), Some(0));
        assert_eq!(score("", ""), Some(0));
    }

    #[test]
    fn case_insensitive_subsequence() {
        assert!(score("fire", "Firefox").is_some());
        assert!(score("FFOX", "Firefox").is_some());
        assert_eq!(score("xyz", "Firefox"), None);
        assert_eq!(score("ffz", "Firefox"), None);
        // Two non-adjacent f's match, while a non-existent z does not.
        assert!(score("ffo", "Firefox").is_some());
    }

    #[test]
    fn exact_beats_prefix_beats_scattered() {
        let exact = score("fire", "Fire").unwrap();
        let prefix = score("fire", "Firefox").unwrap();
        let word_starts = score("fire", "Fast Internet Radio Engine").unwrap();
        let scattered = score("fire", "xfxixrxex").unwrap();
        assert!(exact > prefix, "{exact} > {prefix}");
        assert!(prefix > word_starts, "{prefix} > {word_starts}");
        assert!(word_starts > scattered, "{word_starts} > {scattered}");
    }

    #[test]
    fn prefix_beats_consecutive_later_match() {
        let prefix = score("ab", "abzzz").unwrap();
        let inside = score("ab", "zzab").unwrap();
        assert!(prefix > inside);
    }

    #[test]
    fn consecutive_beats_scattered() {
        let consecutive = score("ab", "zzabzz").unwrap();
        let scattered = score("ab", "zazbz").unwrap();
        assert!(consecutive > scattered);
    }

    #[test]
    fn word_starts_beat_plain_scattered() {
        let word_start = score("fm", "file-manager").unwrap();
        let scattered = score("fm", "xformxx").unwrap();
        assert!(word_start > scattered);
    }

    #[test]
    fn camel_case_boundary_is_a_word_start() {
        assert!(is_word_start(Some('e'), 'M'));
        assert!(!is_word_start(Some('e'), 'm'));
        assert!(is_word_start(Some('-'), 'm'));
        assert!(!is_word_start(Some(' '), '-'));
    }

    #[test]
    fn unicode_query_and_candidate() {
        assert!(score("ñ", "Ñandú").is_some());
        assert!(score("café", "Café Central").is_some());
        // Three CJK characters match three query characters.
        assert!(score("文件管", "文件管理器").is_some());
    }

    #[test]
    fn match_indices_are_character_positions() {
        let mut matcher = FuzzyMatcher::new();
        matcher.set_query("ff");
        let mut out = Vec::new();
        assert!(matcher.match_indices("Firefox", &mut out));
        assert_eq!(out, vec![0, 4]);

        matcher.set_query("é");
        assert!(matcher.match_indices("Café", &mut out));
        assert_eq!(out, vec![3]);

        matcher.set_query("zzz");
        assert!(!matcher.match_indices("Firefox", &mut out));
        assert!(out.is_empty());
    }

    #[test]
    fn query_equality_helper() {
        let mut matcher = FuzzyMatcher::new();
        matcher.set_query("fire");
        assert!(matcher.query_eq("fire"));
        assert!(!matcher.query_eq("fire "));
        assert!(!matcher.query_eq("fir"));
        matcher.set_query("");
        assert!(matcher.query_eq(""));
        assert!(!matcher.query_eq("x"));
    }

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.0;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        }

        fn below(&mut self, n: usize) -> usize {
            if n == 0 {
                0
            } else {
                (self.next() as usize) % n
            }
        }

        fn pick<T: Copy>(&mut self, items: &[T]) -> T {
            items[self.below(items.len())]
        }
    }

    /// Independent reference: case-insensitive subsequence check.
    fn reference_subsequence(query: &str, candidate: &str) -> bool {
        let mut wanted = query.chars();
        let Some(mut next) = wanted.next() else {
            return true;
        };
        for ch in candidate.chars() {
            if next.to_lowercase().eq(ch.to_lowercase()) {
                match wanted.next() {
                    Some(following) => next = following,
                    None => return true,
                }
            }
        }
        false
    }

    fn assert_match_indices(
        matcher: &mut FuzzyMatcher,
        query: &str,
        candidate: &str,
        matched: bool,
    ) {
        let mut indices = Vec::new();
        assert_eq!(matcher.match_indices(candidate, &mut indices), matched);
        if !matched {
            assert!(indices.is_empty());
            return;
        }
        let query_chars: Vec<char> = query.chars().collect();
        let candidate_chars: Vec<char> = candidate.chars().collect();
        assert_eq!(indices.len(), query_chars.len());
        for window in indices.windows(2) {
            assert!(
                window[0] < window[1],
                "indices must be ascending: {indices:?}"
            );
        }
        for (q, &position) in query_chars.iter().zip(&indices) {
            let c = candidate_chars[position];
            assert!(
                q.to_lowercase().eq(c.to_lowercase()),
                "query {query:?} char {q:?} != candidate {candidate:?} char {c:?} at {position}"
            );
        }
    }

    #[test]
    fn randomized_ascii_fast_path_matches_general_and_reference() {
        let mut rng = Rng(0x1234_5678_9ABC_DEF0);
        let alphabet = b"abABcC01 -_./";
        let mut reused = FuzzyMatcher::new();
        for case in 0..2_000 {
            let query: String = (0..rng.below(12))
                .map(|_| rng.pick(alphabet) as char)
                .collect();
            let candidate: String = (0..rng.below(48))
                .map(|_| rng.pick(alphabet) as char)
                .collect();

            let mut fast = FuzzyMatcher::new();
            fast.set_query(&query);
            let mut general = FuzzyMatcher::new();
            general.set_query(&query);

            let fast_score = fast.score_ascii(candidate.as_bytes());
            let general_score = general.score_general(&candidate);
            let expected_score = if query.is_empty() {
                Some(0)
            } else {
                assert_eq!(
                    fast_score, general_score,
                    "case {case}: query {query:?}, candidate {candidate:?}"
                );
                general_score
            };
            assert_eq!(
                fast_score.is_some(),
                reference_subsequence(&query, &candidate),
                "case {case}: query {query:?}, candidate {candidate:?}"
            );

            reused.set_query(&query);
            let first = reused.score(&candidate);
            let second = reused.score(&candidate);
            assert_eq!(first, expected_score, "case {case}: reused matcher");
            assert_eq!(second, expected_score, "case {case}: stale state leaked");
            assert_match_indices(&mut reused, &query, &candidate, first.is_some());
        }
    }

    #[test]
    fn randomized_ascii_queries_with_unicode_candidates_match_general() {
        let mut rng = Rng(0x1357_9BDF_2468_ACE0);
        let query_alphabet = b"abABkK01 -_";
        let candidate_alphabet = [
            'a', 'A', 'b', 'B', 'k', 'K', '0', '1', ' ', '-', '_', 'á', 'Á', 'ó', 'Ó', 'ñ', 'Ñ',
            '—', '中', '文', '😀', 'K', 'Å',
        ];
        let mut matcher = FuzzyMatcher::new();
        for case in 0..2_000 {
            let query: String = (0..rng.below(10))
                .map(|_| rng.pick(query_alphabet) as char)
                .collect();
            let candidate: String = (0..1 + rng.below(32))
                .map(|_| rng.pick(&candidate_alphabet))
                .collect();
            let mut general = FuzzyMatcher::new();
            general.set_query(&query);
            matcher.set_query(&query);
            let expected = if query.is_empty() {
                Some(0)
            } else {
                general.score_general(&candidate)
            };
            let actual = matcher.score(&candidate);
            assert_eq!(
                actual, expected,
                "case {case}: query {query:?}, candidate {candidate:?}"
            );
            assert_eq!(actual.is_some(), reference_subsequence(&query, &candidate));
            assert_eq!(matcher.score(&candidate), actual);
        }
    }

    #[test]
    fn randomized_long_ascii_queries_use_general_path_safely() {
        let mut rng = Rng(0x0FED_CBA9_8765_4321);
        let alphabet = b"abcdABCD0123 -_";
        let mut matcher = FuzzyMatcher::new();
        for case in 0..400 {
            let query: String = (0..60 + rng.below(30))
                .map(|_| rng.pick(alphabet) as char)
                .collect();
            let candidate: String = (0..rng.below(120))
                .map(|_| rng.pick(alphabet) as char)
                .collect();
            matcher.set_query(&query);
            let score = matcher.score(&candidate);
            assert_eq!(
                score.is_some(),
                reference_subsequence(&query, &candidate),
                "case {case}: query {query:?}, candidate {candidate:?}"
            );
            assert_eq!(score, matcher.score(&candidate));
            assert_match_indices(&mut matcher, &query, &candidate, score.is_some());
            assert!(matcher.query_len() == query.chars().count());
            assert!(matcher.query_eq(&query));
        }
    }

    #[test]
    fn randomized_unicode_scores_and_highlights_agree() {
        let mut rng = Rng(0xDEAD_BEEF_CAFE_BABE);
        let alphabet = [
            'a', 'A', 'b', 'B', 'c', 'C', 'ñ', 'Ñ', 'é', 'É', '中', '文', '😀', '-', ' ', '_', '/',
            '1', '9', 'ß', 'ẞ', 'İ', 'ı',
        ];
        let mut reused = FuzzyMatcher::new();
        for case in 0..1_500 {
            let query: String = (0..rng.below(8)).map(|_| rng.pick(&alphabet)).collect();
            let candidate: String = (0..rng.below(22)).map(|_| rng.pick(&alphabet)).collect();
            let expected = reference_subsequence(&query, &candidate);

            let mut fresh = FuzzyMatcher::new();
            fresh.set_query(&query);
            let fresh_score = fresh.score(&candidate);
            reused.set_query(&query);
            let first = reused.score(&candidate);
            let second = reused.score(&candidate);
            assert_eq!(
                fresh_score, first,
                "case {case}: query {query:?}, candidate {candidate:?}"
            );
            assert_eq!(first, second, "case {case}: repeated score changed");
            assert_eq!(
                first.is_some(),
                expected,
                "case {case}: query {query:?}, candidate {candidate:?}"
            );
            assert_match_indices(&mut reused, &query, &candidate, first.is_some());
        }
    }
}
