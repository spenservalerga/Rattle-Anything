"""Emit a target-specific CycloneDX inventory of Cargo normal and build dependencies."""
import json
import subprocess
import sys
import tomllib
from pathlib import Path


def inventory(target):
    meta = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target
    ]))
    packages = {p["id"]: p for p in meta["packages"]}
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    lock = tomllib.loads(Path("Cargo.lock").read_text())
    hashes = {(p["name"], p["version"], p["source"]): p["checksum"]
              for p in lock["package"] if "checksum" in p}

    def component(key):
        p = packages[key]
        name, version = p["name"], p["version"]
        ref = f"pkg:cargo/{name}@{version}"
        item = {"name": name, "version": version, "type": "library",
                "purl": ref, "bom-ref": ref}
        if key == meta["resolve"]["root"]:
            item["type"] = "application"
        else:
            digest = hashes[name, version, p["source"]]
            item["hashes"] = [{"alg": "SHA-256", "content": digest}]
        return item

    root = meta["resolve"]["root"]
    todo, graph = {root}, {}
    while todo:
        key = todo.pop()
        children = {d["pkg"] for d in nodes[key]["deps"]
                    if any(k["kind"] != "dev" for k in d["dep_kinds"])}
        graph[key] = children
        todo.update(children - graph.keys())
    items = {key: component(key) for key in sorted(graph)}
    return {
        "bomFormat": "CycloneDX", "specVersion": "1.5", "version": 1,
        "metadata": {"component": items[root], "properties": [
            {"name": "cargo:target", "value": target}]},
        "components": [item for key, item in items.items() if key != root],
        "dependencies": [{"ref": item["bom-ref"],
                          "dependsOn": sorted(items[d]["bom-ref"] for d in graph[key])}
                         for key, item in items.items()],
    }


if __name__ == "__main__":
    print(json.dumps(inventory(sys.argv[1]), indent=2))
