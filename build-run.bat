@echo off
setlocal EnableExtensions DisableDelayedExpansion
rem Transfer control without CALL: Git may replace either script during update.
rem The build worker owns the final status, exit code and single pause.
"%~dp0build.bat" --run %*
