"""The lines that cost more on the doubled map, by file and line: what
loops_that_grow.sh ran. Self cost alone, in instructions a tick."""
import collections
import re
import sys

TICKS = 60


def lines(path):
    cost, fl, skip = collections.Counter(), "?", False
    fn = "?"
    where = collections.defaultdict(collections.Counter)
    for l in open(path, errors="replace"):
        l = l.rstrip("\n")
        m = re.match(r"(fl|fi|fe|fn)=(.*)", l)
        if m:
            if m[1] == "fn":
                fn = m[2]
            else:
                fl = m[2]
            continue
        if l.startswith("calls="):
            skip = True
            continue
        m = re.match(r"(\d+) (\d+)$", l)
        if m:
            if skip:
                skip = False
                continue
            key = (fl, int(m[1]))
            cost[key] += int(m[2])
            where[key][fn] += int(m[2])
    return cost, where


# As in `ACTIONS` of fio-sim/tests/tick_at_rest.rs.
ACTIONS = ("shots", "doors", "cells", "fight", "blasts")


def growth(small, large):
    """By function: what it costs more on the larger map, what it costs there,
    and its lines."""
    a, _ = lines(small)
    b, where = lines(large)
    by = collections.defaultdict(lambda: [0, 0, collections.Counter()])
    for key in set(a) | set(b):
        grew = b[key] - a[key]
        if grew <= 0:
            continue
        # Standard library lines are their caller's.
        for fn, n in where[key].items():
            part = grew * n / b[key]
            by[fn][0] += part
            by[fn][1] += b[key] * n / b[key]
            own = re.search(r"(?:^|/)(fio-[a-z]+/(?:src|tests)/.*)", key[0])
            if own:
                by[fn][2][(own[1], key[1])] += part
    return sum(a.values()), sum(b.values()), by


def main(out):
    for small, large in (("big", "bigger"), ("office", "offices")):
        rest = {}
        for i, what in enumerate(("at rest",) + ACTIONS):
            end = f"action.cg.{i}" if i else "cg"
            a, b, by = growth(f"{out}/{small}.{end}", f"{out}/{large}.{end}")
            # Of an action: what grows with it that did not at rest.
            more = " (only what grows more than at rest)" if i else ""
            print(f"\n== {what}, {small}: {a // TICKS} instructions a tick, doubled {b // TICKS}{more}")
            least = 200 if i else 20
            for fn, (grew, total, at) in sorted(by.items(), key=lambda e: rest.get(e[0], 0) - e[1][0]):
                if (grew - rest.get(fn, 0)) / TICKS < least:
                    continue
                spots = ", ".join(f"{f}:{n}" for (f, n), _ in at.most_common(3))
                print(f"{(grew - rest.get(fn, 0)) / TICKS:>9.0f} of {total / TICKS:>9.0f}  {fn[:110]}  {spots}")
            if not i:
                rest = {fn: v[0] for fn, v in by.items()}


if __name__ == "__main__":
    main(sys.argv[1])
