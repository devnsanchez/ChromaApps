$ErrorActionPreference='Stop'
$root=(Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$exe=Join-Path $root 'target\release\RustCoreChroma.exe'
$job=Start-Process -FilePath $exe -ArgumentList '--bench' -WindowStyle Hidden -PassThru
$clock=[Diagnostics.Stopwatch]::StartNew()
$cores=[Environment]::ProcessorCount
$observations=@()
$previous=@{}
while(!$job.HasExited -and $clock.Elapsed.TotalSeconds -lt 52){
 Start-Sleep -Seconds 2
 $snapshot=Get-CimInstance Win32_Process -Property ProcessId,ParentProcessId,Name,WorkingSetSize,PrivatePageCount,KernelModeTime,UserModeTime
 $ids=@($job.Id)
 for($i=0;$i -lt 4;$i++){ $ids+=@($snapshot | Where-Object { $_.ParentProcessId -in $ids -and $_.ProcessId -notin $ids }|Select-Object -ExpandProperty ProcessId) }
 $now=$clock.Elapsed.TotalSeconds
 $groups=@{Chroma=@($snapshot |Where-Object {$_.ProcessId -in $ids});CAM=@($snapshot|Where-Object {$_.Name -in 'NZXT CAM.exe','cam_helper.exe'});ASUS=@($snapshot|Where-Object {$_.Name -match '^(AsusFanControlService|ArmouryCrate.*|LightingService)\.exe$'})}
 foreach($key in $groups.Keys){
   $list=$groups[$key]; if(!$list.Count){continue}
   $cpu=0.0;$priv=0.0;$resident=0.0
   foreach($pr in $list){
    $tick=([double]$pr.KernelModeTime+[double]$pr.UserModeTime)/1e7
    $old=$previous[$pr.ProcessId]
    if($old){$cpu+=100*($tick-$old.ticks)/(($now-$old.time)*$cores)}
    $previous[$pr.ProcessId]=@{time=$now;ticks=$tick}
    $priv+=$pr.PrivatePageCount/1MB;$resident+=$pr.WorkingSetSize/1MB
   }
   if($now -gt 4 -and $now -lt 42){
    $observations+=[pscustomobject]@{sec=[math]::Round($now,1);group=$key;phase=$(if($now -lt 16){'Repos'}elseif($now -lt 18){'Transition'}elseif($now -lt 31){'Animation'}elseif($now -lt 33){'Transition'}else{'Masque'});cpu=[math]::Round($cpu,3);privateMiB=[math]::Round($priv,1);workingSetMiB=[math]::Round($resident,1);processes=$list.Count}
   }
 }
}
$null=$job.WaitForExit(16000)
$folder=Join-Path $root 'evidence'
$null=New-Item -ItemType Directory -Force -Path $folder
$observations|ConvertTo-Json | Set-Content -LiteralPath (Join-Path $folder 'perf.json') -Encoding utf8
$observations|Where-Object phase -ne Transition|Group-Object group,phase|ForEach-Object {[pscustomobject]@{group=$_.Name;count=$_.Count;cpu=[math]::Round(($_.Group|Measure-Object -Average cpu).Average,2);privateMiB=[math]::Round(($_.Group|Measure-Object -Average privateMiB).Average,1)}}|Format-Table -AutoSize
Get-Content -LiteralPath "$env:LOCALAPPDATA\RustCore Chroma\bench.json"
