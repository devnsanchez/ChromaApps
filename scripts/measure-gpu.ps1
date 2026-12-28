# Mesure indépendante de la charge GPU par moteur Windows, fenêtre masquée.
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$exe = Join-Path $root 'dist\RustCoreChroma.exe'
$job = Start-Process -FilePath $exe -ArgumentList '--bench' -WindowStyle Hidden -PassThru
$clock = [Diagnostics.Stopwatch]::StartNew()
$previous = @{}
$rows = @()
while (!$job.HasExited -and $clock.Elapsed.TotalSeconds -lt 43) {
    Start-Sleep -Milliseconds 1500
    $snapshot = Get-CimInstance Win32_Process -Property ProcessId,ParentProcessId,Name
    $ids = @($job.Id)
    for ($i=0; $i -lt 4; $i++) {
        $ids += @($snapshot | Where-Object { $_.ParentProcessId -in $ids -and $_.ProcessId -notin $ids } | Select-Object -ExpandProperty ProcessId)
    }
    $owner = @{}
    foreach ($pr in $snapshot) {
        if ($pr.ProcessId -in $ids) { $owner[[int]$pr.ProcessId] = 'Chroma' }
        elseif ($pr.Name -in 'NZXT CAM.exe','cam_helper.exe') { $owner[[int]$pr.ProcessId] = 'CAM' }
        elseif ($pr.Name -match '^(AsusFanControlService|ArmouryCrate.*|LightingService)\.exe$') { $owner[[int]$pr.ProcessId] = 'ASUS' }
    }
    $engines = Get-CimInstance -ClassName Win32_PerfRawData_GPUPerformanceCounters_GPUEngine -Property Name,RunningTime,Timestamp_Sys100NS
    $now = $clock.Elapsed.TotalSeconds
    $phase = if ($now -lt 4) {'Transition'} elseif ($now -lt 16) {'Repos'} elseif ($now -lt 19) {'Transition'} elseif ($now -lt 31) {'Animation'} elseif ($now -lt 34) {'Transition'} elseif ($now -lt 42) {'Masque'} else {'Transition'}
    $usage = @{}
    $next = @{}
    foreach ($engine in $engines) {
        if ($engine.Name -notmatch '^pid_(\d+)_(.+_engtype_.+)$') { continue }
        $group = $owner[[int]$Matches[1]]
        if (!$group) { continue }
        $key = $Matches[2]
        $next[$engine.Name] = $engine
        $old = $previous[$engine.Name]
        if (!$old -or $engine.Timestamp_Sys100NS -le $old.Timestamp_Sys100NS -or $engine.RunningTime -lt $old.RunningTime) { continue }
        if (!$usage.ContainsKey($group)) { $usage[$group] = @{} }
        $usage[$group][$key] += 100.0 * ($engine.RunningTime - $old.RunningTime) / ($engine.Timestamp_Sys100NS - $old.Timestamp_Sys100NS)
    }
    $previous = $next
    if ($phase -eq 'Transition') { continue }
    foreach ($group in $usage.Keys) {
        $busy = $usage[$group].GetEnumerator() | Sort-Object Value -Descending | Select-Object -First 1
        $rows += [pscustomobject]@{sec=[math]::Round($now,1);group=$group;phase=$phase;gpuBusy=[math]::Round($busy.Value,4);engine=if($busy.Value -gt 0){($busy.Key -split '_engtype_')[-1]}else{'—'}}
    }
}
$null = $job.WaitForExit(16000)
$folder = Join-Path $root 'evidence'
$null = New-Item -ItemType Directory -Force -Path $folder
$rows | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $folder 'perf-gpu.json') -Encoding utf8
$rows | Group-Object group,phase | ForEach-Object {
    [pscustomobject]@{group=$_.Name;count=$_.Count;gpuAverage=[math]::Round(($_.Group|Measure-Object -Average gpuBusy).Average,3);gpuMax=[math]::Round(($_.Group|Measure-Object -Maximum gpuBusy).Maximum,3)}
} | Format-Table -AutoSize
Get-Content -LiteralPath "$env:LOCALAPPDATA\RustCore Chroma\bench.json"
