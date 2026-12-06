"""Measures language servers for JavaScript/TypeScript, HTML, CSS and YAML (ticket #183).

Usage:
  python bench.py ts <label> <out.json> <project root> <src dir> -- <server command> [args...]
  python bench.py web <label> <out.json> <language> -- <server command> [args...]

`ts`: go to declaration on the named imports of relative modules (ground truth from the module
path, independent of the server) and completion of the first three characters of an imported
name at the end of the file. `web`: `initialize` time, one completion on a fixed snippet and the
working set, for `html`, `css` and `yaml`. Reuses the LSP driver of the PHP spike.
"""
import json
import os
import re
import sys
import time

sys.path.insert(0, os.path.join(os.path.dirname(__file__), "..", "php-intelligence"))
from lsp_bench import Server, file_uri, percentile, uri_to_relative, working_set_mb  # noqa: E402

IMPORT = re.compile(r'import\s+(?:type\s+)?\{([^}]*)\}\s+from\s+"(\.[^"]*)"')


def resolve(importer, spec):
    base = os.path.normpath(os.path.join(os.path.dirname(importer), spec))
    stem = re.sub(r"\.(js|ts)$", "", base)
    for candidate in (stem + ".ts", stem + ".tsx", os.path.join(stem, "index.ts"), base):
        if os.path.isfile(candidate):
            return candidate
    return None


def declares(path, word):
    try:
        text = open(path, encoding="utf-8", errors="replace").read()
    except OSError:
        return False
    word = re.escape(word)
    kinds = r"(const|let|var|function|class|type|interface|enum|namespace)\s+"
    end = r"(?!\w)"
    return bool(re.search(kinds + word + end, text) or re.search(r"export\s*\{[^}]*(?<!\w)" + word + end, text))


def questions(src, limit):
    out = []
    for dirpath, _, files in os.walk(src):
        if "node_modules" in dirpath or "tests" in dirpath:
            continue
        for name in sorted(files):
            if not name.endswith(".ts") or name.endswith(".d.ts"):
                continue
            path = os.path.join(dirpath, name)
            text = open(path, encoding="utf-8", errors="replace").read()
            for match in IMPORT.finditer(text):
                target = resolve(path, match.group(2))
                if not target:
                    continue
                for item in match.group(1).split(","):
                    word = item.strip().split(" as ")[0].replace("type ", "").strip()
                    if not re.fullmatch(r"[A-Za-z_]\w*", word):
                        continue
                    offset = text.index(word, match.start(1))
                    line = text.count("\n", 0, offset)
                    column = offset - (text.rfind("\n", 0, offset) + 1)
                    out.append({"file": path, "line": line, "column": column, "word": word, "target": target})
    out.sort(key=lambda q: (hash((q["file"], q["word"])) & 0xFFFF))
    return out[:limit]


def start(server_command, root, language_id):
    began = time.perf_counter()
    server = Server(server_command)
    init, took = server.request("initialize", {
        "processId": os.getpid(),
        "rootUri": file_uri(root),
        "workspaceFolders": [{"uri": file_uri(root), "name": "corpus"}],
        "capabilities": {
            "textDocument": {
                "definition": {"linkSupport": False},
                "completion": {"completionItem": {"snippetSupport": False}},
                "publishDiagnostics": {},
            },
            "workspace": {"workspaceFolders": True, "configuration": False},
        },
        # e.g. {"tsserver": {"path": ".../typescript/lib"}} for typescript-language-server
        "initializationOptions": json.loads(os.environ.get("INIT_OPTIONS", "null")),
    }, timeout=300)
    server.notify("initialized", {})
    return server, init, took, began


