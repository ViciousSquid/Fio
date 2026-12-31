# streaming

Parts of `../streaming.rs`, which keeps only the surroundings of the players, and of the bots of a match, live on a Big World map.

## Modules

- `editor.rs`: streaming while a map is edited, round the 3D view's camera.
- `fit.rs`: fits the live area to what an overhead camera shows.
- `page_store.rs`: the file on disk that distant objects are kept in, and its thread.
- `paging.rs`: decides which distant objects leave memory, and brings them back in time.
- `play.rs`: round whom the live part lies in Play, and filing again what has moved.
