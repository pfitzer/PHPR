//! Prototype of an own PHP symbol index on tree-sitter (ticket #45): declarations, `use` imports,
//! go to declaration by name resolution and class name completion. Throwaway code.
//!
//! Usage: `php-intelligence-own <corpus root> <questions.json>`

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use tree_sitter::{Node, Parser};

#[derive(Default, Clone)]
struct FileInfo {
    namespace: String,
    imports: HashMap<String, String>,
    declarations: Vec<(String, usize)>,
}

fn collect_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "php") {
            out.push(path);
        }
    }
}

fn text<'a>(node: Node<'_>, source: &'a str) -> &'a str {
    &source[node.byte_range()]
}

fn analyze(source: &str, parser: &mut Parser) -> FileInfo {
    let mut info = FileInfo::default();
    let Some(tree) = parser.parse(source, None) else { return info };
    let root = tree.root_node();
    let mut cursor = root.walk();
    for node in root.children(&mut cursor) {
        match node.kind() {
            "namespace_definition" => {
                if let Some(name) = node.child_by_field_name("name") {
                    info.namespace = text(name, source).to_owned();
                }
                // Braced namespaces keep their declarations in the body.
                if let Some(body) = node.child_by_field_name("body") {
                    declarations(body, source, &info.namespace.clone(), &mut info.declarations);
                }
            }
            "namespace_use_declaration" => {
                let mut inner = node.walk();
                for clause in node.children(&mut inner) {
                    if clause.kind() != "namespace_use_clause" {
                        continue;
                    }
                    let mut name = None;
                    let mut alias = None;
                    let mut parts = clause.walk();
                    for child in clause.children(&mut parts) {
                        match child.kind() {
                            "qualified_name" | "name" => name = Some(text(child, source).trim_start_matches('\\')),
                            "namespace_aliasing_clause" => {
                                let mut a = child.walk();
                                alias = child.children(&mut a).find(|c| c.kind() == "name").map(|c| text(c, source));
                            }
                            _ => {}
                        }
                    }
                    if let Some(name) = name {
                        let short = alias.unwrap_or_else(|| name.rsplit('\\').next().unwrap_or(name));
                        info.imports.insert(short.to_owned(), name.to_owned());
                    }
                }
            }
            _ => declarations(node, source, &info.namespace.clone(), &mut info.declarations),
        }
    }
    info
}

fn declarations(node: Node<'_>, source: &str, namespace: &str, out: &mut Vec<(String, usize)>) {
    if matches!(
        node.kind(),
        "class_declaration" | "interface_declaration" | "trait_declaration" | "enum_declaration"
    ) && let Some(name) = node.child_by_field_name("name")
    {
        let fqcn = if namespace.is_empty() {
            text(name, source).to_owned()
        } else {
            format!("{namespace}\\{}", text(name, source))
        };
        out.push((fqcn, name.start_position().row));
    }
}

