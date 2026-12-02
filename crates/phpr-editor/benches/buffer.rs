//! Benchmarks on a ~50 MB document.
//!
//! Run with `cargo bench -p phpr-editor`. The goal is to show that load, random edits, line
//! lookup and undo stay fast on very large files.

#![allow(
    missing_docs,
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "benchmark harness; failures should abort the run"
)]

use std::hint::black_box;

use criterion::{Criterion, criterion_group, criterion_main};
use phpr_editor::{Buffer, Document, Position, Selections};

const TARGET_BYTES: usize = 50 * 1024 * 1024;

fn generate_php() -> String {
    let mut text = String::with_capacity(TARGET_BYTES + 128);
    text.push_str("<?php\n");
    let mut i = 0_usize;
    while text.len() < TARGET_BYTES {
        text.push_str("function f");
        text.push_str(&i.to_string());
        text.push_str("(int $a, string $b = \"ä😀\"): int { return $a + 1; } // line\n");
        i += 1;
    }
    text
}

fn bench_buffer(c: &mut Criterion) {
    let text = generate_php();
    let mut group = c.benchmark_group("buffer_50mb");
    group.sample_size(10);

    group.bench_function("load", |b| b.iter(|| Buffer::from_text(black_box(&text))));

    let buffer = Buffer::from_text(&text);
    let middle = buffer.len_chars() / 2;
    let line = buffer.len_lines() / 2;

    group.bench_function("line_lookup", |b| {
        b.iter(|| buffer.line_range(black_box(line)).unwrap());
    });
    group.bench_function("offset_to_position", |b| {
        b.iter(|| buffer.offset_to_position(black_box(middle)).unwrap());
    });
    group.bench_function("position_to_offset", |b| {
        b.iter(|| {
            buffer
                .position_to_offset(black_box(Position::new(line, 10)))
                .unwrap()
        });
    });

    let mut edit_buffer = buffer.clone();
    group.bench_function("insert_remove_middle", |b| {
        b.iter(|| {
            edit_buffer.insert(black_box(middle), "x").unwrap();
            edit_buffer.remove(middle..middle + 1).unwrap();
        });
    });
    group.finish();
}

fn bench_document(c: &mut Criterion) {
    let text = generate_php();
    let mut group = c.benchmark_group("document_50mb");
    group.sample_size(10);

    let mut doc = Document::from_text(&text);
    let middle = doc.buffer().len_chars() / 2;
    doc.set_selections(Selections::caret(middle));

    group.bench_function("type_char_and_undo", |b| {
        b.iter(|| {
            doc.insert_text("x").unwrap();
            doc.undo().unwrap();
        });
    });

    // 100 carets spread over the file, typing one char at all of them.
    let step = doc.buffer().len_chars() / 100;
    let carets: Vec<usize> = (0..100).map(|i| i * step).collect();
    doc.set_selections(Selections::carets(carets));
    group.bench_function("type_char_100_carets_and_undo", |b| {
        b.iter(|| {
            doc.insert_text("x").unwrap();
            doc.undo().unwrap();
        });
    });
    group.finish();
}

criterion_group!(benches, bench_buffer, bench_document);
criterion_main!(benches);
