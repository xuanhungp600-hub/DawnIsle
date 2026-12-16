#requires -Version 5.1
[CmdletBinding()]
param(
    [Parameter(Mandatory=$true)]
    [ValidateSet('Before','Running','Closed','Recovered','Rebooted','Moved')]
    [string]$Stage,
    [ValidatePattern('^[A-Fa-f0-9]{64}$')][string]$ExpectedConfigSha256,
    [ValidatePattern('^[A-Fa-f0-9]{64}$')][string]$ExpectedExeSha256,
    [switch]$CheckKnownLocations
)
. "$PSScriptRoot\VmCommon.ps1"
$ctx = Get-DawnContext
$items = @(Get-DawnProcesses $ctx.Exe)
$expectRunning = $Stage -eq 'Running'
$warnings = [Collections.Generic.List[string]]::new()
$observations = @(
    foreach ($proc in $items) {
        [pscustomobject]@{Id=$proc.Id; StartUtc=$proc.StartTime.ToUniversalTime().ToString('o'); Session=$proc.SessionId}
    }
)
if ($items.Count -ne [int]$expectRunning) { $warnings.Add('当前进程数与阶段预期不符。') }
$exeHash = Get-DawnHash $ctx.Exe
$cfgHash = $null
if ([IO.File]::Exists($ctx.Config)) { $cfgHash = Get-DawnHash $ctx.Config }
if ($ExpectedConfigSha256 -and $cfgHash -ne $ExpectedConfigSha256) { $warnings.Add('配置文件缺失或与给定摘要不同。') }
if ($ExpectedExeSha256 -and $exeHash -ne $ExpectedExeSha256) { $warnings.Add('程序与给定摘要不同。') }
$directories = [ordered]@{}
foreach ($name in 'Config','Data','Cache','Logs','Temp','Assets','Backup','Licenses') {
    $path = [IO.Path]::Combine($ctx.Root,$name)
    $directories[$name] = [IO.Directory]::Exists($path)
    if ($directories[$name]) { Assert-DawnLocalPath $path }
    else { $warnings.Add("未找到目录 $name") }
}

$marker = [IO.Path]::Combine($ctx.Root,'Data','restore.flag')
$pending = $false
if ([IO.File]::Exists($marker)) {
    Assert-DawnLocalPath $marker -File
    $pending = [IO.FileInfo]::new($marker).Length -gt 0
    if ($pending -and -not $expectRunning) { $warnings.Add('检测到非空恢复标记，请核对主任务栏状态。') }
}
$knownPaths = $null
$runValues = $null
if ($CheckKnownLocations) {
    # 只检查固定路径是否存在，不枚举目录内容，仅读取同名值是否存在，报告不保存值内容。
    $knownPaths = [ordered]@{}
    $testTargets = @{
        APPDATA=$env:APPDATA; LOCALAPPDATA=$env:LOCALAPPDATA; USERPROFILE=$env:USERPROFILE
        TEMP=$env:TEMP; ProgramData=$env:ProgramData
    }
    foreach ($loc in $testTargets.Keys) {
        foreach ($app in 'DawnIsle') {
            $tail = $app
            if ($loc -eq 'USERPROFILE') { $tail = '.' + $app.ToLowerInvariant() }
            $key = "%$loc%\$tail"
            if (-not $testTargets[$loc]) { $knownPaths[$key]=$null; continue }
            $target = [IO.Path]::Combine($testTargets[$loc],$tail)
            try {
                $null = [IO.File]::GetAttributes($target)
                $knownPaths[$key] = $true
            }
            catch [IO.FileNotFoundException] { $knownPaths[$key] = $false }
            catch [IO.DirectoryNotFoundException] { $knownPaths[$key] = $false }
            catch { $knownPaths[$key] = $null }
        }
    }
    $runValues = [ordered]@{}
    foreach ($hive in 'CurrentUser','LocalMachine') {
        foreach ($branch in 'Run','RunOnce') {
            foreach ($name in 'DawnIsle','DawnIsle · 晨屿') {
                $label = "$hive\$branch\$name"
                $k = $null
                try {
                    $k = [Microsoft.Win32.Registry]::$hive.OpenSubKey("Software\Microsoft\Windows\CurrentVersion\$branch",$false)
                    if ($null -eq $k) { $runValues[$label]=$false }
                    else {
                        $runValues[$label] = $null -ne $k.GetValue($name,$null,[Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
                    }
                } catch [IO.IOException] { $runValues[$label] = $null }
                catch { $runValues[$label] = $null }
                finally { if ($k) { $k.Dispose() } }
            }
        }
    }
}
$os = Get-CimInstance -ClassName Win32_OperatingSystem -Property Version,BuildNumber,LastBootUpTime
$report = [ordered]@{
    Schema='DawnIsleVM-State-1'; Stage=$Stage; Time=[DateTimeOffset]::Now.ToString('o')
    WindowsVersion=$os.Version; Build=$os.BuildNumber; BootUtc=$os.LastBootUpTime.ToUniversalTime().ToString('o')
    RootDrive=[IO.Path]::GetPathRoot($ctx.Root); ExeSha256=$exeHash; ConfigSha256=$cfgHash
    ExpectedConfigSha256=$ExpectedConfigSha256; ExpectedExeSha256=$ExpectedExeSha256
    ExpectedRunning=$expectRunning; Processes=$observations; Directories=$directories
    NonemptyRecoveryMarker=$pending; ConfigFlags=(Get-DawnFlags $ctx.Config)
    KnownPaths=$knownPaths; NamedRunValues=$runValues; Observations=$warnings
    Scope='仅为当前时点的观测。未测试任务栏可见性、重启真实性、所有自启动入口、所有外部读写或网络。'
}
Save-DawnReport $ctx.Reports state $report
Write-Host "EXE SHA-256 $exeHash"
Write-Host "配置 SHA-256 $cfgHash"
foreach ($message in $warnings) { Write-Warning $message }
if ($warnings.Count) { exit 2 }
