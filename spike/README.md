Spike files, not for upstream. See [TEXTURE-OVERRIDE.md](TEXTURE-OVERRIDE.md) for the
runner patch that lets sixm.dll replace a texture live (`tex replace`, `tex clear`, `tex pick`).

- `vodka-texture-tint.patch`: for skuza-oss/vodka v0.7.5 (926b76c). Apply with `git apply` on a
  clean 926b76c. Also has `VODKA_WARM_AS_EXE` (test plumbing) and the probes of other texture paths.
- `jaxe-texture-override.patch`: for JaxeMaster/Jaxe v2026.12.15.1 (6734fc4). Apply with
  `git apply` on a clean 6734fc4. Streamed textures only.
