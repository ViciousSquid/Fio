# bench

Measuring how fast Fio is.

## Contents

- `graphics_rows/`: `measure.py` counts what each graphics setting costs, on a map with everything in it
  (`make_map.py`), through a Vulkan layer (`count_layer.c`). Needs a C compiler, `libvulkan-dev` and `xvfb`.
- `loops_in_a_frame.py`: makes the table of what that script measured.
- `loops_in_a_frame.sh`: as `loops_that_grow.sh`, for a frame. Needs `valgrind` and much memory.
- `loops_that_grow.py`: makes the table of what that script measured.
- `loops_that_grow.sh`: finds the lines of the tick that cost more on a map with twice as much in it. Needs `valgrind`.
- `review/`: `measure.sh` takes the measurements, `summarise.py` makes a table of them, `maps/` has a map made for it,
  and
  `baseline-container/` holds a set of results to compare with. How to use them is in `docs/PERFORMANCE.md`.
