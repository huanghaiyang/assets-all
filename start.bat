@echo off
setlocal
cd /d "%~dp0"
for %%I in ("%~dp0.") do set "ROOT=%%~fI"

if not exist "%ROOT%\.tmp" mkdir "%ROOT%\.tmp"
set "TEMP=%ROOT%\.tmp"
set "TMP=%ROOT%\.tmp"
set "POLYFORGE_HOME=%ROOT%"

if not exist "%ROOT%\target\release\polyforge.exe" (
  echo Release binary not found, building PolyForge...
  call cargo build --release
  if errorlevel 1 (
    echo Build failed. Please install Rust toolchain: https://rustup.rs
    exit /b 1
  )
)

"%ROOT%\target\release\polyforge.exe" --home "%ROOT%" %*