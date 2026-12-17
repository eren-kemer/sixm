# Run GTAVI-Bench on each build of one runner, taking turns (base, PR, base, PR, ...) so drift
# over the evening hits every build the same. Results go to F:\SixM\bench\results\<label>\.
# Jaxe presses A on the title screen through JAXE_INPUT_SCRIPT (jaxe-press-a.txt). Don't touch the PC while a run measures.
param(
    [Parameter(Mandatory)][ValidateSet('vodka', 'jaxe')][string]$Runner,
    [int]$Runs = 3,
    [string]$Preset = 'series-x-default',
    [switch]$Short,
    # Paint this many textures by itself (test builds vodka-bench*/jaxe-bench* only; others ignore it).
    [int]$Paint = 0
)
$bench = 'F:\SixM\bench'
$game = 'F:\Grand Theft Auto VI\game'
$labels = if ($Paint -gt 0) {
    if ($Runner -eq 'vodka') { 'vodka-base076', 'vodka-bench', 'vodka-bench-noprune' }
    else { 'jaxe-1217', 'jaxe-1217-bench', 'jaxe-1217-bench-np' }
} elseif ($Runner -eq 'vodka') { 'vodka-base076', 'vodka-pr2', 'vodka-pr' }
else { 'jaxe-1217' }  # Jaxe 2026.12.17.1 already ships the API and the VRAM fix
$tag = if ($Paint -gt 0) { "-paint$Paint" } else { '' }
foreach ($i in 1..$Runs) {
    foreach ($label in $labels) {
        $out = Join-Path $bench "results\$label$tag"
        New-Item -ItemType Directory -Force $out | Out-Null
        $a = @('launch', '--layer', (Join-Path $bench "ports\$label"), '--game', "`"$game`"",
               '--preset', $Preset, '--warm-then-run', '--output', $out, '--run')
        if ($Short) { $a += '--short' }
        # Jaxe: its own scripted pad presses A on the title screen (Bench has no key file for it).
        if ($Runner -eq 'jaxe') { $a += @('--port-env', "JAXE_INPUT_SCRIPT=$PSScriptRoot\jaxe-press-a.txt") }
        if ($Paint -gt 0) { $a += @('--port-env', "$($Runner.ToUpper() -replace 'VODKA','LARP')_TEXTURE_BENCH=$Paint") }
        Write-Host "run $i/$Runs  $label  $(Get-Date -Format HH:mm)"
        Start-Process -Wait -NoNewWindow (Join-Path $bench 'GTAVI-Bench.exe') -ArgumentList $a
    }
}
Write-Host "done. Reports: $bench\results\<label>\<run folder>\*.html"
