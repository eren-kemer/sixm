Spike files, not for upstream. See [TEXTURE-OVERRIDE.md](TEXTURE-OVERRIDE.md) for the runner patch
that lets a native mod replace a texture live (sixm.dll's `tex replace`, `tex clear`, `tex pick`).

- `vodka-texture-override.patch`: for skuza-oss/vodka v0.7.5 (926b76c). The PR candidate.
- `jaxe-texture-override.patch`: for JaxeMaster/Jaxe v2026.12.15.1 (6734fc4). The PR candidate.
- `vodka-texture-tint.patch`: the older debug build for Vodka (export version 1, the pick inside
  the runner, `LARP_TEXTURE_TINT` rules, labels and probes of other texture paths). Kept for
  research; sixm.dll from this branch no longer talks to it.

Apply each with `git apply` on a clean checkout of the commit named.
