"""Measures a PHP language server on the fixed question set (ticket #45).

Usage:
  python lsp_bench.py <label> <out.json> <questions.json> -- <server command> [args...]

Reports: time until the server answers `initialize`, until it announces the end of indexing (if it
does), until the first go-to-definition returns a result; latency and accuracy of go-to-definition
for every question; completion hit rates for the first characters of a class name; the working set
of the server process at the end. Servers are used the way an editor would: `didOpen`, requests,
no special configuration beyond `storagePath` for Intelephense.
"""
import json
import os
import queue
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from urllib.parse import quote, unquote, urlparse


def file_uri(path):
    return "file:///" + quote(os.path.abspath(path).replace("\\", "/").lstrip("/"), safe="/:")


def uri_to_relative(uri, root):
    path = unquote(urlparse(uri).path)
    if len(path) > 2 and path[0] == "/" and path[2] == ":":
        path = path[1:]
    try:
        return os.path.relpath(path, root).replace("\\", "/").lower()
    except ValueError:
        return path.lower()


class Server:
    def __init__(self, command):
        self.process = subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=subprocess.DEVNULL, shell=False)
        self.next_id = 1
        self.inbox = queue.Queue()
        self.notifications = []
        self.pending = {}
        self.lock = threading.Lock()
        threading.Thread(target=self.read_loop, daemon=True).start()

    def read_loop(self):
        stream = self.process.stdout
        while True:
            length = None
            while True:
                line = stream.readline()
                if not line:
                    return
                line = line.strip()
                if not line:
                    break
                if line.lower().startswith(b"content-length:"):
                    length = int(line.split(b":")[1])
            if length is None:
                continue
            body = stream.read(length)
            try:
                message = json.loads(body)
            except ValueError:
                continue
            with self.lock:
                if "id" in message and ("result" in message or "error" in message):
                    waiter = self.pending.pop(message["id"], None)
                    if waiter:
                        waiter.put(message)
                elif "id" in message and "method" in message:
                    # A request from the server (e.g. workspace/configuration): answer with null.
                    self.send({"jsonrpc": "2.0", "id": message["id"], "result": None})
                else:
                    self.notifications.append((time.perf_counter(), message))

    def send(self, message):
        body = json.dumps(message).encode()
        self.process.stdin.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
        self.process.stdin.flush()

    def request(self, method, params, timeout=120):
        with self.lock:
            request_id = self.next_id
            self.next_id += 1
            waiter = queue.Queue()
            self.pending[request_id] = waiter
        started = time.perf_counter()
        self.send({"jsonrpc": "2.0", "id": request_id, "method": method, "params": params})
        try:
            message = waiter.get(timeout=timeout)
        except queue.Empty:
            return None, time.perf_counter() - started
        return message, time.perf_counter() - started

    def notify(self, method, params):
        self.send({"jsonrpc": "2.0", "method": method, "params": params})

    def saw(self, method):
        with self.lock:
            return [t for t, m in self.notifications if m.get("method") == method]


def working_set_mb(pid):
    try:
        out = subprocess.run(
            ["powershell", "-NoProfile", "-Command",
             f"(Get-CimInstance Win32_Process | Where-Object {{ $_.ProcessId -eq {pid} -or $_.ParentProcessId -eq {pid} }} | "
             "Measure-Object WorkingSetSize -Sum).Sum / 1MB"],
            capture_output=True, text=True, timeout=30).stdout.strip()
        return round(float(out.replace(",", ".")), 1)
    except Exception:
        return None


def percentile(values, p):
    if not values:
        return None
    ordered = sorted(values)
    return ordered[min(len(ordered) - 1, int(len(ordered) * p))]


