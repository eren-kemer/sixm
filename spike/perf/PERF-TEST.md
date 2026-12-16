# Texture override: memory and performance check

Goal: show that the patch (1) costs nothing when no mod uses it, (2) costs little while overrides are live,
and (3) doesn't leak: VRAM and RAM level off instead of climbing.

## Builds to compare (same game settings, same save, same route)

| Label | Exe | What it shows |
|---|---|---|
| `release` | the runner's own release exe, unpatched | baseline |
| `patched-idle` | the PR build, no `tex` command used | cost of just having the patch |
| `patched-tex` | the PR build, with overrides live | cost while painting |
| `old-noprune` | the build without the VRAM fix (`vodka-pr.exe` / `jaxe-pr2.exe`) | before/after for the VRAM fix |

## The route

Pick one drive of about 5 minutes that leaves an area and comes back (for example from the farm sign out to the
highway and back). Drive it twice per run (10 min). Keep the camera, weather and time of day the same.

## Each run

1. Start the game with that exe and load into the world. Wait 1 minute (start-up streaming).
2. In a second PowerShell window: `F:\SixM\perf\perf-watch.ps1 -Name vodka -Label <label> -Minutes 12`
   (`-Name jaxe` on Jaxe; `-Name` is the running exe's name without `.exe`).
   In a third window, as administrator, log frame times for the same 12 minutes:
   `F:\SixM\perf\PresentMon.exe --process_name vodka.exe --output_file F:\SixM\perf\<label>-frames.csv --timed 720 --terminate_after_timed --stop_existing_session`
3. For `patched-tex` and `old-noprune`: right after starting the logger, paint several textures
   (`tex pick 128`, then pick one colour and replace it with the test image; repeat to paint a few more).
   Leave them painted, don't `tex clear`.
4. Drive the route twice. The logger stops by itself and prints a summary.
5. Do each label 3 times; restart the game between runs.

## What to look at

- `vram_mb` and `ram_mb` **growth/10min**: `patched-tex` should be close to `release`. `old-noprune` is expected to
  grow more (painted textures it never gives back); the fixed build should not.
- `vram_mb` peak: the copies aside cost about the painted textures' own size, so a few signs is a few MB.
- `gpu3d_pct` average: should be the same within noise for all labels.
- Frame times: `F:\SixM\perf\frametimes.ps1 F:\SixM\perf\<label>-frames.csv` prints average FPS, median, 99th
  percentile and worst frame time. `patched-idle` and `patched-tex` should match `release` within noise. PresentMon
  is Intel's tool (MIT licence) from github.com/GameTechDev/PresentMon releases.

Send the summaries (or the CSVs) back and they go into the PR descriptions.
