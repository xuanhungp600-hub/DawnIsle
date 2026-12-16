# 仅对用户在虚拟机中导出的 CSV 做离线分类。不能解析 PML。
function Get-DawnEventKind([string]$Operation,[string]$Detail) {
    switch -Regex ($Operation) {
        '^Reg(Create|Set|Delete|Rename|Replace|Restore|Load|Unload|Save|Flush)' { return 'RegistryChangeOrRequest' }
        '^Reg' { return 'RegistryReadOrOther' }
        '^(TCP|UDP|ICMP|Network)' { return 'Network' }
        '^(Process Create|Process Start|Process Exit)' { return 'Process' }
        '^(Thread |Load Image|Process Profiling)' { return 'ThreadOrImage' }
        '^(SetRename|SetLink|SetReparse|FileSystemControl|DeviceIoControl)' { return 'RedirectOrControl' }
        '^(WriteFile|Set|Delete|FlushBuffersFile|CreatePipe|CreateMailslot)' { return 'FileChangeOrRequest' }
        '^CreateFile$' {
            if (-not $Detail -or $Detail -notmatch 'Desired Access:') { return 'OpenUnknown' }
            if ($Detail -match 'Disposition:\s*(Create|OpenIf|Overwrite|Supersede)|Options:[^,]*Delete On Close|OpenResult:\s*(Created|Overwritten|Superseded)|Desired Access:.*?(Generic Write|Write |Append|Delete|All Access|Maximum Allowed|Full Control|Generic All)') {
                # 共享模式也可能含 Write 或 Delete。保守纳入人工复核。
                return 'OpenPossibleWrite'
            }
            return 'FileOpen'
        }
        '^(ReadFile|CloseFile|Query|LockFile|UnlockFile|CreateFileMapping|NotifyChangeDirectory)' { return 'FileReadOrOther' }
        default { return 'Unknown' }
    }
}

function Get-DawnScope([string]$Path,[string]$Root) {
    if ($Path -notmatch '^[a-z]:\\' -or $Path.Substring(2).Contains(':')) { return 'Unresolved' }
    try {
        $full = [IO.Path]::GetFullPath($Path)
        if ($full.Equals($Root,[StringComparison]::OrdinalIgnoreCase) -or
            $full.StartsWith(($Root.TrimEnd('\')+'\'),[StringComparison]::OrdinalIgnoreCase)) {
            return 'InsideLexical'
        }
        'OutsideLexical'
    } catch { 'Unresolved' }
}

function Get-DawnReview($Row,[string]$Root,[int]$Index) {
    $kind = Get-DawnEventKind $Row.Operation $Row.Detail
    $scope = 'NotFile'
    if ($kind -match '^(File|Open|Redirect|Thread|Unknown)') { $scope = Get-DawnScope $Row.Path $Root }
    $startup = $Row.Path -match '\\(Run(Once)?|Startup|StartupApproved|Services|Schedule\\TaskCache|System32\\Tasks)(\\|$)'
    $sensitive = $Row.Path -match '\\(\.ssh|\.claude|\.codex|Credentials|Vault|Login Data|Cookies|History|User Data|AppData|Documents|\.aws|\.config\\gh)(\\|$)'
    $reason = @(
        if ($kind -in 'Network','RegistryChangeOrRequest','Process','RedirectOrControl','Unknown') { $kind }
        if ($kind -in 'FileChangeOrRequest','OpenPossibleWrite','OpenUnknown' -and $scope -ne 'InsideLexical') { 'ReviewWrite' }
        if ($startup) { 'StartupHint' }
        if ($sensitive) { 'PrivatePathHint' }
    )
    [pscustomobject]@{
        Record=$Index; PID=$Row.PID; Operation=$Row.Operation; Result=$Row.Result
        Kind=$kind; Scope=$scope; Reasons=$reason
    }
}