fn parse_all(files: &[PathBuf], threads: usize) -> Vec<(PathBuf, FileInfo)> {
    let chunk = files.len().div_ceil(threads);
    std::thread::scope(|scope| {
        let handles: Vec<_> = files
            .chunks(chunk.max(1))
            .map(|part| {
                scope.spawn(move || {
                    let mut parser = Parser::new();
                    let language = tree_sitter::Language::from(tree_sitter_php::LANGUAGE_PHP);
                    parser.set_language(&language).expect("grammar");
                    part.iter()
                        .map(|path| {
                            let source = std::fs::read_to_string(path).unwrap_or_default();
                            (path.clone(), analyze(&source, &mut parser))
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().expect("thread")).collect()
    })
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let root = PathBuf::from(&args[1]);
    let questions: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&args[2]).expect("questions")).expect("json");
    let mut files = Vec::new();
    let walk = Instant::now();
    collect_files(&root, &mut files);
    let walk_ms = walk.elapsed().as_secs_f64() * 1000.0;
    let bytes: u64 = files.iter().filter_map(|f| std::fs::metadata(f).ok()).map(|m| m.len()).sum();

    let single = Instant::now();
    let _ = parse_all(&files, 1);
    let single_ms = single.elapsed().as_secs_f64() * 1000.0;
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let multi = Instant::now();
    let infos = parse_all(&files, threads);
    let multi_ms = multi.elapsed().as_secs_f64() * 1000.0;

    // The index.
    let mut by_fqcn: HashMap<String, (PathBuf, usize)> = HashMap::new();
    let mut by_short: HashMap<String, Vec<String>> = HashMap::new();
    let mut by_path: HashMap<PathBuf, FileInfo> = HashMap::new();
    for (path, info) in infos {
        for (fqcn, line) in &info.declarations {
            by_fqcn.insert(fqcn.clone(), (path.clone(), *line));
            let short = fqcn.rsplit('\\').next().unwrap_or(fqcn).to_owned();
            by_short.entry(short).or_default().push(fqcn.clone());
        }
        by_path.insert(path, info);
    }

    // The prototype resolves class names only; member resolution needs a type model that the spike
    // does not have (see the ADR).
    let list: Vec<serde_json::Value> = questions["questions"]
        .as_array()
        .expect("questions")
        .iter()
        .filter(|q| matches!(q["kind"].as_str(), Some("imported" | "namespace")))
        .cloned()
        .collect();
    let mut correct = 0;
    let mut latencies = Vec::new();
    let (mut top20, mut asked) = (0, 0);
    for question in &list {
        let file = root.join(question["file"].as_str().expect("file"));
        let name = question["name"].as_str().expect("name");
        let expected = root.join(question["expected"].as_str().expect("expected"));
        let started = Instant::now();
        let info = by_path.get(&file);
        let resolved = info.and_then(|info| {
            let fqcn = info
                .imports
                .get(name)
                .cloned()
                .unwrap_or_else(|| format!("{}\\{name}", info.namespace));
            by_fqcn.get(&fqcn).map(|(path, _)| path.clone())
        });
        latencies.push(started.elapsed().as_secs_f64() * 1000.0);
        if resolved.as_deref().map(|p| p.to_string_lossy().to_lowercase().replace('\\', "/"))
            == Some(expected.to_string_lossy().to_lowercase().replace('\\', "/"))
        {
            correct += 1;
        }
        // Completion: three characters, ranked imported, same namespace, then shorter names.
        if asked < 60 {
            asked += 1;
            let prefix = name[..3.min(name.len())].to_lowercase();
            if let Some(info) = info {
                let mut candidates: Vec<(u8, usize, &String)> = Vec::new();
                for (short, fqcns) in &by_short {
                    if short.to_lowercase().starts_with(&prefix) {
                        for fqcn in fqcns {
                            let rank = if info.imports.values().any(|v| v == fqcn) {
                                0
                            } else if fqcn.rsplit_once('\\').is_some_and(|(ns, _)| ns == info.namespace) {
                                1
                            } else {
                                2
                            };
                            candidates.push((rank, short.len(), fqcn));
                        }
                    }
                }
                candidates.sort();
                if candidates.iter().take(20).any(|(_, _, f)| f.rsplit('\\').next() == Some(name)) {
                    top20 += 1;
                }
            }
        }
    }
    latencies.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
    let result = serde_json::json!({
        "label": "own tree-sitter prototype",
        "files": files.len(),
        "megabytes": bytes as f64 / 1e6,
        "walk_ms": walk_ms,
        "parse_and_extract_single_thread_ms": single_ms,
        "parse_and_extract_threads": threads,
        "parse_and_extract_multi_thread_ms": multi_ms,
        "declarations": by_fqcn.len(),
        "definition": {"correct": correct, "total": list.len(), "latency_ms_p50": latencies[latencies.len() / 2], "latency_ms_max": latencies[latencies.len() - 1]},
        "completion": {"queries": asked, "in_top_20": top20},
    });
    println!("{}", serde_json::to_string_pretty(&result).expect("json"));
}
