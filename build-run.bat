@echo off
setlocal EnableExtensions DisableDelayedExpansion
rem Transfer control to the build script, which handles updates and errors.
"%~dp0build.bat" --run %*
