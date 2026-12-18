@echo off
setlocal
rem The Windows 2025 image can pair LLVM 20 with a C++ library requiring LLVM 22.
rem Exercise Halo's CXX override with the compiler that owns the installed headers.
set "vs="
for /f "usebackq delims=" %%i in (`"%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "vs=%%i"
if not defined vs exit /b 1
call "%vs%\VC\Auxiliary\Build\vcvars64.bat" || exit /b 1
set "CXX=cl.exe"
python -B halo\test_cli.py "%~1" -v
exit /b %errorlevel%
