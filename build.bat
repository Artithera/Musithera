@echo off
setlocal EnableExtensions DisableDelayedExpansion
set "PAUSE_AT_END=1"
rem Honor --no-pause even if creating the worker or entering the project fails.
call :pause_policy %*
if /i "%~1"=="--build-worker" goto worker

rem Run from a temporary copy: git pull can replace this batch file mid-run.
set "BUILD_ROOT=%~dp0"
:snapshot
set "BUILD_COPY=%TEMP%\musithera-build-%RANDOM%-%RANDOM%.bat"
if exist "%BUILD_COPY%" goto snapshot
copy /y "%~f0" "%BUILD_COPY%" >nul
if errorlevel 1 (
    echo ERROR: Unable to create a temporary build script in "%TEMP%".
    echo Build failed. Exit code: 1.
    if "%PAUSE_AT_END%"=="1" pause
    exit /b 1
)
"%BUILD_COPY%" --build-worker "%BUILD_ROOT%." %*

:worker
if /i "%~nx0"=="build.bat" exit /b 2
set "BUILD_COPY=%~f0"
set "RUN=0"
cd /d "%~2" || goto error
shift
shift
set "MODE=auto"
set "PULL=1"
set "FLAGS="
set "TEST=0"
echo.
echo Musithera build and update
echo Project: "%CD%"
set "TARGET_DIR=%CD%\target"
set "EXE=%TARGET_DIR%\release\musithera.exe"

:args
if "%~1"=="" goto preflight
if /i "%~1"=="--offline" (
    set "MODE=offline"
) else if /i "%~1"=="--online" (
    set "MODE=online"
) else if /i "%~1"=="--no-pull" (
    set "PULL=0"
) else if /i "%~1"=="--test" (
    set "TEST=1"
) else if /i "%~1"=="--run" (
    set "RUN=1"
) else if /i "%~1"=="--pause" (
    set "PAUSE_AT_END=1"
) else if /i "%~1"=="--no-pause" (
    set "PAUSE_AT_END=0"
) else if /i "%~1"=="--help" (
    goto help
) else (
    echo Unknown option: "%~1"
    goto usage_error
)
shift
goto args

:preflight
if /i "%MODE%"=="offline" set "PULL=0"
if "%PULL%"=="0" goto toolchain

where git.exe >nul 2>&1
if errorlevel 1 (
    echo ERROR: Git is not on PATH. Use --no-pull to build without updating.
    goto error
)
git rev-parse --is-inside-work-tree >nul 2>&1
if errorlevel 1 (
    echo ERROR: Not a Git working tree. Use --no-pull for a source archive.
    goto error
)
set "BRANCH="
for /f "delims=" %%B in ('git symbolic-ref --quiet --short HEAD 2^>nul') do set "BRANCH=%%B"
if not "%BRANCH%"=="main" (
    echo ERROR: Automatic updating requires the main branch.
    echo Run git switch main, or use --no-pull to build the current branch.
    goto error
)
git diff --quiet --
if errorlevel 1 goto dirty
git diff --cached --quiet --
if errorlevel 1 goto dirty
echo.
echo Updating from origin/main...
git pull --ff-only origin main
if errorlevel 1 goto failed
git log -1 --oneline
goto toolchain

:dirty
echo ERROR: Tracked files have local changes. Commit or stash them first.
echo Use --no-pull to build your current changes without updating.
goto error

:toolchain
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
    echo Musithera launched.
)
set "RC=0"
goto report_result

:help
echo Usage: build.bat [--offline ^| --online] [--no-pull] [--test] [--run] [--pause ^| --no-pause]
echo   Default    Update main and build without launching.
echo   --offline  Skip Git updates and use cached dependencies only.
echo   --online   Allow Cargo network access without a cache check.
echo   --no-pull  Build the current checkout without updating Git.
echo   --test     Run release tests before building.
echo   --run      Launch Musithera after a successful build.
echo   --pause    Pause at the end on success or failure. This is the default.
echo   --no-pause Return immediately on success or failure for automation.
set "RC=0"
goto report_result

:usage_error
echo Run build.bat --help for supported options.
set "RC=2"
goto report_failure

:error
set "RC=1"
goto report_failure

:failed
set "RC=%ERRORLEVEL%"
if "%RC%"=="0" set "RC=1"

:report_failure
goto report_result

:report_result
echo.
if "%RC%"=="0" (
    echo Completed successfully. Exit code: 0.
) else (
    echo Update, build or launch failed. Exit code: %RC%.
)
if "%PAUSE_AT_END%"=="1" pause
rem Preserve the build result even if PAUSE or DEL changes ERRORLEVEL.
del "%BUILD_COPY%" >nul 2>&1 & exit /b %RC%

:pause_policy
if "%~1"=="" exit /b 0
if /i "%~1"=="--pause" set "PAUSE_AT_END=1"
if /i "%~1"=="--no-pause" set "PAUSE_AT_END=0"
shift
goto pause_policy
