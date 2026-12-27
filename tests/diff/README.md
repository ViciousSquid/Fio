# diff

What the tests in `fio-diff` play and what they compare it with: Fio's own recordings, made by Fio itself. When a result is
meant to change, record it again and read the difference in git before you commit it:

```sh
FIO_DIFF_BLESS=1 cargo test -p fio-diff
```

## Contents

- `DEBUG_TABLES.md`: how two Debug Tables exports are compared.
- `cutscenes/`: cutscenes of the maps in `maps/`.
- `demo/`: small maps that show a feature.
- `io_table.txt`: every input and output of every class.
- `maps/`: maps made for the tests.
- `model_views/`: small maps for looking at how models are drawn.
- `old_saves/`: save games of older versions, which must go on opening.
- `packages.json`: small archives of every kind of compression, which must go on opening.
- `plays/`: short plays: what is pressed (`.json`) and what came of it (`.txt`).
- `portable_digests.json`: checksums of whole plays, the same on every system.
