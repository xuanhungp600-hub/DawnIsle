#requires -Version 5.1
[CmdletBinding()]
param(
    [string]$CsvName='Procmon.csv',
    [ValidateSet('UTF8','Unicode','Default')][string]$Encoding='UTF8',
    [ValidateRange(20,2000)][int]$EvidenceLimit=200,
    [ValidateRange(0,2147483647)][int]$OnlyPid=0
)
. "$PSScriptRoot\VmCommon.ps1"
. "$PSScriptRoot\ProcmonRules.ps1"
$ctx = Get-DawnContext
$inputPath = Get-DawnInput $ctx.Reports $CsvName csv
$all = 0; $matched = 0; $flagged = 0
$groups = @{}
$reasons = @{}
$indexed = [Collections.Generic.List[object]]::new()
$pids = @{}
$perReason = @{}
Import-Csv -LiteralPath $inputPath -Encoding $Encoding | ForEach-Object {
    $all++
    if ($all -eq 1) {
        foreach ($heading in 'Process Name','PID','Operation','Path','Result','Detail') {
            if ($_.PSObject.Properties.Name -notcontains $heading) { throw "CSV 缺少英文列 $heading，请检查编码和导出格式。" }
        }
    }
    if ($_.'Process Name' -eq 'DawnIsle.exe' -and (-not $OnlyPid -or $_.PID -eq [string]$OnlyPid)) {
        $matched++
        $pids[$_.PID] = $true
        $event = Get-DawnReview $_ $ctx.Root $all
        $bucket = "$($event.Kind)/$($event.Scope)"
        $groups[$bucket] = 1 + $groups[$bucket]
        if ($event.Reasons.Count) {
            $flagged++
            foreach ($reason in $event.Reasons) {
                $reasons[$reason] = 1 + $reasons[$reason]
                if (-not $perReason.ContainsKey($reason)) {
                    $perReason[$reason]=$event
                }
            }
            if ($indexed.Count -lt $EvidenceLimit) { $indexed.Add($event) }
        }
    }
}
if (-not $matched) { throw '未找到目标进程的事件。请检查过滤器、进程名称、PID 和采集时间。' }
$report = [ordered]@{
    Schema='DawnIsleVM-Procmon-1'; ProcessName='DawnIsle.exe'; Pids=@($pids.Keys)
    CsvName=$CsvName; CsvSha256=Get-DawnHash $inputPath; Time=[DateTimeOffset]::Now.ToString('o')
    TotalRecords=$all; MatchingRecords=$matched; Groups=$groups; NeedsReview=$flagged
    Reasons=$reasons; FirstByReason=$perReason; Examples=$indexed; ExamplesLimit=$EvidenceLimit
    Scope='英文 CSV 离线初筛。记录号从首条数据起算，不含表头。结果含失败尝试。真实路径、重定向目标、命令行等需在原始记录中人工核对。'
}
Save-DawnReport $ctx.Reports events $report
Write-Host "匹配 $matched 条，其中 $flagged 条需要复核。请结合原始事件和测试场景判断。"
