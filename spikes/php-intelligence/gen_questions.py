"""Builds the fixed question set for the PHP intelligence evaluation (ticket #45).

Ground truth is independent of the candidates: references are found with regular expressions, names
are resolved through the file's `use` imports or its namespace, and the expected file is the PSR-4
location of the resulting class name (only questions whose file exists are kept).

Usage: python gen_questions.py <symfony checkout> <out.json> [count]
"""
import json
import os
import random
import re
import sys

root = os.path.abspath(sys.argv[1])
out = sys.argv[2]
count = int(sys.argv[3]) if len(sys.argv) > 3 else 150

composer = json.load(open(os.path.join(root, "composer.json"), encoding="utf-8"))
psr4 = {k.rstrip("\\"): v.rstrip("/") for k, v in composer["autoload"]["psr-4"].items()}


def class_file(fqcn):
    """PSR-4 path of a class name, or None."""
    best = None
    for prefix, directory in psr4.items():
        if fqcn.startswith(prefix + "\\") and (best is None or len(prefix) > len(best[0])):
            best = (prefix, directory)
    if best is None:
        return None
    relative = fqcn[len(best[0]) + 1:].replace("\\", "/") + ".php"
    path = os.path.join(best[1], relative).replace("\\", "/")
    return path if os.path.exists(os.path.join(root, path)) else None


NS = re.compile(r"^namespace\s+([^;\s]+);", re.M)
USE = re.compile(r"^use\s+([A-Za-z0-9_\\]+?)(?:\s+as\s+(\w+))?;", re.M)
REF = re.compile(r"(?:\bnew\s+|\bextends\s+|\bimplements\s+(?:[\w\\]+\s*,\s*)*)([A-Z][A-Za-z0-9_]*)\b(?!\\)")
SKIP = {"self", "static", "parent", "Closure", "ArrayIterator", "Exception", "InvalidArgumentException"}

candidates = []
for dirpath, dirs, files in os.walk(os.path.join(root, "src")):
    dirs[:] = [d for d in dirs if d not in ("Tests", "Resources", "Fixtures", "vendor")]
    for name in files:
        if not name.endswith(".php"):
            continue
        path = os.path.join(dirpath, name)
        text = open(path, encoding="utf-8", errors="replace").read()
        ns = NS.search(text)
        if not ns:
            continue
        imports = {}
        for match in USE.finditer(text):
            fqcn, alias = match.group(1), match.group(2)
            imports[alias or fqcn.rsplit("\\", 1)[-1]] = fqcn
        seen = set()
        for match in REF.finditer(text):
            short = match.group(1)
            if short in SKIP or short in seen:
                continue
            seen.add(short)
            kind = "imported" if short in imports else "namespace"
            fqcn = imports.get(short) or ns.group(1) + "\\" + short
            expected = class_file(fqcn)
            if not expected or expected == os.path.relpath(path, root).replace("\\", "/"):
                continue
            offset = match.start(1)
            line = text.count("\n", 0, offset)
            column = offset - (text.rfind("\n", 0, offset) + 1)
            candidates.append({
                "file": os.path.relpath(path, root).replace("\\", "/"),
                "line": line, "column": column, "name": short, "kind": kind,
                "fqcn": fqcn, "expected": expected,
            })

# Method questions: `$this->name(` where `name` is declared in the same file or in the direct
# parent class (found through `extends` and the file's imports).
EXTENDS = re.compile(r"class\s+\w+\s+extends\s+([A-Z]\w*)")
CALL = re.compile(r"\$this->([a-z]\w*)\(")
method_candidates = []
for dirpath, dirs, files in os.walk(os.path.join(root, "src")):
    dirs[:] = [d for d in dirs if d not in ("Tests", "Resources", "Fixtures", "vendor")]
    for name in files:
        if not name.endswith(".php"):
            continue
        path = os.path.join(dirpath, name)
        relative = os.path.relpath(path, root).replace("\\", "/")
        text = open(path, encoding="utf-8", errors="replace").read()
        ns = NS.search(text)
        parent = EXTENDS.search(text)
        if not ns or not parent:
            continue
        imports = {}
        for match in USE.finditer(text):
            fqcn, alias = match.group(1), match.group(2)
            imports[alias or fqcn.rsplit("\\", 1)[-1]] = fqcn
        parent_short = parent.group(1)
        parent_fqcn = imports.get(parent_short) or ns.group(1) + "\\" + parent_short
        parent_file = class_file(parent_fqcn)
        parent_text = open(os.path.join(root, parent_file), encoding="utf-8", errors="replace").read() if parent_file else ""
        seen = set()
        for match in CALL.finditer(text):
            method = match.group(1)
            if method in seen:
                continue
            seen.add(method)
            declared_here = re.search(r"function\s+" + re.escape(method) + r"\s*\(", text)
            declared_in_parent = re.search(r"function\s+" + re.escape(method) + r"\s*\(", parent_text)
            if declared_here:
                kind, expected = "method-same-file", relative
            elif declared_in_parent:
                kind, expected = "method-parent", parent_file
            else:
                continue
            offset = match.start(1)
            line = text.count("\n", 0, offset)
            column = offset - (text.rfind("\n", 0, offset) + 1)
            method_candidates.append({"file": relative, "line": line, "column": column, "name": method,
                                      "kind": kind, "fqcn": "", "expected": expected})

random.seed(45)
imported = [c for c in candidates if c["kind"] == "imported"]
same_namespace = [c for c in candidates if c["kind"] == "namespace"]
half = count // 2
questions = random.sample(imported, min(half, len(imported))) + random.sample(
    same_namespace, min(count - half, len(same_namespace)))
random.shuffle(questions)
same_file = [c for c in method_candidates if c["kind"] == "method-same-file"]
in_parent = [c for c in method_candidates if c["kind"] == "method-parent"]
methods = random.sample(same_file, min(30, len(same_file))) + random.sample(in_parent, min(30, len(in_parent)))
random.shuffle(methods)
questions = questions + methods
json.dump({"root": root, "questions": questions}, open(out, "w", encoding="utf-8"), indent=1)
kinds = {}
for q in questions:
    kinds[q["kind"]] = kinds.get(q["kind"], 0) + 1
print(f"{len(candidates)} class and {len(method_candidates)} method candidates, {len(questions)} questions: {kinds}")
