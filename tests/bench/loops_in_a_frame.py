"""The lines of a frame that cost more on the doubled map: what
loops_in_a_frame.sh ran. Self cost alone, in instructions a frame."""
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import loops_that_grow as grow

FRAMES_EACH = 4
# As `FRAMES` of fio-app/src/frame_count_tests.rs.
KINDS = ["still", "camera", "a light moves", "a prop moves", "a monster moves", "a brush moves"]
FRAMES = [f"{of}, {kind}" for of in ("editor", "Play") for kind in KINDS]


def main(out, least=200):
    for i, what in enumerate(FRAMES, 1):
        a, b, by = grow.growth(f"{out}/one.cg.{i}", f"{out}/two.cg.{i}")
        print(f"\n== {what}: {a // FRAMES_EACH} instructions a frame, doubled {b // FRAMES_EACH}")
        for fn, (grew, total, at) in sorted(by.items(), key=lambda e: -e[1][0]):
            if grew / FRAMES_EACH < least:
                continue
            spots = ", ".join(f"{f}:{n}" for (f, n), _ in at.most_common(4))
            print(f"{grew / FRAMES_EACH:>9.0f} of {total / FRAMES_EACH:>9.0f}  {fn[:110]}  {spots}")


main(sys.argv[1], *map(int, sys.argv[2:]))