def run_ts(label, out_path, root, src, command):
    qs = questions(src, 150)
    result = {"label": label, "command": command, "root": root, "questions": len(qs)}
    server, init, took, began = start(command, root, "typescript")
    result["initialize_s"] = round(took, 3)
    if init is None or "error" in init:
        result["error"] = str(init)
        json.dump(result, open(out_path, "w"), indent=1)
        return
    opened = {}

    def open_file(path, text=None):
        uri = file_uri(path)
        if uri not in opened:
            text = text if text is not None else open(path, encoding="utf-8", errors="replace").read()
            server.notify("textDocument/didOpen", {"textDocument": {"uri": uri, "languageId": "typescript", "version": 1, "text": text}})
            opened[uri] = text
        return uri

    first = None
    hits, latencies, errors, misses = 0, [], 0, []
    for q in qs:
        uri = open_file(q["file"])
        reply, took = server.request("textDocument/definition", {"textDocument": {"uri": uri}, "position": {"line": q["line"], "character": q["column"]}}, timeout=300)
        if first is None and reply and reply.get("result"):
            first = time.perf_counter() - began
        latencies.append(took)
        found = reply.get("result") if reply else None
        if isinstance(found, dict):
            found = [found]
        paths = [uri_to_relative(f.get("uri") or f.get("targetUri"), root) for f in (found or [])]
        want = os.path.relpath(q["target"], root).replace("\\", "/").lower()
        # Right if the result file declares the word (the import may be re-exported).
        if any(declares(os.path.join(root, p), q["word"]) for p in paths):
            hits += 1
        elif not found:
            errors += 1
        elif len(misses) < 3:
            misses.append({"word": q["word"], "want": want, "got": paths})
    result["first_definition_s"] = round(first, 3) if first else None
    result["definition_hits"] = hits
    result["definition_empty"] = errors
    result["definition_misses_sample"] = misses
    result["definition_p50_ms"] = round(1000 * percentile(latencies, 0.5), 1)
    result["definition_p95_ms"] = round(1000 * percentile(latencies, 0.95), 1)

    # Completion: the first three characters of an imported name, typed at the end of the file.
    chits, clat, total = 0, [], 0
    for q in qs[:60]:
        text = open(q["file"], encoding="utf-8", errors="replace").read()
        probe = text.rstrip("\n") + "\n" + q["word"][:3]
        path = q["file"]
        uri = file_uri(f"{path}.probe{total}.ts")
        if uri in opened:
            continue
        server.notify("textDocument/didOpen", {"textDocument": {"uri": uri, "languageId": "typescript", "version": 1, "text": probe}})
        opened[uri] = probe
        line = probe.count("\n")
        reply, took = server.request("textDocument/completion", {"textDocument": {"uri": uri}, "position": {"line": line, "character": 3}}, timeout=300)
        clat.append(took)
        total += 1
        items = (reply or {}).get("result") or []
        if isinstance(items, dict):
            items = items.get("items", [])
        prefix = q["word"][:3].lower()
        shown = sorted((i for i in items if i.get("label", "").lower().startswith(prefix)),
                       key=lambda i: (i.get("sortText") or "", i.get("label")))
        if q["word"] in [i.get("label") for i in shown[:20]]:
            chits += 1
    result["completion_in_top20"] = f"{chits}/{total}"
    result["completion_p50_ms"] = round(1000 * percentile(clat, 0.5), 1)
    result["completion_p95_ms"] = round(1000 * percentile(clat, 0.95), 1)
    result["working_set_mb"] = working_set_mb(server.process.pid)
    json.dump(result, open(out_path, "w"), indent=1)
    print(json.dumps(result))
    server.process.kill()


SNIPPETS = {
    "html": ("html", "<!DOCTYPE html>\n<html>\n<body>\n<di", 3, 3, "div"),
    "css": ("css", "a {\n  col", 1, 5, "color"),
    "yaml": ("yaml", "version: '3'\nservices:\n  web:\n    image: x\n    po", 4, 6, None),
}


def run_web(label, out_path, language, command):
    lang, text, line, column, want = SNIPPETS[language]
    root = os.path.dirname(os.path.abspath(out_path))
    result = {"label": label, "command": command, "language": language}
    server, init, took, began = start(command, root, lang)
    result["initialize_s"] = round(took, 3)
    if init is None or "error" in init:
        result["error"] = str(init)
        json.dump(result, open(out_path, "w"), indent=1)
        return
    path = os.path.join(root, "sample." + {"html": "html", "css": "css", "yaml": "yml"}[language])
    uri = file_uri(path)
    server.notify("textDocument/didOpen", {"textDocument": {"uri": uri, "languageId": lang, "version": 1, "text": text}})
    reply, took = server.request("textDocument/completion", {"textDocument": {"uri": uri}, "position": {"line": line, "character": column}}, timeout=60)
    items = (reply or {}).get("result") or []
    if isinstance(items, dict):
        items = items.get("items", [])
    labels = [i.get("label") for i in items]
    result["completion_items"] = len(labels)
    result["completion_first_ms"] = round(1000 * took, 1)
    result["wanted_found"] = (want in labels) if want else None
    result["sample_labels"] = labels[:8]
    result["working_set_mb"] = working_set_mb(server.process.pid)
    json.dump(result, open(out_path, "w"), indent=1)
    print(json.dumps(result))
    server.process.kill()


if __name__ == "__main__":
    split = sys.argv.index("--")
    args, command = sys.argv[1:split], sys.argv[split + 1:]
    if args[0] == "ts":
        run_ts(args[1], args[2], args[3], args[4], command)
    else:
        run_web(args[1], args[2], args[3], command)
