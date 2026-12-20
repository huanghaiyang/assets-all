#requires -Version 7.0
<#
.SYNOPSIS
    一键启动 PolyForge 本地工作台。
.DESCRIPTION
    默认以当前项目目录作为主目录启动，自动打开浏览器。
    若尚未编译 release 可执行文件，会先执行 cargo build --release。
    额外参数会原样传给 polyforge，例如：
        .\start.ps1 --no-open --port 8788
#>
$ErrorActionPreference = 'Stop'

$root = $PSScriptRoot
Set-Location -LiteralPath $root

# 遵守用户目录规则：临时文件只写入项目目录，不写入 C 盘。
$tmp = Join-Path $root '.tmp'
New-Item -ItemType Directory -Force -Path $tmp | Out-Null
$env:TEMP = $tmp
$env:TMP = $tmp
$env:POLYFORGE_HOME = $root

$exe = Join-Path $root 'target\release\polyforge.exe'
if (-not (Test-Path -LiteralPath $exe)) {
    $cargoExe = $null
    $cmd = Get-Command cargo -ErrorAction SilentlyContinue
    if ($cmd) { $cargoExe = $cmd.Source }
    if (-not $cargoExe) {
        $fallback = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
        if (Test-Path -LiteralPath $fallback) { $cargoExe = $fallback }
    }
    if (-not $cargoExe) {
        Write-Host '未找到 cargo，请先安装 Rust 工具链（https://rustup.rs）并重新打开终端。' -ForegroundColor Red
        exit 1
    }
    Write-Host '未找到 release 可执行文件，正在编译 PolyForge…' -ForegroundColor Yellow
    & $cargoExe build --release
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

& $exe --home $root @args