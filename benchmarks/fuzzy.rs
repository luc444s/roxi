//! Dependency-free benchmark for the fuzzy search engine.
//!
//! Run with: `cargo bench --bench fuzzy`
//!
//! It indexes 10,000 synthetic application-like names and reports the mean
//! time of a full query pass (score every item, filter and sort results).

use std::hint::black_box;
use std::time::Instant;

use roxi::search::SearchEngine;

fn main() {
    let items: Vec<String> = (0..10_000)
        .map(|index| match index % 5 {
            0 => format!("Application {index:05} Viewer"),
            1 => format!("System Tool {index:05}"),
            2 => format!("Network Utility {index:05}"),
            3 => format!("Developer Console {index:05}"),
            _ => format!("Application Launcher {index:05}"),
        })
        .collect();

    let queries = ["app1234", "tool", "devcon", "launcher 099", "zzzz"];
    let iterations = 300u32;

    println!("Roxi fuzzy search benchmark");
    println!("items: {}", items.len());
    println!("iterations per query: {iterations}");
    println!();
    println!("{:<16} {:>12} {:>10}", "query", "mean (us)", "matches");

    for query in queries {
        let mut engine = SearchEngine::new();
        engine.set_query(query);
        // Warm up allocations and caches.
        let warm = engine.search(&items, |matcher, item| matcher.score(item));
        let matches = warm.len();
        black_box(warm.len());

        let start = Instant::now();
        for _ in 0..iterations {
            engine.set_query(query);
            let ranked = engine.search(&items, |matcher, item| matcher.score(item));
            black_box(ranked.len());
        }
        let elapsed = start.elapsed();
        let mean_us = elapsed.as_secs_f64() * 1_000_000.0 / f64::from(iterations);
        println!("{query:<16} {mean_us:>12.1} {matches:>10}");
    }
}
