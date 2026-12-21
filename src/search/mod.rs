//! Search engine: query state, scoring adapter and deterministic ordering.

pub mod fuzzy;

use fuzzy::FuzzyMatcher;

/// One ranked result. `index` always refers to the original item order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ranked {
    pub index: usize,
    pub score: i64,
}

/// Reusable search state shared by all launcher modes.
///
/// The ranked vector and the matcher buffers grow to their high-water mark and
/// are then reused for every keystroke.
#[derive(Debug, Default)]
pub struct SearchEngine {
    matcher: FuzzyMatcher,
    ranked: Vec<Ranked>,
}

impl SearchEngine {
    pub fn new() -> Self {
        Self::default()
    }

    /// Replace the query. The caller drives re-scoring through [`Self::search`].
    pub fn set_query(&mut self, query: &str) {
        self.matcher.set_query(query);
    }

    /// Whether the stored query equals `query`.
    pub fn query_eq(&self, query: &str) -> bool {
        self.matcher.query_eq(query)
    }

    /// Shared matcher for highlighting visible rows.
    pub fn matcher(&self) -> &FuzzyMatcher {
        &self.matcher
    }

    /// Results of the most recent [`Self::search`] call.
    pub fn ranked(&self) -> &[Ranked] {
        &self.ranked
    }

    /// Score every item and sort by descending score, then original index.
    ///
    /// Tie-breaking by `index` makes the order fully deterministic and keeps
    /// the caller's source ordering (for example XDG precedence) intact when
    /// scores are equal. `scorer` decides which fields an item exposes.
    pub fn search<T, F>(&mut self, items: &[T], mut scorer: F) -> &[Ranked]
    where
        F: FnMut(&mut FuzzyMatcher, &T) -> Option<i64>,
    {
        self.search_indexed(items.len(), |matcher, index| scorer(matcher, &items[index]))
    }

    /// Index-based variant of [`Self::search`], used by modes whose score
    /// function needs access to the item's original index.
    pub fn search_indexed<F>(&mut self, len: usize, mut scorer: F) -> &[Ranked]
    where
        F: FnMut(&mut FuzzyMatcher, usize) -> Option<i64>,
    {
        self.ranked.clear();
        if self.ranked.capacity() < len {
            self.ranked.reserve(len - self.ranked.capacity());
        }
        for index in 0..len {
            if let Some(score) = scorer(&mut self.matcher, index) {
                self.ranked.push(Ranked { index, score });
            }
        }
        self.ranked
            .sort_unstable_by(|a, b| b.score.cmp(&a.score).then_with(|| a.index.cmp(&b.index)));
        &self.ranked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_by_score_then_original_index() {
        let items = ["Firefox ESR", "Firefox", "Firewall", "Firefox ESR"];
        let mut engine = SearchEngine::new();
        engine.set_query("firefox");
        engine.search(&items, |matcher, item| matcher.score(item));

        let ranked = engine.ranked();
        assert_eq!(
            ranked[0],
            Ranked {
                index: 1,
                score: ranked[0].score
            }
        );
        // Equal scores keep original order: index 0 before index 3.
        let esr = ranked.iter().find(|r| r.index == 0).unwrap().score;
        let duplicate = ranked.iter().find(|r| r.index == 3).unwrap().score;
        assert_eq!(esr, duplicate);
        assert!(
            ranked.iter().position(|r| r.index == 0) < ranked.iter().position(|r| r.index == 3)
        );
    }

    #[test]
    fn empty_query_keeps_everything_in_source_order() {
        let items = ["b", "a", "c"];
        let mut engine = SearchEngine::new();
        engine.set_query("");
        engine.search(&items, |matcher, item| matcher.score(item));
        let indices: Vec<usize> = engine.ranked().iter().map(|r| r.index).collect();
        assert_eq!(indices, vec![0, 1, 2]);
    }

    #[test]
    fn reuses_ranked_allocation_between_searches() {
        let items: Vec<String> = (0..100).map(|i| format!("item-{i}")).collect();
        let mut engine = SearchEngine::new();
        engine.set_query("item");
        engine.search(&items, |m, item| m.score(item));
        let capacity = engine.ranked.capacity();
        engine.set_query("it");
        engine.search(&items, |m, item| m.score(item));
        assert_eq!(engine.ranked.capacity(), capacity);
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

    #[test]
    fn randomized_search_matches_reference_ranking() {
        let mut rng = Rng(0xA5A5_5A5A_1234_9876);
        let alphabet = ['a', 'b', 'C', 'd', '-', 'ñ', 'é'];
        let items: Vec<String> = (0..160)
            .map(|_| (0..rng.below(10)).map(|_| rng.pick(&alphabet)).collect())
            .collect();

        let mut engine = SearchEngine::new();
        for case in 0..250 {
            let query: String = (0..rng.below(5)).map(|_| rng.pick(&alphabet)).collect();
            engine.set_query(&query);
            let ranked = engine
                .search(&items, |matcher, item| matcher.score(item))
                .to_vec();

            let mut reference_matcher = FuzzyMatcher::new();
            reference_matcher.set_query(&query);
            let mut expected: Vec<Ranked> = items
                .iter()
                .enumerate()
                .filter_map(|(index, item)| {
                    reference_matcher
                        .score(item)
                        .map(|score| Ranked { index, score })
                })
                .collect();
            expected
                .sort_unstable_by(|a, b| b.score.cmp(&a.score).then_with(|| a.index.cmp(&b.index)));

            assert_eq!(ranked, expected, "case {case}: query {query:?}");
            for pair in ranked.windows(2) {
                assert!(
                    pair[0].score > pair[1].score
                        || (pair[0].score == pair[1].score && pair[0].index < pair[1].index),
                    "case {case}: unstable order {pair:?}"
                );
            }
            let repeated = engine
                .search(&items, |matcher, item| matcher.score(item))
                .to_vec();
            assert_eq!(repeated, ranked, "case {case}: repeated search changed");
        }
    }
}
