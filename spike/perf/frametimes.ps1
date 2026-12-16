# Summarise a PresentMon CSV: average FPS, median, 99th percentile and worst frame time.
# Works with PresentMon 2.x (FrameTime / MsBetweenPresents) and 1.x (MsBetweenPresents) columns.
param([Parameter(Mandatory)][string]$Csv)
$rows = Import-Csv $Csv
if (-not $rows) { throw "no rows in $Csv" }
$col = @('FrameTime', 'MsBetweenPresents', 'MsBetweenDisplayChange') |
    Where-Object { $rows[0].PSObject.Properties.Name -contains $_ } | Select-Object -First 1
if (-not $col) { throw "no frame time column; columns: $($rows[0].PSObject.Properties.Name -join ', ')" }
$ms = $rows | ForEach-Object { $v = 0.0; if ([double]::TryParse($_.$col, [ref]$v) -and $v -gt 0) { $v } } |
    Sort-Object
$n = $ms.Count
$avg = ($ms | Measure-Object -Average).Average
[pscustomobject]@{
    file      = Split-Path $Csv -Leaf
    column    = $col
    frames    = $n
    avg_fps   = [math]::Round(1000 / $avg, 1)
    median_ms = [math]::Round($ms[[int]($n * 0.5)], 2)
    p99_ms    = [math]::Round($ms[[math]::Min($n - 1, [int]($n * 0.99))], 2)
    worst_ms  = [math]::Round($ms[$n - 1], 2)
} | Format-List
