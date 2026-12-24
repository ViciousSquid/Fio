# fio-format

The files Fio reads and writes: maps, game packages (`.fiopak`), save games, terrain paint, models and archives of
assets. Files may come from strangers, so sizes and names are checked before they are used.

`shipped.txt`, in this folder, lists the assets that come with Fio, with a checksum each.

## Modules in `src/`

- `asset_archive.rs`: which files in an asset archive count, and under which path.
- `audio_paths.rs`: which paths may name a sound or a piece of music.
- `crc32.rs`: the checksum used in ZIP files.
- `fileio.rs`: writes a file so that a crash leaves either the old one or the new one.
- `fiopak.rs`: opens a game package and checks it.
- `game_code.rs`: finds and checks a game's own code, `game/game.wasm`, without running it.
- `game_data.rs`: lists and reads the data files a game's code may use.
- `gltf.rs`: reads glTF models (`.glb` and `.gltf`).
- `ids.rs`: makes and checks UUIDs.
- `level.rs`: the map file as a document, and bringing old maps up to date.
- `lib.rs`: lists the modules.
- `npy.rs`: reads and writes NumPy arrays, for the Debug Tables export.
- `own_paths.rs`: takes the paths of the author's own computer out of a package.
- `pack_maps.rs`: maps that are inside asset packs, opened as if they were files.
- `package.rs`: lays out and writes a game package.
- `package_assets.rs`: finds every asset a map uses.
- `package_export.rs`: exports a map, all the maps it leads to and what they use as one package.
- `package_session.rs`: a game package while it is played, read in place.
- `pycompat.rs`: small text and number conversions that the formats depend on.
- `savegame.rs`: reads, checks, updates and writes save game files.
- `sha256.rs`: the SHA-256 checksum.
- `shipped.rs`: tells whether an asset is one that comes with Fio.
- `terrain_set.rs`: the list of terrains in a map file.
- `terrain_stamp.rs`: the `.paint` file beside a map, which holds its terrain paint.
- `user_files.rs`: finds the user's own copy of a project file before the project's.
- `validation.rs`: checks that a map or save game is well formed, and says what is wrong.
- `zip.rs`: reads and writes ZIP archives.
