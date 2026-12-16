#requires -Version 5.1
[CmdletBinding()]
param(
    [Parameter(Mandatory=$true)]
    [ValidateSet('Baseline','Idle','Interactive','Game','Wallpaper','LongRun')]
    [string]$Scene,
    [ValidateSet('Minimal','Balanced','Full','Game')]
    [string]$Mode,
    [ValidateRange(3,3600)][int]$Count = 15,
    [ValidateRange(1,120)][int]$Interval = 2,
    [string]$BaselineFile,
    [ValidatePattern('^[^\\/:*?"<>|\x00-\x1F]{1,120}$')][string]$Features,
    [switch]$SkipGpu
)
. "$PSScriptRoot\VmCommon.ps1"
$ctx = Get-DawnContext
$baseline = $Scene -eq 'Baseline'
if ($baseline -and ($BaselineFile -or $Mode)) { throw '基线无须 -Mode 和 -BaselineFile。' }
if (-not $baseline -and -not $Mode) { throw '请用 -Mode 记录实际模式。' }
$active = @(Get-DawnProcesses $ctx.Exe)
if ($active.Count -ne [int](-not $baseline)) { throw '基线要求程序已退出，其他场景要求本包运行一个实例。' }
$session = [Diagnostics.Process]::GetCurrentProcess().SessionId
$dwms = @([Diagnostics.Process]::GetProcessesByName('dwm') | Where-Object { $_.SessionId -eq $session })
if ($dwms.Count -ne 1) { throw '未找到唯一的本会话 DWM，请确认虚拟机已进入桌面。' }

$os = Get-CimInstance -ClassName Win32_OperatingSystem -Property Version,BuildNumber,LastBootUpTime
$logical = [Environment]::ProcessorCount
$video = @()
try {
    $video = @(Get-CimInstance -ClassName Win32_VideoController -Property Name,DriverVersion |
              Select-Object Name,DriverVersion | Sort-Object Name)
} catch { Write-Warning '无法读取虚拟显卡或驱动信息。' }
$boot = $os.LastBootUpTime.ToUniversalTime().ToString('o')
$reference = $null
if ($BaselineFile) {
    $path = Get-DawnInput $ctx.Reports $BaselineFile json
    if ([IO.FileInfo]::new($path).Length -gt 67108864) { throw '基线报告超过 64 MiB，请减少样本数。' }
    $parseFlags=@{}
    if ((Get-Command ConvertFrom-Json).Parameters.ContainsKey('DateKind')) {$parseFlags['DateKind']='String'}
    $reference = ConvertFrom-Json -InputObject ([IO.File]::ReadAllText($path)) @parseFlags
    if ($reference.Schema -ne 'DawnIsleVM-Metrics-1' -or $reference.Scene -ne 'Baseline' -or
        $reference.BootUtc -ne $boot -or $reference.LogicalCpu -ne $logical -or
        $reference.IntervalSeconds -ne $Interval -or $reference.GpuRequested -ne (-not $SkipGpu) -or
        $reference.DwmId -ne $dwms[0].Id -or $reference.Session -ne $session -or
        ($reference.Video | ConvertTo-Json -Compress) -ne ($video | ConvertTo-Json -Compress)) {
        throw '基线格式、启动会话、DWM、处理器、显卡、采样间隔或 GPU 开关不同。请重新采集基线。'
    }
}

