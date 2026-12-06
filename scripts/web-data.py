"""Builds the compact completion data of `phpr-syntax` from `@vscode/web-custom-data` (MIT).

Usage:
  npm pack @vscode/web-custom-data@0.6.4 && tar xzf vscode-web-custom-data-0.6.4.tgz
  python scripts/web-data.py package crates/phpr-syntax/data

Only names are kept (tags, attributes with their values, CSS properties with their values,
at-rules, pseudo classes and elements); the descriptions are dropped to keep the binary small.
"""
import json
import os
import sys


def names(values):
    return sorted({v["name"] for v in values or []})


def html(data):
    sets = {s["name"]: names(s["values"]) for s in data["valueSets"]}

    def attribute(a):
        values = names(a.get("values")) or sets.get(a.get("valueSet"), [])
        return a["name"], values

    tags = {}
    for tag in data["tags"]:
        tags[tag["name"]] = {
            "void": bool(tag.get("void")),
            "attrs": dict(attribute(a) for a in tag.get("attributes", [])),
        }
    return {"tags": tags, "global": dict(attribute(a) for a in data["globalAttributes"])}


def css(data):
    return {
        "props": {p["name"]: names(p.get("values")) for p in data["properties"]},
        "at": names(data["atDirectives"]),
        "pseudoClasses": names(data["pseudoClasses"]),
        "pseudoElements": names(data["pseudoElements"]),
    }


def main():
    source, out = sys.argv[1:3]
    for name, build in (("html", html), ("css", css)):
        with open(os.path.join(source, "data", f"browsers.{name}-data.json"), encoding="utf-8") as f:
            data = build(json.load(f))
        with open(os.path.join(out, f"{name}.json"), "w", encoding="utf-8", newline="\n") as f:
            json.dump(data, f, sort_keys=True, separators=(",", ":"), ensure_ascii=False)
            f.write("\n")


main()
