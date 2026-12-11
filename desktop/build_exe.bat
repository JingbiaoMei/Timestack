@echo off
setlocal EnableExtensions
rem Build the standalone Windows app (no Python needed on the target PC). Result:
rem   dist\TimelapseStudio\TimelapseStudio.exe        the app
rem   dist\TimelapseStudio\tlstudio.exe               console tool: --batch, --self-test, --help
rem   dist\TimelapseStudio-<version>-windows-x64.zip  the folder, zipped for sharing
rem Copy the WHOLE dist\TimelapseStudio folder: the .exe files need the _internal folder next to them.
rem The build is tested automatically (self-test + window smoke test); add --skip-tests to skip that.
cd /d "%~dp0"
call "%~dp0run_windows.bat" --setup-only || exit /b 1
"%~dp0.venv\Scripts\python.exe" -m pip install --disable-pip-version-check "pyinstaller>=6.10" || goto fail
"%~dp0.venv\Scripts\python.exe" "%~dp0scripts\build_app.py" %* || goto fail
echo.
echo Built: dist\TimelapseStudio\TimelapseStudio.exe
if not defined TLS_NO_PAUSE pause
exit /b 0

:fail
echo Build failed - see the messages above.
if not defined TLS_NO_PAUSE pause
exit /b 1