# GPU 计数器使用 CIM 类名，避免硬编码本地化的性能对象名称。
$failures = @{}
function Read-DawnCounter([string]$Class,[string]$Filter) {
    if ($failures.ContainsKey($Class) -and $failures[$Class].Consecutive -ge 2) {return}
    try {
        $result=Get-CimInstance -ClassName $Class -Filter $Filter -OperationTimeoutSec 10 -ErrorAction Stop
        if ($failures.ContainsKey($Class)) {$failures[$Class].Consecutive=0}
        $result
    } catch {
        if (!$failures.ContainsKey($Class)) {$failures[$Class]=@{FailedQueries=0;Consecutive=0;ErrorType=''}}
        $failures[$Class].FailedQueries++
        $failures[$Class].Consecutive++
        $failures[$Class].ErrorType=$_.Exception.GetType().Name
        Write-Warning "此样本计数器不可用，记为 N/A。连续失败两次后停止查询。$Class"
    }
}
function Read-DawnMiB($Value) {
    if ($null -ne $Value) { [math]::Round(([double]$Value / 1MB),4) } else { return $null }
}
function Read-DawnSnapshot($Process) {
    $Process.Refresh()
    $cpu=$null; $working=$null; $privateBytes=$null; $threads=$null; $handles=$null
    $origin='ProcessorTime'
    $created=$null
    if ($Process.Id -eq $dwms[0].Id) {
        # Some desktop sessions return HasExited=true for a live DWM.
        $id=$Process.Id
        $live=@(Get-CimInstance -ClassName Win32_Process -Filter "ProcessId=$id AND Name='dwm.exe' AND SessionId=$session" -Property ProcessId,CreationDate,KernelModeTime,UserModeTime -OperationTimeoutSec 5)
        if ($live.Count -ne 1) {throw '无法核实原 DWM 进程，请重新采集基线。'}
        if ($null -ne $live[0].CreationDate) {$created=$live[0].CreationDate.ToUniversalTime().ToString('o')}
        if ($null -ne $live[0].KernelModeTime -and $null -ne $live[0].UserModeTime) {
            $cpu=([double]$live[0].KernelModeTime + [double]$live[0].UserModeTime)/10000000.0
            $origin='CimProcessTimes'
        }
    } else {
        if ($Process.HasExited) {throw '测试程序已退出，当前采样无效。'}
        $created=$Process.StartTime.ToUniversalTime().ToString('o')
        try { $cpu=$Process.TotalProcessorTime.TotalSeconds } catch {}
    }
    try { $working = $Process.WorkingSet64 } catch {}
    try { $privateBytes = $Process.PrivateMemorySize64 } catch {}
    try { $threads = $Process.Threads.Count } catch {}
    try { $handles = $Process.HandleCount } catch {}
    [pscustomobject]@{
        Tick = [Diagnostics.Stopwatch]::GetTimestamp()
        TotalCpu = $cpu; Origin=$origin; CreatedUtc=$created
        WorkingMiB = Read-DawnMiB $working
        PrivateMiB = Read-DawnMiB $privateBytes
        Threads = $threads
        Handles = $handles
    }
}
function Read-DawnSample($Old,$New,[int]$ProcessId) {
    if ($Old.CreatedUtc -ne $New.CreatedUtc -or ($null -ne $Old.TotalCpu -and $null -ne $New.TotalCpu -and $New.TotalCpu -lt $Old.TotalCpu)) {throw '采样进程发生变化，请重新采集。'}
    $duration = ($New.Tick - $Old.Tick) / [double][Diagnostics.Stopwatch]::Frequency
    $cpu = $null
    $source = 'N/A'
    if ($duration -gt 0 -and $null -ne $Old.TotalCpu -and $null -ne $New.TotalCpu) {
        $source = $New.Origin
        $cpu = [math]::Round(100 * ($New.TotalCpu - $Old.TotalCpu) / $duration / $logical,5)
    }
    $io = @(Read-DawnCounter 'Win32_PerfFormattedData_PerfProc_Process' "IDProcess = $ProcessId")
    $read = $null
    $write = $null
    if ($io.Count -eq 1) {
        $read = $io[0].IOReadBytesPersec
        $write = $io[0].IOWriteBytesPersec
        if ($null -eq $cpu -and $null -ne $io[0].PercentProcessorTime) {
            $cpu = [math]::Round(([double]$io[0].PercentProcessorTime / $logical),5)
            $source = 'FormattedCounter'
        }
    }
    $memory = @()
    $engines = @()
    $high = $null
    if (-not $SkipGpu) {
        $prefix = "pid_$($ProcessId)_"
        $filter = "Name LIKE 'pid[_]$($ProcessId)[_]%'"
        $engines = @(
            foreach ($e in (Read-DawnCounter 'Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine' $filter)) {
                if ($e.Name.StartsWith($prefix) -and $null -ne $e.UtilizationPercentage) {
                    $v = [double]$e.UtilizationPercentage
                    if ($null -eq $high -or $v -gt $high) { $high = $v }
                    [pscustomobject]@{Engine=$e.Name.Substring($prefix.Length); Pct=$v}
                }
            }
        )
        $memory = @(
            foreach ($m in (Read-DawnCounter 'Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory' $filter)) {
                if ($m.Name.StartsWith($prefix)) {
                    [pscustomobject]@{
                        Adapter = $m.Name.Substring($prefix.Length)
                        DedicatedMiB = Read-DawnMiB $m.DedicatedUsage
                        SharedMiB = Read-DawnMiB $m.SharedUsage
                    }
                }
            }
        )
    }
    [pscustomobject]@{
        Id=$ProcessId; ActualSeconds=[math]::Round($duration,5); CpuPct=$cpu; CpuSource=$source
        WorkingMiB=$New.WorkingMiB; PrivateMiB=$New.PrivateMiB
        Threads=$New.Threads; Handles=$New.Handles; IoReadBps=$read; IoWriteBps=$write
        GpuBusiestEnginePct=$high; GpuEngines=$engines; GpuMemory=$memory
    }
}

