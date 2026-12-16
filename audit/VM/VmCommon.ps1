# Windows PowerShell 5.1。以下函数仅供同一发行包的 VM 工具使用。
Set-StrictMode -Version 2.0
$ErrorActionPreference = 'Stop'

function Assert-DawnLocalPath([string]$Path, [switch]$File) {
    $full = [IO.Path]::GetFullPath($Path)
    if ($full -notmatch '^[a-z]:\\' -or $full.Substring(2).Contains(':')) {
        throw "仅支持本地盘符下的普通路径。"
    }
    $volume = [IO.Path]::GetPathRoot($full)
    if ([IO.DriveInfo]::new($volume).DriveType -eq [IO.DriveType]::Network) {
        throw "请先解压到虚拟机本地盘。"
    }
    $current = $volume
    foreach ($part in @('') + $full.Substring($volume.Length).Split('\')) {
        if ($part) { $current = [IO.Path]::Combine($current, $part) }
        $attr = [IO.File]::GetAttributes($current)
        if ($attr -band [IO.FileAttributes]::ReparsePoint) { throw "拒绝重解析点 $current" }
    }
    if ($File.IsPresent -eq [bool]($attr -band [IO.FileAttributes]::Directory)) {
        throw "路径类型不匹配 $full"
    }
}

function Get-DawnContext {
    Assert-DawnLocalPath $PSScriptRoot
    $root = [IO.Directory]::GetParent($PSScriptRoot).FullName
    $exe = [IO.Path]::Combine($root, 'DawnIsle.exe')
    Assert-DawnLocalPath $exe -File
    $dir = $root
    foreach ($part in 'Logs','VM') {
        $dir = [IO.Path]::Combine($dir,$part)
        if (-not [IO.Directory]::Exists($dir)) {
            [void][IO.Directory]::CreateDirectory($dir)
        }
        Assert-DawnLocalPath $dir
    }
    [pscustomobject]@{
        Root = $root
        Exe = $exe
        Reports = $dir
        Config = [IO.Path]::Combine($root,'Config','settings.ini')
    }
}

function Get-DawnHash([string]$Path) {
    Assert-DawnLocalPath $Path -File
    $stream = [IO.File]::OpenRead($Path)
    $sha = [Security.Cryptography.SHA256]::Create()
    try { [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-','') }
    finally { $sha.Dispose(); $stream.Dispose() }
}

function Get-DawnFlags([string]$Path) {
    if (-not [IO.File]::Exists($Path)) { return $null }
    Assert-DawnLocalPath $Path -File
    if ([IO.FileInfo]::new($Path).Length -gt 16384) { throw '配置过大，请检查来源。' }
    $flags = [ordered]@{}
    foreach ($line in [IO.File]::ReadAllLines($Path)) {
        if ($line -cmatch '^(mode)=(lite|balanced|full|game)$' -or
            $line -cmatch '^(widgets|auto_game|media|backdrop)=(true|false)$' -or
            $line -cmatch '^(zoom)=(100|145|175)$' -or
            $line -cmatch '^(wall)=(Assets/wall\.(jpg|bmp|png|gif)|)$') {
            $flags[$Matches[1]] = $Matches[2]
        }
    }
    [pscustomobject]$flags
}

function Get-DawnInput([string]$Dir,[string]$Name,[ValidateSet('csv','json')]$Format) {
    if ($Name -notmatch '^[A-Za-z0-9][A-Za-z0-9_-]{0,127}\.[A-Za-z]+$' -or
        [IO.Path]::GetExtension($Name) -ne ('.' + $Format) -or
        $Name -match '^(CON|PRN|AUX|NUL|COM\d|LPT\d)\.') {
        throw '输入仅接受 Logs\VM 中的英文文件名，允许数字、连字符和下划线。'
    }
    $path = [IO.Path]::Combine($Dir,$Name)
    Assert-DawnLocalPath $path -File
    $path
}

function Save-DawnReport([string]$Dir,[ValidateSet('state','metrics','events')]$Type,$Object) {
    Assert-DawnLocalPath $Dir
    $file = '{0}-{1}-{2}.json' -f $Type,(Get-Date -Format 'yyyyMMdd-HHmmss'),[guid]::NewGuid().ToString('N').Substring(0,8)
    $path = [IO.Path]::Combine($Dir,$file)
    $json = ConvertTo-Json -InputObject $Object -Depth 14
    $stream = [IO.File]::Open($path,[IO.FileMode]::CreateNew,[IO.FileAccess]::Write,[IO.FileShare]::None)
    try {
        $out = [IO.StreamWriter]::new($stream,[Text.UTF8Encoding]::new($true))
        try { $out.WriteLine($json) }
        finally { $out.Dispose() }
    } finally { $stream.Dispose() }
    Write-Host "报告已保存 $path"
}

function Get-DawnProcesses([string]$Exe) {
    # 枚举同名进程，拒绝把其他路径的实例计为本包进程。
    foreach ($proc in [Diagnostics.Process]::GetProcessesByName('DawnIsle')) {
        try {
            if ($proc.MainModule.FileName -ine $Exe) { throw '检测到其他路径的同名进程，请先人工核实。' }
            if ($proc.SessionId -ne [Diagnostics.Process]::GetCurrentProcess().SessionId) { throw '进程不在当前会话中。' }
            $proc
        } catch { throw "无法唯一核对进程路径或会话。$($_.Exception.Message)" }
    }
}

function Get-DawnStats($Values) {
    $v = @($Values | Where-Object { $null -ne $_ })
    if (-not $v.Count) { return [pscustomobject]@{Count=0; Mean=$null; Min=$null; Max=$null} }
    $stats = $v | Measure-Object -Average -Minimum -Maximum
    [pscustomobject]@{
        Count = $v.Count
        Mean = [math]::Round($stats.Average,5)
        Min = [math]::Round($stats.Minimum,5)
        Max = [math]::Round($stats.Maximum,5)
    }
}

function Get-DawnDifference($Measured,$Reference) {
    if ($null -ne $Measured -and $null -ne $Reference) { [math]::Round(($Measured - $Reference),5) } else { return $null }
}

function Get-DawnSummary($Rows) {
    $fields = 'CpuPct','WorkingMiB','PrivateMiB','Threads','Handles','IoReadBps','IoWriteBps','GpuBusiestEnginePct'
    $metrics = [ordered]@{}
    foreach ($field in $fields) {
        $metrics[$field] = Get-DawnStats @($Rows | ForEach-Object { $_.$field })
    }
    $metrics['GpuMemory'] = @(
        $Rows | ForEach-Object { $_.GpuMemory } | Where-Object { $null -ne $_ } |
            Group-Object -Property Adapter | ForEach-Object {
                [pscustomobject]@{
                    Adapter = $_.Name
                    DedicatedMiB = Get-DawnStats @($_.Group | ForEach-Object { $_.DedicatedMiB })
                    SharedMiB = Get-DawnStats @($_.Group | ForEach-Object { $_.SharedMiB })
                }
            }
    )
    [pscustomobject]$metrics
}

function Get-DawnDelta($Stats, $Baseline) {
    $diff = [ordered]@{}
    foreach ($name in 'CpuPct','WorkingMiB','PrivateMiB','Threads','Handles','IoReadBps','IoWriteBps','GpuBusiestEnginePct') {
        $diff[$name] = Get-DawnDifference $Stats.$name.Mean $Baseline.$name.Mean
    }
    $diff['GpuMemory'] = @(
        foreach ($gpu in $Stats.GpuMemory) {
            $ref = @($Baseline.GpuMemory | Where-Object { $_.Adapter -eq $gpu.Adapter })
            if ($ref.Count -eq 1) {
                [pscustomobject]@{
                    Adapter = $gpu.Adapter
                    DedicatedMiB = Get-DawnDifference $gpu.DedicatedMiB.Mean $ref[0].DedicatedMiB.Mean
                    SharedMiB = Get-DawnDifference $gpu.SharedMiB.Mean $ref[0].SharedMiB.Mean
                }
            }
        }
    )
    [pscustomobject]$diff
}
