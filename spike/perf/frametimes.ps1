# Summarise a PresentMon CSV: average FPS, median, 99th percentile and worst frame time.
# PresentMon writes a point as decimal mark on every locale, so parse with InvariantCulture.
# Works with PresentMon 2.x (FrameTime / MsBetweenPresents) and 1.x (MsBetweenPresents) columns.
param([Parameter(Mandatory)][string]$Csv)
$rows = Import-Csv $Csv
if (-not $rows) { throw "no rows in $Csv" }
$col = @('FrameTime', 'MsBetweenPresents', 'MsBetweenDisplayChange') |
    Where-Object { $rows[0].PSObject.Properties.Name -contains $_ } | Select-Object -First 1
if (-not $col) { throw "no frame time column; columns: $($rows[0].PSObject.Properties.Name -join ', ')" }
$inv = [System.Globalization.CultureInfo]::InvariantCulture
$ms = $rows | ForEach-Object {
    $v = 0.0
    if ([double]::TryParse($_.$col, [System.Globalization.NumberStyles]::Float, $inv, [ref]$v) -and $v -gt 0) { $v }
} |
    Sort-Object
$n = $ms.Count
$avg = ($ms | Measure-Object -Average).Average
[pscustomobject]@{
    file      = Split-Path $Csv -Leaf
    column    = $col
    frames    = $n
    avg_fps   = [math]::Round(1000 / $avg, 1)
    median_ms = [math]::Round($ms[[int][math]::Floor(($n - 1) * 0.5)], 2)
    p99_ms    = [math]::Round($ms[[int][math]::Floor(($n - 1) * 0.99)], 2)
    worst_ms  = [math]::Round($ms[$n - 1], 2)
} | Format-List
