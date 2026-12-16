<#
perf-watch.ps1: logs a runner's memory (RAM and VRAM) and GPU load while you play, so runs can be compared.

Usage (start the game first, then in another PowerShell window):
  .\perf-watch.ps1 -Name jaxe  -Label patched-tex -Minutes 15
  .\perf-watch.ps1 -Name vodka -Label release     -Minutes 15

Writes <Label>-<time>.csv next to this script and prints a summary at the end (or on Ctrl+C):
start, end, peak and growth per 10 minutes for each column.

Columns:
  ram_mb      private memory of the process (what it has allocated)
  ws_mb       working set (RAM it uses right now)
  vram_mb     dedicated GPU memory the process uses (Windows "GPU Process Memory" counter)
  shared_mb   shared GPU memory (system RAM used by the GPU for it)
  gpu3d_pct   3D engine load for the process
  handles, threads
Only reads Windows counters; it changes nothing.
#>
param(
    [Parameter(Mandatory)] [string] $Name,
    [string] $Label = 'run',
    [double] $Minutes = 15,
    [double] $Interval = 2
)

$ErrorActionPreference = 'Stop'
$proc = Get-Process -Name $Name -ErrorAction SilentlyContinue | Sort-Object StartTime -Descending | Select-Object -First 1
if (-not $proc) { throw "No running process named '$Name' (start the game first; try 'vodka' or 'jaxe')." }
$procId = $proc.Id
$out = Join-Path $PSScriptRoot ("{0}-{1}.csv" -f $Label, (Get-Date -Format 'yyyyMMdd-HHmmss'))
Write-Host "Watching $Name (pid $procId) for $Minutes min, every $Interval s -> $out"
Write-Host "Ctrl+C stops early; the summary still prints."

$counters = @(
    "\GPU Process Memory(pid_${procId}_*)\Dedicated Usage",
    "\GPU Process Memory(pid_${procId}_*)\Shared Usage",
    "\GPU Engine(pid_${procId}_*engtype_3D)\Utilization Percentage"
)
$rows = New-Object System.Collections.Generic.List[object]
$t0 = Get-Date
$end = $t0.AddMinutes($Minutes)

function Sum-Counter($samples, $pattern) {
    $s = $samples | Where-Object { $_.Path -like $pattern } | Measure-Object -Property CookedValue -Sum
    if ($s.Count -eq 0) { return 0 } else { return $s.Sum }
}

try {
    while ((Get-Date) -lt $end) {
        $p = Get-Process -Id $procId -ErrorAction SilentlyContinue
        if (-not $p) { Write-Host 'The process ended.'; break }
        $samples = (Get-Counter -Counter $counters -ErrorAction SilentlyContinue).CounterSamples
        $row = [pscustomobject]@{
            t_s       = [math]::Round(((Get-Date) - $t0).TotalSeconds, 1)
            ram_mb    = [math]::Round($p.PrivateMemorySize64 / 1MB, 1)
            ws_mb     = [math]::Round($p.WorkingSet64 / 1MB, 1)
            vram_mb   = [math]::Round((Sum-Counter $samples '*dedicated usage') / 1MB, 1)
            shared_mb = [math]::Round((Sum-Counter $samples '*shared usage') / 1MB, 1)
            gpu3d_pct = [math]::Round((Sum-Counter $samples '*utilization percentage'), 1)
            handles   = $p.HandleCount
            threads   = $p.Threads.Count
        }
        $rows.Add($row)
        $row | Export-Csv -Path $out -Append -NoTypeInformation
        Write-Host ("{0,7}s  ram {1,8} MB  vram {2,8} MB  shared {3,7} MB  gpu {4,5}%" -f $row.t_s, $row.ram_mb, $row.vram_mb, $row.shared_mb, $row.gpu3d_pct)
        Start-Sleep -Seconds $Interval
    }
}
finally {
    if ($rows.Count -ge 2) {
        $first = $rows[0]; $last = $rows[$rows.Count - 1]
        $span = [math]::Max(1, $last.t_s - $first.t_s)
        Write-Host ''
        Write-Host ("Summary: {0}, {1} samples over {2:N1} min" -f $Label, $rows.Count, ($span / 60))
        foreach ($c in 'ram_mb', 'ws_mb', 'vram_mb', 'shared_mb', 'gpu3d_pct', 'handles', 'threads') {
            $vals = $rows | ForEach-Object { [double]$_.$c }
            $peak = ($vals | Measure-Object -Maximum).Maximum
            $avg = ($vals | Measure-Object -Average).Average
            $per10 = ($last.$c - $first.$c) / $span * 600
            Write-Host ("  {0,-10} start {1,9:N1}  end {2,9:N1}  peak {3,9:N1}  avg {4,9:N1}  growth/10min {5,8:N1}" -f $c, $first.$c, $last.$c, $peak, $avg, $per10)
        }
    }
}
