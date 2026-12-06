//! Parse, incremental edit and highlight query benchmarks on 1, 10 and 50 MB PHP files.
//!
//! Run with `cargo bench -p phpr-syntax`.

#![allow(
    missing_docs,
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "benchmark harness; failures should abort the run"
)]

use std::hint::black_box;

use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use phpr_syntax::{Language, Syntax, TextEdit};

const MB: usize = 1024 * 1024;

/// Generates valid, realistic-looking PHP of about `bytes` bytes.
fn generate_php(bytes: usize) -> String {
    let mut text = String::with_capacity(bytes + 1024);
    text.push_str("<?php\nnamespace App\\Generated;\n\n");
    let mut i = 0_usize;
    while text.len() < bytes {
        text.push_str(&format!(
            "/**\n * Service number {i}.\n * @param int $a\n */\nfinal class Service{i} extends Base\n{{\n    private const LIMIT = {i};\n    private array $items = [];\n\n    public function handle(int $a, string $b = \"x{i}\"): int\n    {{\n        // compute\n        $total = $a + self::LIMIT * {i};\n        foreach ($this->items as $key => $value) {{\n            $total += strlen($b) + $key;\n        }}\n        return $total;\n    }}\n}}\n\n"
        ));
        i += 1;
    }
    text
}

fn bench_size(c: &mut Criterion, megabytes: usize) {
    let text = generate_php(megabytes * MB);
    let len = text.len();
    let middle = text[..len / 2].rfind('\n').unwrap() + 1;
    let mut group = c.benchmark_group(format!("syntax_{megabytes}mb"));
    group.sample_size(10);

    group.bench_function("parse_full", |b| {
        b.iter_batched(
            || Syntax::new(Language::Php).unwrap(),
            |mut syntax| {
                syntax.set_text(black_box(text.clone())).unwrap();
                syntax
            },
            BatchSize::PerIteration,
        );
    });

    let mut syntax = Syntax::new(Language::Php).unwrap();
    syntax.set_text(text.clone()).unwrap();

    // Type one char in the middle of the file and delete it again (two incremental reparses).
    group.bench_function("edit_insert_delete_char", |b| {
        b.iter(|| {
            syntax
                .edit(&TextEdit {
                    start: middle,
                    end: middle,
                    new_text: "x".to_owned(),
                })
                .unwrap();
            syntax
                .edit(&TextEdit {
                    start: middle,
                    end: middle + 1,
                    new_text: String::new(),
                })
                .unwrap();
        });
    });

    // Highlights of roughly 60 visible lines (about 2.5 KB) in the middle of the file.
    let window_end = (middle + 2500).min(len);
    let window_end = (middle..=window_end)
        .rev()
        .find(|&i| text.is_char_boundary(i))
        .unwrap();
    group.bench_function("highlights_60_lines", |b| {
        b.iter(|| syntax.highlights(black_box(middle..window_end)).unwrap());
    });
    group.finish();
}

fn benches(c: &mut Criterion) {
    for megabytes in [1, 10, 50] {
        bench_size(c, megabytes);
    }
}

criterion_group!(syntax_benches, benches);
criterion_main!(syntax_benches);
