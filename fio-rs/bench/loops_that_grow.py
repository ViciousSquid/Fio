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


def main(out):
    for small, large in (("big", "bigger"), ("office", "offices")):
        a, _ = lines(f"{out}/{small}.cg")
        b, where = lines(f"{out}/{large}.cg")
        print(f"\n== {small}: {sum(a.values()) // TICKS} instructions a tick, doubled {sum(b.values()) // TICKS}")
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
                if "/fio-rs/crates/" in key[0] or key[0].startswith("crates/"):
                    by[fn][2][(key[0].split("crates/")[-1], key[1])] += part
        for fn, (grew, total, at) in sorted(by.items(), key=lambda e: -e[1][0]):
            if grew / TICKS < 20:
                continue
            spots = ", ".join(f"{f}:{n}" for (f, n), _ in at.most_common(3))
            print(f"{grew / TICKS:>9.0f} of {total / TICKS:>9.0f}  {fn[:110]}  {spots}")


main(sys.argv[1])
