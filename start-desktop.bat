@echo off
setlocal
cd /d "%~dp0"
for %%I in ("%~dp0.") do set "ROOT=%%~fI"

if not exist "%ROOT%\.tmp" mkdir "%ROOT%\.tmp"
set "TEMP=%ROOT%\.tmp"
set "TMP=%ROOT%\.tmp"
set "POLYFORGE_HOME=%ROOT%"

if not exist "%ROOT%\target\release\polyforge-desktop.exe" (
  echo Desktop binary not found, building PolyForge Desktop...
  call cargo build --release --features desktop --bin polyforge-desktop
  if errorlevel 1 (
    echo Build failed. Please install Rust toolchain: https://rustup.rs
    exit /b 1
  )
)

start "" "%ROOT%\target\release\polyforge-desktop.exe" --home "%ROOT%" %*