def main():
    label, out_path, questions_path = sys.argv[1:4]
    command = sys.argv[sys.argv.index("--") + 1:]
    data = json.load(open(questions_path, encoding="utf-8"))
    root = data["root"]
    questions = data["questions"]
    result = {"label": label, "command": command, "root": root, "questions": len(questions)}

    storage = tempfile.mkdtemp(prefix="phpr-lsp-")
    started = time.perf_counter()
    server = Server(command)
    init, t_init = server.request("initialize", {
        "processId": os.getpid(),
        "rootUri": file_uri(root),
        "workspaceFolders": [{"uri": file_uri(root), "name": "corpus"}],
        "capabilities": {
            "textDocument": {
                "definition": {"linkSupport": False},
                "completion": {"completionItem": {"snippetSupport": False}},
                "synchronization": {"didSave": False},
            },
            "workspace": {"workspaceFolders": True, "configuration": False},
        },
        "initializationOptions": {"storagePath": storage, "globalStoragePath": storage, "clearCache": True},
    }, timeout=300)
    result["initialize_s"] = round(t_init, 3)
    if init is None or "error" in init:
        result["error"] = f"initialize failed: {init}"
        json.dump(result, open(out_path, "w"), indent=1)
        print(json.dumps(result))
        server.process.kill()
        return
    server.notify("initialized", {})

    opened = {}

    def open_file(relative):
        path = os.path.join(root, relative)
        text = open(path, encoding="utf-8", errors="replace").read()
        uri = file_uri(path)
        if uri not in opened:
            server.notify("textDocument/didOpen", {"textDocument": {"uri": uri, "languageId": "php", "version": 1, "text": text}})
            opened[uri] = [1, text]
        return uri, opened[uri][1]

    def definition(question):
        uri, _ = open_file(question["file"])
        message, seconds = server.request("textDocument/definition", {
            "textDocument": {"uri": uri},
            "position": {"line": question["line"], "character": question["column"] + max(1, len(question["name"]) // 2)},
        }, timeout=60)
        locations = []
        if message and message.get("result"):
            raw = message["result"]
            for item in raw if isinstance(raw, list) else [raw]:
                target = item.get("uri") or item.get("targetUri")
                if target:
                    locations.append(uri_to_relative(target, root))
        return locations, seconds

    # Time to the first useful definition (cold): retry until the server returns something.
    deadline = time.perf_counter() + 120
    t_first = None
    while time.perf_counter() < deadline and t_first is None:
        for first in questions[:10]:
            locations, _ = definition(first)
            if locations:
                t_first = time.perf_counter() - started
                break
        else:
            time.sleep(0.5)
    result["first_definition_s"] = round(t_first, 3) if t_first else None
    # Wait for the end of indexing where the server announces it, so that accuracy is measured on
    # the complete index (Intelephense: `indexingEnded`; others: a finished `$/progress`).
    def indexing_end():
        ends = server.saw("indexingEnded")
        if ends:
            return ends[0]
        with server.lock:
            for t, m in server.notifications:
                if m.get("method") == "$/progress" and (m.get("params", {}).get("value", {}) or {}).get("kind") == "end":
                    return t
        return None

    wait_until = time.perf_counter() + 180
    while indexing_end() is None and time.perf_counter() < wait_until:
        time.sleep(0.5)
    end = indexing_end()
    result["indexing_ended_s"] = round(end - started, 3) if end else None

    # Go to definition.
    correct, latencies, empty, misses = 0, [], 0, []
    by_kind = {}
    for question in questions:
        locations, seconds = definition(question)
        latencies.append(seconds)
        hit = question["expected"].lower() in locations
        correct += hit
        if not hit:
            misses.append({"file": question["file"], "name": question["name"], "kind": question["kind"],
                           "expected": question["expected"], "got": locations[:3]})
        empty += not locations
        counts = by_kind.setdefault(question["kind"], [0, 0])
        counts[0] += hit
        counts[1] += 1
    result["definition"] = {
        "correct": correct, "empty": empty, "total": len(questions),
        "by_kind": {k: f"{v[0]}/{v[1]}" for k, v in by_kind.items()},
        "latency_ms_p50": round(statistics.median(latencies) * 1000, 1),
        "latency_ms_p95": round(percentile(latencies, 0.95) * 1000, 1),
        "latency_ms_max": round(max(latencies) * 1000, 1),
        "misses": misses,
    }

    # Completion: the first three characters of the class name after `new`/`extends`.
    top20 = top100 = answered = 0
    completion_latencies = []
    sample = [q for q in questions if q["kind"] in ("imported", "namespace")][:60]
    for question in sample:
        uri, original = open_file(question["file"])
        lines = original.split("\n")
        line = lines[question["line"]]
        column = question["column"]
        typed = question["name"][:3]
        lines[question["line"]] = line[:column] + typed + line[column + len(question["name"]):]
        opened[uri][0] += 1
        server.notify("textDocument/didChange", {
            "textDocument": {"uri": uri, "version": opened[uri][0]},
            "contentChanges": [{"text": "\n".join(lines)}]})
        message, seconds = server.request("textDocument/completion", {
            "textDocument": {"uri": uri},
            "position": {"line": question["line"], "character": column + len(typed)},
        }, timeout=60)
        completion_latencies.append(seconds)
        items = []
        if message and message.get("result"):
            raw = message["result"]
            items = raw.get("items", []) if isinstance(raw, dict) else raw
            items = sorted(items, key=lambda item: item.get("sortText") or item.get("label", ""))
        labels = [(item.get("label") or "").split("\\")[-1] for item in items]
        answered += bool(items)
        top20 += question["name"] in labels[:20]
        top100 += question["name"] in labels[:100]
        opened[uri][0] += 1
        server.notify("textDocument/didChange", {
            "textDocument": {"uri": uri, "version": opened[uri][0]},
            "contentChanges": [{"text": original}]})
    result["completion"] = {
        "queries": len(sample), "answered": answered, "in_top_20": top20, "in_top_100": top100,
        "latency_ms_p50": round(statistics.median(completion_latencies) * 1000, 1),
        "latency_ms_p95": round(percentile(completion_latencies, 0.95) * 1000, 1),
    }

    result["working_set_mb"] = working_set_mb(server.process.pid)
    try:
        server.request("shutdown", None, timeout=10)
        server.notify("exit", None)
    except Exception:
        pass
    time.sleep(0.5)
    server.process.kill()
    json.dump(result, open(out_path, "w"), indent=1)
    print(json.dumps(result, indent=1))


if __name__ == "__main__":
    main()
