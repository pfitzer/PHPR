"""Runs the fixture questions (ticket #69) against a language server and checks the outcome.

Usage: python eval_fixtures.py <server executable> [--vendor-classes N] [--json out.json]

Exit code 1 if a question that is expected to pass fails, or a question listed in
`fixture_gaps.json` passes now (the list is then out of date).
"""
import argparse
import json
import pathlib
import sys
import tempfile
import time

from lsp_bench import Server, file_uri, uri_to_relative
from make_fixtures import FILES, main as make_fixtures

HERE = pathlib.Path(__file__).resolve().parent


def position(text, marker, needle, behind):
    for number, line in enumerate(text.split("\n")):
        if marker in line:
            start = line.index(needle)
            return number, start + len(needle) if behind else start + 1
    raise SystemExit(f"marker not found: {marker}")


def line_of(root, relative, needle):
    for number, line in enumerate((root / relative).read_text(encoding="utf-8").split("\n")):
        if needle in line:
            return number
    raise SystemExit(f"{needle!r} not found in {relative}")


def ask(server, root, question):
    path = root / question["file"]
    text = path.read_text(encoding="utf-8")
    completion = question["request"] == "completion"
    line, character = position(text, question["line"], question["after" if completion else "at"], completion)
    params = {"textDocument": {"uri": file_uri(str(path))}, "position": {"line": line, "character": character}}
    method = "textDocument/completion" if completion else "textDocument/definition"
    message, seconds = server.request(method, params, timeout=120)
    result = (message or {}).get("result")
    if completion:
        items = result.get("items", []) if isinstance(result, dict) else result or []
        items = sorted(items, key=lambda i: i.get("sortText") or i.get("label", ""))
        names = [i.get("filterText") or i.get("label") for i in items]
        wanted = question["expect_label"]
        rank = names.index(wanted) + 1 if wanted in names else None
        return rank is not None and rank <= 20, {"rank": rank, "items": len(names)}, seconds
    entries = result if isinstance(result, list) else [result] if result else []
    got = []
    for entry in entries:
        span = entry.get("targetSelectionRange") or entry.get("range")
        relative = uri_to_relative(entry.get("targetUri") or entry.get("uri"), str(root))
        got.append([relative, span["start"]["line"]])
    expected = [question["expect_file"].lower(), line_of(root, question["expect_file"], question["expect_line"])]
    return expected in got, {"got": got, "expected": expected}, seconds


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("server")
    parser.add_argument("--vendor-classes", type=int, default=0)
    parser.add_argument("--json")
    arguments = parser.parse_args()
    questions = json.loads((HERE / "fixture_questions.json").read_text(encoding="utf-8"))
    gaps = json.loads((HERE / "fixture_gaps.json").read_text(encoding="utf-8"))
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as directory:
        root = pathlib.Path(directory).resolve()
        sys.argv = ["make_fixtures", str(root), str(arguments.vendor_classes)]
        make_fixtures()
        server = Server([str(pathlib.Path(arguments.server).resolve())])
        started = time.perf_counter()
        server.request("initialize", {"processId": None, "rootUri": file_uri(str(root)),
                                      "capabilities": {}}, timeout=300)
        server.notify("initialized", {})
        for name in FILES:
            if name.startswith("src/"):
                server.notify("textDocument/didOpen", {"textDocument": {
                    "uri": file_uri(str(root / name)), "languageId": "php", "version": 1,
                    "text": (root / name).read_text(encoding="utf-8")}})
        results, first_answer = [], None
        for question in questions:
            passed, detail, seconds = ask(server, root, question)
            first_answer = first_answer or time.perf_counter() - started
            results.append({"id": question["id"], "category": question["category"], "passed": passed,
                            "ms": round(seconds * 1000, 1), **detail})
        server.process.kill()
        server.process.wait()

    unexpected = []
    for result in results:
        known = result["id"] in gaps
        state = "pass" if result["passed"] else "gap " if known else "FAIL"
        print(f"{state} {result['id']:28} {result['ms']:8.1f} ms")
        if result["passed"] == known:
            unexpected.append(result["id"])
    passed = sum(r["passed"] for r in results)
    print(f"{passed}/{len(results)} passed, first answer after {first_answer:.2f} s, "
          f"{arguments.vendor_classes} generated vendor classes")
    if arguments.json:
        pathlib.Path(arguments.json).write_text(json.dumps(results, indent=1) + "\n", encoding="utf-8")
    if unexpected:
        print("outcome differs from fixture_gaps.json:", ", ".join(unexpected))
        for result in results:
            if result["id"] in unexpected:
                print(" ", json.dumps(result))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
