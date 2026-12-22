#!/usr/bin/env python3
"""Compress LiteLLM's public model_prices_and_context_window.json for offline use.

Pass a downloaded file as the only argument. Group identical prices to keep the
asset small. Prices are in USD per million tokens. Omit an unknown read price
so savings can distinguish an unpublished rate from a published zero.
"""
from collections import defaultdict
from datetime import datetime, timezone
from decimal import Decimal
from pathlib import Path
import hashlib
import json
import re
import sys

MAKERS = {"anthropic", "deepseek", "gemini", "meta", "minimax", "mistral",
          "moonshot", "openai", "xai", "zai"}


def prices(row, suffix="", base=None, output_fallback=None):
    def field(key, default=None):
        value = row.get(key + suffix)
        if isinstance(value, (int, Decimal)) and value >= 0:
            return Decimal(value) * 1_000_000
        return default

    inp = field("input_cost_per_token")
    out = field("output_cost_per_token", output_fallback)
    if inp is None or out is None:
        return None

    def scaled(index, fallback=None):
        if base and base[0] and base[index] is not None:
            return base[index] * inp / base[0]
        return fallback

    read = field("cache_read_input_token_cost", scaled(2))
    write = field("cache_creation_input_token_cost", scaled(3, inp))
    hour = field("cache_creation_input_token_cost_above_1hr", scaled(4, write))
    return inp, out, read, write, hour


def tiers(row):
    base = prices(row)
    if not base:
        return None
    fast = (row.get("provider_specific_entry") or {}).get("fast")
    levels = {int(m[1]) for key in row if (m := re.fullmatch(
        r"input_cost_per_token_above_(\d{1,7})k_tokens(?:_priority|_ultrafast)?", key))}
    result = []
    for k in sorted(levels | {0}, reverse=True):
        suffix = f"_above_{k}k_tokens" if k else ""
        standard = (prices(row, suffix, base, base[1]) or base) if k else base
        priority = prices(row, suffix + "_priority", standard)
        if isinstance(fast, (int, Decimal)) and fast > 0:
            priority = tuple(n * fast if n is not None else None for n in standard)
        result.append((k * 1000, standard, priority, prices(row, suffix + "_ultrafast", standard)))
    return tuple(result)


def combine(left, right):
    """Combine matching schedules, filling in tiers omitted by a reseller."""
    if len(left) > 1 and len(right) > 1 and [r[0] for r in left] != [r[0] for r in right]:
        return None
    levels = {r[0]: r for r in left}
    for row in right:
        if row[0] not in levels:
            levels[row[0]] = row
            continue
        joined = combine_level(levels[row[0]], row)
        if not joined:
            return None
        levels[row[0]] = joined
    return tuple(sorted(levels.values(), reverse=True))


def combine_level(left, right):
    merged = []
    for a, b in zip(left[1:], right[1:]):
        if not a or not b or a == b:
            merged.append(a or b)
        elif (a[:2] == b[:2] and a[3:] == b[3:] and
              (a[0] if a[2] is None else a[2]) == (b[0] if b[2] is None else b[2])):
            merged.append((*a[:2], None, *a[3:]))
        else:
            return None
    return (left[0], *merged)


def bare_names(table):
    # Never guess between providers with conflicting prices. A maker's
    # published price wins over a reseller when a transcript omits the prefix.
    candidates = defaultdict(lambda: defaultdict(set))
    for name, rate in table.items():
        bare = name.split("/")[-1] if "/" in name else name.removeprefix("anthropic.")
        if bare and bare != name:
            candidates[bare][name.split("/")[0] in MAKERS].add(rate)
    for bare, options in candidates.items():
        rates = options[True] or options[False]
        if bare not in table:
            items = iter(rates)
            price = next(items)
            for rate in items:
                price = combine(price, rate)
                if price is None:
                    break
            if price is not None:
                yield bare, price


def lookup(doc):
    table, aliases = {}, {}
    for name, row in doc.items():
        if not isinstance(row, dict):
            continue
        key = name.lower().strip()
        rate = tiers(row)
        if rate:
            table[key] = rate
        elif isinstance(row.get("alias_of"), str):
            aliases[key] = row["alias_of"].strip().lower()
    original = set(table)
    table.update(dict(bare_names(table)))
    filled = set(table) - original
    declared = {}
    for key, target in aliases.items():
        seen = {key}
        while target in aliases and target not in seen:
            seen.add(target)
            target = aliases[target]
        found = table.get(target)
        if found:
            table.setdefault(key, found)
            maker, _, short = key.partition("/")
            if maker in MAKERS and short in filled:
                previous = declared.get(short, found)
                declared[short] = combine(previous, found) if previous else None
    table.update({k: v for k, v in declared.items() if v})
    table.update(dict(bare_names(table)))
    return table


def number(n):
    return int(n) if n == int(n) else float(n)


def main():
    raw = Path(sys.argv[1]).read_bytes()
    table = lookup(json.loads(raw, parse_float=Decimal))
    if len(table) < 1000:
        raise ValueError("Incomplete public model price list")
    grouped = defaultdict(list)
    for name, rate in sorted(table.items()):
        grouped[rate].append(name)
    groups = [json.dumps({"rates": rates, "models": models}, default=number, separators=(",", ":"))
              for rates, models in grouped.items()]
    metadata = {"date": str(datetime.now(timezone.utc).date()), "sha256": hashlib.sha256(raw).hexdigest()}
    asset = Path(__file__).resolve().parents[1] / "server/src/usage-prices.json"
    asset.write_text(json.dumps(metadata)[:-1] + ', "groups": [\n' + ",\n".join(groups) + "\n]}\n")
    print(f"{len(table)} model names, {len(groups)} price schedules")


if __name__ == "__main__":
    main()
