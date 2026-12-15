# Live texture override: one patch for every larp-based runner

The goal: every cooperating runner takes the same patch, so one sixm.dll works on all of them.
Today that is Vodka and Jaxe. Both are larp forks with the same streamed-texture code
(`larp-gpu` / `jaxe-gpu`), so the patch is mostly the same files.

## What a runner exports

From its own exe, found by sixm.dll with `GetProcAddress`:

| Export | What it does |
|---|---|
| `larp_texture_api_version() -> u32` | 1: override, clear and the pick. 2: also `larp_texture_override_region`. |
| `larp_texture_override(path, index, rgba, w, h) -> i32` | Paints texture `path:index` with an RGBA image, now and at every later upload. Returns textures repainted now, or -1. |
| `larp_texture_override_region(path, index, rgba, w, h, x, y, rw, rh) -> i32` | Paints the image over part of the texture (x, y, rw, rh in ten-thousandths of its size), keeping the rest. Parts add up; clear removes them all. |
| `larp_texture_clear(path, index) -> i32` | Takes an override away and gives the original texels back. 1 if there was one. |
| `larp_texture_pick_start/range/answer/colours/left/stop` | The in-game texture finder (`tex pick`). |

`path:index` is the mip file's path hash (file record +0x24) and the texinfo's index in that file.
It comes from the game, so the same ID means the same texture on every runner. For example,
`d0078bc8:12116` is the farm billboard on Vodka and on Jaxe.

sixm.dll looks for `larp_texture_*` first, then the older `vodka_texture_*` names. The Vodka patch
exports both, so older sixm.dll test builds still work there.

## Variables

`LARP_TEXTURE_TINT` and `LARP_TEXTURE_TINT_MIN` (the start-time rules: colour, label, image). Where
unset, the runner's own name is read: `VODKA_TEXTURE_TINT`, `JAXE_TEXTURE_TINT`.

## The files

The same in every runner (only formatting differs):

- `crates/<runner>-gpu/src/tint.rs`: rules, live overrides, the pick, the BC1/BC3/BC7/RGBA encoder.
  One line differs: `const RUNNER: &str = "VODKA"` (or `"JAXE"`).
- `apps/<runner>/src/texture_api.rs`: the exports. One line differs: `use larp_gpu as gpu;`
  (or `use jaxe_gpu as gpu;`).

Small hooks, per runner:

| Where | What |
|---|---|
| `apps/<runner>/build.rs` | `/EXPORT:larp_texture_*` link lines. |
| `apps/<runner>/src/main.rs` | `mod texture_api;` |
| `<gpu>/src/lib.rs` | `mod tint;` and its `pub use`. |
| `<gpu>/src/texevents.rs` | `Hosted::twin()`: a texture of the same description, for the copy aside. |
| `<gpu>/src/mips.rs` `landed` | Take `tint::colour(content, texinfo)` with the change and pass it to the detile. |
| `<gpu>/src/mips.rs` `detile` | Becomes `detile_tinted(.., tint)`: after each piece is detiled, `tint::fill` paints it. |
| `<gpu>/src/mips.rs` (new) | `repaint`, `repaint_many`, `repaint_new`, `restore`, `restore_many`, `shown_now`, copies aside (`BACKUPS`, `TWINS`), `source_of`, `painted`. |
| `<gpu>/src/mips.rs` `Op::UploadAt` + `paint_regions` | A region paint: an upload into a part of each level (`CopyTextureRegion` at x, y). `host.rs` records it next to `Op::Upload`. |
| `<gpu>/src/mips.rs` `complete` | A copy out of a painted texture reads its copy aside (`source_of`). |
| Runners that move textures between heaps | Leave a painted one where it is (`painted`), and copy from `source_of`. Vodka: `mips/maintenance.rs`. Jaxe has no such move. |

Vodka only, for now (probes used to find billboard art, not needed for override): loaded textures
(`publish_loaded_detile`), placed and title-filled textures (`texevents.rs`), GPU-copied textures
(`list.rs`), the draw-side view swap (`descriptor/host.rs`) and `VODKA_WARM_AS_EXE`.

## Porting to another larp fork

1. Check it has larp's `mips.rs` with `Content { path, index }`, `landed`, `detile`, `complete`,
   `Op::Upload`/`Op::Copy`, `queue`, `footprint`, and `texevents::upload_memory`. If it has, the port
   is the table above.
2. Copy `tint.rs` and `texture_api.rs`, change the one line in each.
3. Apply the hooks. Where the fork has a GPU detile path (Vodka's `gpu` flag), switch it off for a
   tinted read, since the paint is written on the CPU side.
4. If its handles sit under a `Mutex` rather than an `RwLock`, add a small `with_mips_read` over
   the lock (as the Jaxe patch does).
5. Check it builds, then test in game: `tex replace d0078bc8:12116 <image.bmp>`, `tex clear`, and a
   `tex pick`.

## Status

- Vodka v17 (this patch): v16 plus the neutral names. v16 was being built for a game test (2026-12-15).
  v17's rename has only been compile-checked here.
- Jaxe: built on a test PC (NVIDIA) and tested in game on 2026-12-15: `tex replace` of both farm-sign IDs worked
  (2 textures repainted each). One GPU device-removed crash (0x887A0004) in that session, not tied to a texture
  command yet. Region paint (v18) added afterwards, compile-checked only.
- Neither runner's maintainers have been asked yet.
