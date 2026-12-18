@echo off
setlocal EnableExtensions DisableDelayedExpansion
rem Explorer and Command Prompt can launch Halo without Bash.
set "machine=%PROCESSOR_ARCHITECTURE%"
if defined PROCESSOR_ARCHITEW6432 set "machine=%PROCESSOR_ARCHITEW6432%"
set "cpu="
if /i "%machine%"=="AMD64" set "cpu=x86_64"
if /i "%machine%"=="ARM64" set "cpu=aarch64"
if /i "%machine%"=="x86" set "cpu=i686"
if not defined cpu (
    echo Halo could not identify a supported Windows processor. 1>&2
    exit /b 1
)
set "program=%~dp0bin\halo-%cpu%-pc-windows-msvc.exe"
if "%cpu%"=="aarch64" if not exist "%program%" set "program=%~dp0bin\halo-aarch64-pc-windows-gnullvm.exe"
if not exist "%program%" (
    echo Halo could not find the Windows %cpu% binary. Extract the whole ZIP first. 1>&2
    exit /b 1
)
"%program%" %*
exit /b %errorlevel%
