"""Summarize a benchmark folder. Uses the nearest-rank definition of p95."""
import csv
import math
import pathlib
import statistics
import sys


def read(path):
    with path.open(newline="") as file:
        return list(csv.DictReader(file))


def profile(folder, app):
    rows = [r for r in read(folder / (app + ".csv")) if int(r["pair"]) >= 3]
    memory = read(folder / (app + "-memory.csv"))
    result = {}
    for action in ("palette", "settings", "sidebar", "pooled"):
        samples = sorted(
            float(r[key])
            for r in rows
            if action == "pooled" or r["action"] == action
            for key in ("open_ms", "close_ms")
        )
        if any(ms >= 1500 for ms in samples):
            print(f"Warning: {app} {action} contains timeout samples", file=sys.stderr)
        result[action + " median ms"] = statistics.median(samples)
        result[action + " p95 ms"] = samples[math.ceil(len(samples) * 0.95) - 1]
    for kind in ("pss", "rss"):
        result[kind + " MiB"] = statistics.median(int(row[kind + "_kib"]) for row in memory) / 1024
    return result


for arg in sys.argv[1:]:
    folder = pathlib.Path(arg)
    original = profile(folder, "original")
    native = profile(folder, "native")
    print(folder)
    print("Metric                 T3 Code     G3 Code  Reduction")
    for name, old in original.items():
        new = native[name]
        print(f"{name:20} {old:9.2f} {new:11.2f} {1-new/old:9.2%}")
