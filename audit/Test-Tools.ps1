# PowerShell 5.1+ offline self-test. Never starts a desktop process.
$ErrorActionPreference='Stop'
$dir=Join-Path $PSScriptRoot 'VM'
foreach($script in Get-ChildItem -LiteralPath $dir -Filter '*.ps1') {
    $tokens=$null; $errors=$null
    [void][System.Management.Automation.Language.Parser]::ParseFile($script.FullName,[ref]$tokens,[ref]$errors)
    if($errors.Count){throw $errors[0]}
    Write-Output "parse $($script.Name) OK"
}
. "$dir\VmCommon.ps1"
. "$dir\ProcmonRules.ps1"
$root='E:\Sample DawnIsle'
$cases=@(
 @('WriteFile',"$root\Config\settings.ini",'InsideLexical',''),
 @('WriteFile',"$root-old\Config\a",'OutsideLexical','ReviewWrite'),
 @('WriteFile',"$root\..\out.txt",'OutsideLexical','ReviewWrite'),
 @('CreateFile','\\server\abc\out','Unresolved','ReviewWrite'),
 @('RegSetValue','HKCU\Software\Test\Run\DawnIsle','NotFile','StartupHint'),
 @('TCP Connect','127.0.0.1:443','NotFile','Network'),
 @('Process Create','sample.exe','NotFile','Process'),
 @('ReadFile','C:\Mock\Documents\demo','OutsideLexical','PrivatePathHint'),
 @('SetRenameInformationFile',"$root\Temp\1",'InsideLexical','RedirectOrControl')
)
foreach($case in $cases){
    $r=Get-DawnReview ([pscustomobject]@{PID=333;Operation=$case[0];Path=$case[1];Detail='';Result='SUCCESS'}) $root 1
    if ($r.Scope -ne $case[2] -or ($case[3] -and $r.Reasons -notcontains $case[3]) -or (!$case[3] -and $r.Reasons.Count)) {throw "classification error $case"}
}
Write-Output "$($cases.Count) synthetic classification cases OK"
$rows=@(foreach($n in 0,2,4) {
    [pscustomobject]@{CpuPct=$n;WorkingMiB=42;PrivateMiB=7;Threads=2;Handles=21;IoReadBps=0;IoWriteBps=0;GpuBusiestEnginePct=$null;GpuMemory=@()}
})
$s=Get-DawnSummary $rows
$d=Get-DawnDelta $s $s
if($s.CpuPct.Mean -ne 2 -or $s.GpuBusiestEnginePct.Count -ne 0 -or $null -ne $d.GpuBusiestEnginePct -or $d.WorkingMiB -ne 0){throw 'null or delta error'}
Write-Output "synthetic missing GPU, zero CPU and DWM delta OK"
Write-Output "PowerShell $($PSVersionTable.PSVersion)"