#requires -Version 7.0
[CmdletBinding()]
param(
    [ValidateSet('Both','Lite','Full')][string]$Edition='Both',
    [switch]$Fetch, [switch]$Verify, [switch]$TestHardLinks,
    [string]$WorkRoot=(Join-Path $PSScriptRoot '.work')
)
$ErrorActionPreference='Stop'
Set-StrictMode -Version Latest
$root=$PSScriptRoot
$work=[IO.Path]::GetFullPath($WorkRoot)
function Assert-PlainDirectory([string]$Path) {
    for ($d=[IO.DirectoryInfo]::new($Path); $null -ne $d; $d=$d.Parent) {
        if ($d.Exists -and ($d.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Directory link refused: $($d.FullName)"
        }
    }
}
function Invoke-DawnCargo {
    & "$bin\cargo.exe" @args
    if ($LASTEXITCODE) { throw "cargo $args failed ($LASTEXITCODE)" }
}
$variables='CARGO_HOME','CARGO_TARGET_DIR','CARGO_INCREMENTAL','CARGO_NET_OFFLINE',
    'RUSTC','RUSTDOC','RUSTFLAGS','CARGO_ENCODED_RUSTFLAGS','CARGO_BUILD_RUSTC_WRAPPER',
    'RUSTC_WRAPPER','RUSTC_WORKSPACE_WRAPPER','TEMP','TMP','PATH'
$saved=@{}
foreach ($key in $variables) { $saved[$key]=[Environment]::GetEnvironmentVariable($key,'Process') }
Push-Location -LiteralPath $root
try {
    Assert-PlainDirectory $root
    Assert-PlainDirectory $work
    $bin=Join-Path $work 'rust-gnu\bin'
    Assert-PlainDirectory $bin
    if (!(Test-Path -LiteralPath "$bin\rustc.exe" -PathType Leaf)) {
        throw 'Missing local Rust toolchain. Run Prepare.py --fetch first. See docs/BUILD.md.'
    }
    $env:TEMP=$env:TMP=Join-Path $work 'tmp'
    $env:CARGO_HOME=Join-Path $work 'cargo-gnu'
    $env:CARGO_TARGET_DIR=Join-Path $work 'build'
    foreach ($dir in $env:TEMP,$env:CARGO_HOME,$env:CARGO_TARGET_DIR) {
        Assert-PlainDirectory $dir
        [void][IO.Directory]::CreateDirectory($dir)
    }
    $env:CARGO_INCREMENTAL='0'
    $env:CARGO_NET_OFFLINE='true'
    $env:RUSTC="$bin\rustc.exe"
    $env:RUSTDOC="$bin\rustdoc.exe"
    $env:RUSTFLAGS=$env:CARGO_BUILD_RUSTC_WRAPPER=$env:RUSTC_WRAPPER=$env:RUSTC_WORKSPACE_WRAPPER=''
    $target='x86_64-pc-windows-gnu'
    $env:PATH="$bin;$work\rust-gnu\lib\rustlib\$target\bin;$env:PATH"
    $env:CARGO_ENCODED_RUSTFLAGS=@('-C','linker=rust-lld','-C','linker-flavor=ld.lld',
        '-C','link-self-contained=yes','-C','link-arg=--no-insert-timestamp',
        "--remap-path-prefix=$root=.","--remap-path-prefix=$work=./.work") -join [char]31
    & $env:RUSTC -Vv
    if ($LASTEXITCODE) { throw 'rustc not available' }
    Invoke-DawnCargo -V
    if ($Fetch) {
        $env:CARGO_NET_OFFLINE='false'
        Invoke-DawnCargo fetch --locked --target $target
        $env:CARGO_NET_OFFLINE='true'
    }
    if ($Verify) {
        & "$bin\rustfmt.exe" --edition 2021 --check src/main.rs build.rs
        if ($LASTEXITCODE) { throw 'rustfmt check failed' }
    }
    foreach ($flavor in 'Lite','Full') {
        if ($Edition -ne 'Both' -and $Edition -ne $flavor) { continue }
        $flags=@('--locked','--offline')
        if ($flavor -eq 'Lite') { $flags+=@('--features','lite') }
        Write-Output "Building DawnIsle $flavor"
        if ($Verify) {
            Invoke-DawnCargo clippy @flags --all-targets '--' -D warnings
            Invoke-DawnCargo test @flags '--' --test-threads=1
        }
        if ($TestHardLinks) {
            Invoke-DawnCargo test @flags '--' --ignored --exact storage::tests::refuses_hard_link
        }
        Invoke-DawnCargo build @flags --release
        $dir=Join-Path $env:CARGO_TARGET_DIR "release\$flavor"
        Assert-PlainDirectory $dir
        [void][IO.Directory]::CreateDirectory($dir)
        $exe=Join-Path $dir 'DawnIsle.exe'
        if ([IO.File]::Exists($exe) -and ((Get-Item -LiteralPath $exe).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw 'Refusing linked executable'
        }
        $tempFile=Join-Path $dir ([guid]::NewGuid().ToString('N')+'.tmp')
        [IO.File]::Copy("$env:CARGO_TARGET_DIR\release\DawnIsle.exe",$tempFile)
        [IO.File]::Move($tempFile,$exe,$true)
        Write-Output "$flavor $((Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash)"
    }
} finally {
    foreach ($key in $variables) { [Environment]::SetEnvironmentVariable($key,$saved[$key],'Process') }
    Pop-Location
}
