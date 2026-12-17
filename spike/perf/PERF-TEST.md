# Texture override: performance and leak check

Two parts. Part 1 shows the patch costs no frames (GTAVI-Bench, repeatable, mods off). Part 2 shows
painted textures don't leak memory (one long session with the logger, mods on).

## Builds

| Label | What it is |
|---|---|
| `vodka-base076` / `jaxe-base1215` | no texture API at all (baseline) |
| `vodka-pr2` / `jaxe-pr3` | the PR: texture API with the VRAM fix |
| `vodka-pr` / `jaxe-base` | texture API without the VRAM fix (current Jaxe release) |
| `vodka-base077` / `vodka-pr077` | Vodka v0.7.7 without / with the PR (rebased, test branch) |
| `vodka-bench077` / `vodka-bench077-np` | v0.7.7 PR + self-painting, with / without the VRAM fix |
| `jaxe-1217` / `jaxe-1217-bench` / `jaxe-1217-bench-np` | Jaxe 2026.12.17.1 (ships the API and the VRAM fix) / + self-painting / + self-painting without the fix |
| `vodka-bench` / `jaxe-bench` (+ `-noprune`) | (older, 0.7.6 / Jaxe 12.16) 0.7.6 / Jaxe PR + self-painting, with / without the fix |

Bench copies of each live in `F:\SixM\bench\ports\<label>\` (no mods folder).

## Part 1: frame times (GTAVI-Bench, about 6 min per run)

1. Close other heavy programs. Open PowerShell in `F:\SixM\perf`.
2. `.\run-bench.ps1 -Runner vodka` runs all three Vodka builds, three times each, taking turns.
   `.\run-bench.ps1 -Runner jaxe` does Jaxe. On Jaxe, A on the title screen is pressed by Jaxe's own input script (`jaxe-press-a.txt`).
3. Don't touch mouse or keyboard while a run measures. Each run starts and closes the game itself.
4. Reports: `F:\SixM\bench\results\<label>\<run>\*.html`. Send me the folders (or the `data\report.json`
   if kept) and I compare them with `GTAVI-Bench.exe compare`.

Shorter test: add `-Short` (4 of 10 scenes) or `-Runs 1`.

**With painted textures:** add `-Paint 200`. It runs the baseline against two test-only builds
(`vodka-bench` = the PR + self-painting, `vodka-bench-noprune` = the same without the VRAM fix; Jaxe the
same). They paint up to 200 streamed textures (128-512 px) magenta by themselves, so expect pink
patches in the report pictures. Results go to `results\<label>-paint200\`. The baseline ignores it.

## Vodka: VIrage (the benchmark Vodka's maintainers use, about 11 min per run)

Vodka is measured with VIrage on v0.7.7; Jaxe stays on GTAVI-Bench (`run-bench.ps1 -Runner jaxe`).
VIrage is built from source in `F:\SixM\virage` (`tools\virage.dll` = the `fix/vodka-entry-gate`
build, which gets Vodka past the profile screen; `tools\virage-master.dll` = the plain one).

1. Close other heavy programs. Open PowerShell in `F:\SixM\perf`.
2. `.\run-virage.ps1` runs `vodka-base077` and `vodka-pr077`, three times each, taking turns.
   `.\run-virage.ps1 -Paint 200` runs `vodka-base077`, `vodka-bench077` and `vodka-bench077-np`; only
   the bench builds paint (`LARP_TEXTURE_BENCH=200`), expect magenta patches.
3. No key presses needed: VIrage skips the title screens and flies the camera over six zones
   (`-Track virage-reference`; `atlantic` is one 300 s route). Don't touch the PC while it measures.
4. Each run also logs RAM/VRAM with `perf-watch.ps1`: `F:\SixM\perf\<label>[-paint200]-<n>-*.csv` and
   a `.log` with the summary.
5. Results: `F:\SixM\virage\runs\<label>[-paint200]\<run>\` (`run.json`, `presents.csv`). Send me those
   folders.

The first run of each build fills its shader cache (`F:\SixM\virage\cache\<label>`) and stutters
more; compare runs 2 and 3. Mods stay off (`LARP_NO_MODS=1`), and every run uses its own empty data
folder, so your saves and settings aren't touched. `-WhatIf` prints the commands only.

## Part 2: memory with painted textures (one session, about 30 min per build)

Bench turns mods off and restarts the game every run, so it can't show a slow leak. For this, use the
real install with SixM loaded, one build at a time: `vodka-pr` then `vodka-pr2` (Jaxe: `jaxe-base` then
`jaxe-pr3`).

1. Start the game with that build, load in, wait 1 minute.
2. Start the logger: `F:\SixM\perf\perf-watch.ps1 -Name vodka -Label <label> -Minutes 30` (`-Name jaxe`).
3. Paint a few textures: `tex pick 128`, pick a colour, replace it with the test image. Do it 3 times.
4. Drive a route of about 5 minutes away and back, over and over, until the logger stops.
5. The summary prints `vram_mb` and `ram_mb` growth per 10 minutes. The PR build should level off; the
   build without the fix may keep climbing a little.

Optional frame times for Part 2: in an admin window,
`F:\SixM\perf\PresentMon.exe --process_name vodka.exe --output_file F:\SixM\perf\<label>-frames.csv --timed 1800 --terminate_after_timed --stop_existing_session`,
then `F:\SixM\perf\frametimes.ps1 F:\SixM\perf\<label>-frames.csv`.
