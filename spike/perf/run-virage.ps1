# Run VIrage on each Vodka build, taking turns (A, B, C, A, B, C, ...) so drift over the
# session hits every build the same. Each run also logs RAM/VRAM with perf-watch.ps1.
# Runs:   F:\SixM\virage\runs\<label>[-paintN]\<run folder>\  (run.json, presents.csv, ...)
# Memory: F:\SixM\perf\<label>[-paintN]-<n>-<time>.csv  (+ .log with the summary)
# Don't touch the PC while a run measures. -WhatIf prints the commands only.
param(
    [int]$Runs = 3,
    [string]$Track = 'virage-reference',
    # Paint this many textures by itself (bench builds only; the base build runs unpainted).
    [int]$Paint = 0,
    [string[]]$Python = @('py', '-3.14'),
    [switch]$WhatIf
)
$ErrorActionPreference = 'Stop'
$virage = 'F:\SixM\virage'
$src = "$virage\src"
$ports = 'F:\SixM\bench\ports'
$perf = $PSScriptRoot
$game = 'F:\Grand Theft Auto VI\game\game_scarlett_master.exe'
$labels = if ($Paint -gt 0) { 'vodka-base077', 'vodka-bench077', 'vodka-bench077-np' }
          else { 'vodka-base077', 'vodka-pr077' }
$tag = if ($Paint -gt 0) { "-paint$Paint" } else { '' }
$setVars = 'LARP_NO_MODS', 'LARP_TEXTURE_BENCH'

function Quote([string]$s) { if ($s -match '\s') { "`"$s`"" } else { $s } }

foreach ($label in $labels) {
    if (-not (Test-Path "$ports\$label\vodka.exe")) { throw "missing $ports\$label\vodka.exe" }
}
if (-not (Test-Path "$virage\tools\virage.dll")) { throw "missing $virage\tools\virage.dll (prepare_tools.py)" }

try {
    foreach ($i in 1..$Runs) {
        foreach ($label in $labels) {
            $name = "$label$tag"
            $exe = "$ports\$label\vodka.exe"
            $runsDir = "$virage\runs\$name"
            $cache = "$virage\cache\$label"
            $paintThis = $Paint -gt 0 -and $label -like 'vodka-bench*'
            $a = @("$src\record.py", '--track', $Track,
                   '--executable', $exe, '--game', $game,
                   '--tools', "$virage\tools", '--runs', $runsDir, '--cache', $cache,
                   '--env-prefix', 'LARP_', '--env-prefix', 'VICTORY_',
                   '--load-dlls-env', 'LARP_LOAD_DLLS', '--load-dlls-env', 'VICTORY_LOAD_DLLS')
            $envText = 'LARP_NO_MODS=1' + $(if ($paintThis) { " LARP_TEXTURE_BENCH=$Paint" } else { '' })
            $argLine = (@($Python | Select-Object -Skip 1) + $a | ForEach-Object { Quote $_ }) -join ' '
            Write-Host "run $i/$Runs  $name  $(Get-Date -Format HH:mm)"
            if ($WhatIf) {
                Write-Host "  env: $envText"
                Write-Host "  cmd: $($Python[0]) $argLine"
                Write-Host "  perf: perf-watch.ps1 -Name vodka -Label $name-$i (once vodka.exe runs)"
                continue
            }
            if (Get-Process vodka -ErrorAction SilentlyContinue) { throw 'vodka.exe is already running; close it first.' }
            New-Item -ItemType Directory -Force $runsDir, $cache | Out-Null
            $env:LARP_NO_MODS = '1'
            if ($paintThis) { $env:LARP_TEXTURE_BENCH = "$Paint" } else { Remove-Item Env:LARP_TEXTURE_BENCH -ErrorAction SilentlyContinue }

            # RAM/VRAM logger: waits for vodka.exe, then logs until it exits.
            $watch = Start-Job -ArgumentList $perf, "$name-$i" -ScriptBlock {
                param($perf, $label)
                $deadline = (Get-Date).AddMinutes(20)
                while (-not (Get-Process vodka -ErrorAction SilentlyContinue)) {
                    if ((Get-Date) -gt $deadline) { return 'vodka.exe never started' }
                    Start-Sleep -Seconds 1
                }
                & "$perf\perf-watch.ps1" -Name vodka -Label $label -Minutes 90 *>&1 | Out-String
            }
            $p = Start-Process -FilePath $Python[0] -ArgumentList $argLine -WorkingDirectory $src -NoNewWindow -PassThru -Wait
            Write-Host "  record.py exit $($p.ExitCode)"
            # perf-watch stops by itself when vodka.exe exits; give it a moment for its summary.
            if (-not (Wait-Job $watch -Timeout 60)) { Stop-Job $watch }
            $log = Join-Path $perf ("{0}-{1}-{2}.log" -f $name, $i, (Get-Date -Format 'yyyyMMdd-HHmmss'))
            Receive-Job $watch -ErrorAction SilentlyContinue | Out-String | Set-Content $log
            Remove-Job $watch -Force
        }
    }
}
finally {
    foreach ($v in $setVars) { Remove-Item "Env:$v" -ErrorAction SilentlyContinue }
}
Write-Host "done. Runs: $virage\runs\<label>$tag\   Memory: $perf\<label>$tag-<n>-*.csv / .log"
