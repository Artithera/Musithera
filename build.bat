@echo off
setlocal EnableExtensions DisableDelayedExpansion
cd /d "%~dp0" || exit /b 1
set "MODE=auto"
set "FLAGS="
set "TEST=0"
set "RUN=0"
set "PAUSE_ON_ERROR=0"
set "TARGET_DIR=%CD%\target"
set "EXE=%TARGET_DIR%\release\musithera.exe"

:args
if "%~1"=="" goto preflight
if /i "%~1"=="--offline" (
    set "MODE=offline"
) else if /i "%~1"=="--online" (
    set "MODE=online"
) else if /i "%~1"=="--test" (
    set "TEST=1"
) else if /i "%~1"=="--run" (
    set "RUN=1"
) else if /i "%~1"=="--pause" (
    set "PAUSE_ON_ERROR=1"
) else if /i "%~1"=="--help" (
    goto help
) else (
    echo Unknown option: "%~1"
    goto usage_error
)
shift
goto args

:preflight
if not exist "Cargo.toml" (
    echo ERROR: Cargo.toml not found in "%CD%".
    goto error
)
if not exist "Cargo.lock" (
    echo ERROR: Cargo.lock is missing. Restore it before building.
    goto error
)
where cargo.exe >nul 2>&1
if errorlevel 1 (
    echo ERROR: Cargo is not on PATH. Install Rust using rustup.rs and reopen the terminal.
    goto error
)
rustc --version
if errorlevel 1 (
    echo ERROR: No working Rust compiler. Check your Rust toolchain.
    goto error
)
cargo --version
if errorlevel 1 goto failed

if /i "%MODE%"=="online" goto build
if /i "%MODE%"=="offline" goto cached
echo Checking the local dependency cache...
cargo metadata --locked --offline --format-version 1 >nul 2>&1
if not errorlevel 1 goto cached
echo Dependency cache incomplete or metadata unavailable. Allowing Cargo network access.
goto build

:cached
set "FLAGS=--offline"
echo Using cached dependencies.

:build
echo.
echo Building Musithera in release mode...
echo Cargo will reuse unchanged compilation artifacts.
if "%TEST%"=="1" (
    cargo test --release --locked %FLAGS% --target-dir "%TARGET_DIR%"
    if errorlevel 1 goto failed
)
cargo build --release --locked %FLAGS% --target-dir "%TARGET_DIR%"
if errorlevel 1 goto failed
if not exist "%EXE%" (
    echo ERROR: Build succeeded but the expected native executable was not found.
    echo Check Cargo target configuration and "%TARGET_DIR%".
    goto error
)
echo.
echo Build successful: "%EXE%"
if "%RUN%"=="1" (
    start "" "%EXE%"
    if errorlevel 1 goto failed
)
exit /b 0

:help
echo Usage: build.bat [--offline ^| --online] [--test] [--run] [--pause]
echo   Default    Use cached dependencies when available, otherwise allow network access.
echo   --offline  Never access the network.
echo   --online   Allow Cargo network access without a cache check.
echo   --test     Run release tests before building.
echo   --run      Launch Musithera after a successful build.
echo   --pause    Keep the console open if an error occurs.
exit /b 0

:usage_error
echo Run build.bat --help for supported options.
exit /b 2

:error
set "RC=1"
goto report_failure

:failed
set "RC=%ERRORLEVEL%"
if "%RC%"=="0" set "RC=1"

:report_failure
echo.
echo Build or launch failed. Exit code: %RC%.
if "%PAUSE_ON_ERROR%"=="1" pause
exit /b %RC%