$hash = Get-DawnHash $ctx.Exe
$flagsBefore = Get-DawnFlags $ctx.Config
$settingsBefore = $null
if ([IO.File]::Exists($ctx.Config)) { $settingsBefore = Get-DawnHash $ctx.Config }
Write-Host "开始采集 $Scene，计划 $Count 次，每次 $Interval 秒。请保持场景一致。"
$targets = @($dwms[0]) + @($active)
$rows = [Collections.Generic.List[object]]::new()
$start = [DateTimeOffset]::Now
$clock = [Diagnostics.Stopwatch]::StartNew()
$previous = @($targets | ForEach-Object { Read-DawnSnapshot $_ })
$dwmCreated=$previous[0].CreatedUtc
if ($reference -and (!$reference.PSObject.Properties['DwmCreatedUtc'] -or $reference.DwmCreatedUtc -ne $dwmCreated -or $reference.ExeSha256 -ne $hash)) {throw 'DWM 创建时间或 EXE 摘要不同，请重新采集基线。'}
for ($i=1; $i -le $Count; $i++) {
    $waitMs = [int][math]::Max(0.0,1000.0 * ($Interval - $clock.Elapsed.TotalSeconds))
    if ($waitMs -gt 0) { Start-Sleep -Milliseconds $waitMs }
    $clock.Restart()
    $stamp = [DateTimeOffset]::Now.ToString('o')
    $current = @($targets | ForEach-Object { Read-DawnSnapshot $_ })
    $running = @(Get-DawnProcesses $ctx.Exe)
    if ($running.Count -ne $active.Count -or ($active.Count -and $running[0].Id -ne $active[0].Id)) {
        throw '程序实例发生变化，请重新测量。'
    }
    $dwm = Read-DawnSample $previous[0] $current[0] $targets[0].Id
    $app = $null
    if (-not $baseline) { $app = Read-DawnSample $previous[1] $current[1] $targets[1].Id }
    $rows.Add([pscustomobject]@{Index=$i; Time=$stamp; Dwm=$dwm; Application=$app})
    $previous = $current
}
$end = [DateTimeOffset]::Now
$settingsAfter = $null
if ([IO.File]::Exists($ctx.Config)) { $settingsAfter = Get-DawnHash $ctx.Config }
$dwmStats = Get-DawnSummary @($rows | ForEach-Object { $_.Dwm })
$diff = $null
if ($reference) { $diff = Get-DawnDelta $dwmStats $reference.DwmStats }
$appStats = $null
if (-not $baseline) {
    $appStats = Get-DawnSummary @($rows | ForEach-Object { $_.Application })
}
$report = [ordered]@{
    Schema='DawnIsleVM-Metrics-1'; Scene=$Scene; ModeReported=$Mode; FeaturesReported=$Features
    Start=$start.ToString('o'); End=$end.ToString('o'); IntervalSeconds=$Interval; SampleCount=$rows.Count
    ExeSha256=$hash; ConfigSha256Before=$settingsBefore; ConfigSha256After=$settingsAfter
    WindowsVersion=$os.Version; Build=$os.BuildNumber; BootUtc=$boot; LogicalCpu=$logical
    ConfigFlagsBefore=$flagsBefore; ConfigFlagsAfter=(Get-DawnFlags $ctx.Config)
    Video=$video; GpuRequested=(-not $SkipGpu); CounterFailures=$failures
    Session=$session; DwmId=$dwms[0].Id; DwmCreatedUtc=$dwmCreated; BaselineFile=$BaselineFile
    ConfigChanged=($settingsAfter -ne $settingsBefore)
    ApplicationStats=$appStats; DwmStats=$dwmStats; DwmMeanDelta=$diff
    Samples=$rows
    Scope='同一路径的 DawnIsle 单进程与当前会话 DWM 分列。null 或空数组为无数据。CPU 与引擎差值为百分点。'
}
Save-DawnReport $ctx.Reports metrics $report
if ($report.ConfigChanged) { Write-Warning '采样期间配置已变化，结果应按混合场景复核，请勿用于空闲达标判定。' }
if ($appStats) {
    Write-Host "应用平均 CPU (%) $($appStats.CpuPct.Mean)，平均工作集 (MiB) $($appStats.WorkingMiB.Mean)。空值为 N/A。"
}
