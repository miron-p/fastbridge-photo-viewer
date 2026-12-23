# Run from a host PowerShell session before each paired speed measurement.
$ErrorActionPreference = 'Stop'
$busy = $false
$startCpu = @{}
Get-Process | ForEach-Object { $startCpu[$_.Id] = $_.CPU }
$timer = [Diagnostics.Stopwatch]::StartNew()
$measurements = @(Get-Counter '\Processor(_Total)\% Processor Time','\PhysicalDisk(_Total)\% Disk Time' -SampleInterval 1 -MaxSamples 15)
$elapsed = $timer.Elapsed.TotalSeconds
$cores = [Environment]::ProcessorCount
Get-Process | Where-Object { $null -ne $startCpu[$_.Id] -and $null -ne $_.CPU } |
    Select-Object Name, Id, @{Name='HostCpuPercent';Expression={[math]::Round(100 * ($_.CPU - $startCpu[$_.Id]) / ($cores * $elapsed), 2)}} |
    Sort-Object HostCpuPercent -Descending | Select-Object -First 5 | Format-Table
foreach ($index in 0,1) {
    $values = @($measurements | ForEach-Object { $_.CounterSamples[$index].CookedValue })
    if ($values.Count -ne 15 -or $null -in $values) { throw 'Incomplete telemetry' }
    $stats = $values | Measure-Object -Average -Maximum
    Write-Output ('{0} mean {1:N1}% peak {2:N1}%' -f @('CPU','Disk')[$index],$stats.Average,$stats.Maximum)
    if ($stats.Average -gt 5 -or $stats.Maximum -gt 10) { $busy = $true }
}
if ($busy) { throw 'Busy host. Defer the speed benchmark.' }
Write-Output 'Idle precheck passed. Monitor competing activity during the trial.'
