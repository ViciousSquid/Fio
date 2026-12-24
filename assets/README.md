# Asset archives

Fio discovers these category archives in `assets/` at editor startup:

| Archive | Contents |
| --- | --- |
| `editor.fiopak` | Root images: toolbar icons, application icons, splash; `assets/editor/` (the player-start sign) |
| `sprites.fiopak` | `assets/sprites/` |
| `textures.fiopak` | `assets/textures/` and `assets/noise_3d.bin` |
| `models.fiopak` | `assets/models/` |
| `fonts.fiopak` | `assets/fonts/` |
| `music.fiopak` | `assets/music/` (currently no music tracks are shipped) |
| `sounds.fiopak` | `assets/sounds/` (not shipped: sounds are a loose folder) |

These are data-only ZIP archives with project-relative paths, **read in
place: nothing is extracted**. Startup indexes each archive;
every loader -- textures, sprites, models,
fonts, editor icons, the asset browser -- asks for an asset by its usual path
and gets the archive member's bytes. A loose file at the same path still wins, as
a development override, and a member is also found by a case-insensitive
match. An archive-only installation needs no writable asset directories.
Archives are opened per read and never held, so a repack can replace one while
the editor runs; the next read sees it. Sounds and music keep their streaming
readers; repack their category after editing
loose audio. Archives are not opened in rendering hot paths: a texture or
model is read once, when it is first loaded.

## Map-authored panorama assets

A map's Primary PlayerStart may carry a `sky_image` property naming a
360-degree equirectangular panorama. Choose an image from that PlayerStart's
properties; files selected outside the project are copied into
`assets/backgrounds/`, and that map-relative path is saved with the map.
JPG/JPEG and the other common image formats are supported. Game-package export
discovers the property and includes the referenced image, so the panorama
travels with the map rather than relying on an editor preference or an
absolute path on the authoring machine.

The PlayerStart's **Clouds** section draws a layer of clouds over the picture,
drifting with the wind while the map plays. They take their colour from the
picture's own sky (so a dusk or a night panorama tints them) and stay behind
its buildings: Fio looks for the sky from straight up, down to the first sharp
edge. A picture works best with a clear, sharp skyline; one without any ground
is taken as sky all over.

## Your own packs

Any other `.fiopak` you put in `assets/` is a **user pack**: a ZIP of your
own textures, models, sounds, music or sprites. Its contents appear in the
Asset Browser's Textures, Models and Audio tabs beside the loose files, load
everywhere a loose asset would, and are carried into exported game packages;
nothing is extracted. Arrange it by category folder -- `textures/...`,
`models/...`, `sounds/...`, `music/...`, `sprites/...` -- with or without a
leading `assets/`, or zip one folder that contains them. Anything else in the
pack (and archiver litter such as `__MACOSX/`) is ignored. For Fio 4.0, put a
file `metadata.json` holding `{"fiopak_version": 4}` in it too, beside those
folders: a pack without it is not used. Loose files and the
built-in archives win over a pack with the same path; packs are searched in
name order. A pack added, replaced or removed while the editor runs is picked
up when `assets/` changes.

The marks and paths are those of a Fio 4.0 archive: a ZIP whose comment is
`fiopak 4`, its members under their project-relative paths. Any ZIP tool makes
one:

```bash
zip -r assets/sprites.fiopak assets/sprites
```

```bash
echo "fiopak 4" | zip -z assets/sprites.fiopak
```

The first adds to an archive that is there and replaces what has the same
name; what is only in the archive stays. To remove an asset, remove both the
loose file and its ZIP entry. Shaders are built into Fio and are in no
archive.
