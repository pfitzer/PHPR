//! Benchmark of the file name matcher on 100,000 files.
//!
//! Run with `cargo bench -p phpr-project`. Go to File has to answer while the user types, so one
//! query over a large project must stay far below a frame.

#![allow(
    missing_docs,
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "benchmark harness; failures should abort the run"
)]

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use phpr_project::Pattern;

const FILES: usize = 100_000;

/// Realistic project paths: nested directories and camel case class names.
fn generate() -> Vec<(String, String)> {
    let words = [
        "User",
        "Order",
        "Invoice",
        "Controller",
        "Service",
        "Repository",
        "Factory",
        "Test",
        "Handler",
        "Request",
        "Response",
        "Provider",
        "Middleware",
        "Command",
        "Event",
    ];
    let dirs = [
        "app",
        "src",
        "tests",
        "vendor/acme/lib",
        "resources/views",
        "database/migrations",
    ];
    (0..FILES)
        .map(|i| {
            let name = format!(
                "{}{}{}{}.php",
                words[i % words.len()],
                words[(i / 7) % words.len()],
                words[(i / 53) % words.len()],
                i
            );
            let directory = format!("{}/module{}/sub{}", dirs[i % dirs.len()], i % 50, i % 7);
            (directory, name)
        })
        .collect()
}

fn bench_matcher(c: &mut Criterion) {
    let files = generate();
    for query in ["usrctl", "OrdSvc", "test12", "app/module3/inv", "zzzz"] {
        let pattern = Pattern::parse(query);
        c.bench_function(&format!("match 100k files: {query}"), |b| {
            b.iter(|| {
                let mut hits = 0usize;
                for (directory, name) in &files {
                    if pattern
                        .matches(black_box(directory), black_box(name))
                        .is_some()
                    {
                        hits += 1;
                    }
                }
                hits
            });
        });
    }
}

criterion_group!(benches, bench_matcher);
criterion_main!(benches);
