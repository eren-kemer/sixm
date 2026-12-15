# Live texture override: one patch for every larp-based runner

The goal: every cooperating runner takes the same patch, so one mod works on all of them. Today
that is Vodka and Jaxe. Both are larp forks with the same streamed-texture code
(`larp-gpu` / `jaxe-gpu`).

Nothing in it is specific to SixM: any native mod DLL in the process can use the exports.

## The exports (version 2)

From the runner's own exe, found with `GetProcAddress`. All `extern "C"`. An id is a
(path, index) pair of u32s; an id list is `count` pairs, `2 * count` u32s.

| Export | What it does |
|---|---|
| `u32 larp_texture_api_version()` | 2. A mod checks it first and leaves the rest alone if it doesn't know it. (1 was a test build's one-texture form, never released.) |
| `i32 larp_texture_list(u32 min, u32 max, LarpTexture* out, u32 most)` | The streamed textures on the card now that can be painted (plain 2D), `min` to `max` texels on their longer side, sorted. Writes up to `most`, returns how many there are. `LarpTexture` = `{u32 path, index, width, height, format (DXGI), overridden}`. |
| `i32 larp_texture_override(const u32* ids, u32 count, const u8* rgba, u32 w, u32 h)` | Paints the textures with an RGBA image (a 1x1 image paints one colour), now and whenever a copy comes onto the card, until cleared. Up to 192 ids are painted at once, more over the next frames. Returns textures painted now, or -1. |
| `i32 larp_texture_clear(const u32* ids, u32 count)` | Takes the overrides away; every painted copy gets its own texels back. Returns how many had one, or -1. |

`path` is the mip file's path hash (file record +0x24), `index` the texinfo's index in that file.
Both come from the game, so the same id means the same texture on every runner: `d0078bc8:12116`
is the farm billboard on Vodka and on Jaxe.

The pick (`tex pick`, find a texture by colouring the screen) is in sixm.dll, built on these
three: list the textures, paint four groups in four colours, clear the groups not chosen.

## How it works in the runner

- Before a texture's first paint, its texels are copied aside on the card. Clear copies them back.
- A copy that comes onto the card later (a level set streamed in) is painted by a thread within
  about 0.1 s, also with a copy aside. Until then it shows the game's texels.
- The thread paints at most 192 textures per 40 ms, so no submission carries thousands of copies.
- The image is stretched to each level and encoded in the texture's own format: BC1-BC7 (simple
  encoders) and the plain 8/16/32-bit formats.
- One texture can be shared by every model that uses it, so an override shows on all of them.

## The files

The same in every runner:

- `crates/<gpu>/src/texture_override.rs`: overrides, the paint thread, the list, the encoders.
  Byte for byte the same in Vodka and Jaxe.
- `apps/<runner>/src/texture_api.rs`: the exports. One line differs: the GPU crate's name.

Small hooks, per runner:

| Where | What |
|---|---|
| `apps/<runner>/build.rs` | `/EXPORT:larp_texture_{api_version,list,override,clear}` |
| `apps/<runner>/src/main.rs` | `mod texture_api;` |
| `<gpu>/src/lib.rs` | `pub mod texture_override;` |
| `<gpu>/src/texevents.rs` | `Hosted::twin()`: a texture of the same description, for the copy aside. |
| `<gpu>/src/mips.rs` (new) | `repaint_many`, `repaint_new`, `restore_many`, `listed`, the copies aside (`BACKUPS`, `TWINS`), `source_of`, `painted`. Jaxe also gets `with_mips_read` (its handles are under a `Mutex`). |
| `<gpu>/src/mips.rs` `complete` | A copy out of a painted texture reads its copy aside (`source_of`). |
| Runners that move textures between heaps | Leave a painted one where it is (`painted`) and copy from `source_of`. Vodka: `mips/maintenance.rs`. Jaxe has no such move. |

Size: Vodka 8 files, +1,101 lines; Jaxe 7 files, about the same (formatting differs).

## Porting to another larp fork

1. Check it has larp's `mips.rs` with `Content { path, index }`, `complete`, `Op::Upload`/`Op::Copy`,
   `queue`, `footprint`, `Hosted`, and `texevents::upload_memory`. If so, the port is the table above.
2. Copy `texture_override.rs` as is, and `texture_api.rs` with its one line changed.
3. Apply the hooks.
4. Build, then test in game: `tex replace d0078bc8:12116 <image.bmp>`, `tex clear`, `tex pick`.

## Status (2026-12-15)

- Version 2 (these patches): compile-checked for Windows (`cargo check`, Vodka and Jaxe), not yet
  built or tested in game.
- The version-1 debug builds were tested in game on both runners: replace, clear, pick and the
  `texture.*` Luau API worked on Jaxe (NVIDIA) and Vodka.
- Installing SixM in Jaxe: turn Multiplayer On in Jaxe's launcher (Off deletes
  `mods\sixm_host.dll` on Play); a test sixm.dll goes in `mods\sixm\` with a newer date than the
  launcher's copy.
- Neither runner's maintainers have been asked yet.
