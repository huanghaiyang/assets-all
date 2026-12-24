#requires -Version 7.0
<#
.SYNOPSIS
    一键启动 PolyForge 桌面版（CPUI 原生外壳 + 内嵌 Web 工作台）。
.DESCRIPTION
    启动本地内嵌服务，并在桌面窗口中直接加载完整的 Web 工作台，无需打开浏览器。
    若尚未编译桌面版可执行文件，会先执行 cargo build --release --features desktop --bin polyforge-desktop。
    额外参数会原样传给 polyforge-desktop，例如：
        .\start-desktop.ps1 --port 8788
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

$exe = Join-Path $root 'target\release\polyforge-desktop.exe'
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
    Write-Host '未找到桌面版可执行文件，正在编译 PolyForge Desktop…' -ForegroundColor Yellow
    & $cargoExe build --release --features desktop --bin polyforge-desktop
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

& $exe --home $root @args