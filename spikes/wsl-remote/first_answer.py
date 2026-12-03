"""Time from starting a language server to its first go-to-definition answer (ticket #83).

Usage: python first_answer.py <server> <project root> <file in project> <line> <column>
(line and column zero-based). The root may be a UNC path.
"""
import pathlib
import sys
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent.parent / "php-intelligence"))
from lsp_bench import Server  # noqa: E402

executable, root, relative, line, column = sys.argv[1:6]
root = pathlib.Path(root)
path = root / relative
text = path.read_text(encoding="utf-8")
started = time.perf_counter()
server = Server([executable])
server.request("initialize", {"processId": None, "rootUri": root.as_uri(), "capabilities": {}}, timeout=600)
server.notify("initialized", {})
server.notify("textDocument/didOpen", {"textDocument": {
    "uri": path.as_uri(), "languageId": "php", "version": 1, "text": text}})
position = {"textDocument": {"uri": path.as_uri()}, "position": {"line": int(line), "character": int(column)}}
message, seconds = server.request("textDocument/definition", position, timeout=600)
total = time.perf_counter() - started
_, again = server.request("textDocument/definition", position, timeout=600)
found = bool(message and message.get("result"))
print(f"found={found} first_answer_s={total:.2f} second_request_ms={again * 1000:.1f}")
server.process.kill()
