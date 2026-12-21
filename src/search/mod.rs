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
}
