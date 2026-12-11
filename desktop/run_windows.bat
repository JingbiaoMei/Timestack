@echo off
setlocal EnableExtensions
rem Timelapse Studio launcher for running from source on Windows.
rem The first run creates a private Python environment (.venv) next to this file and installs the
rem packages (a few minutes). Later runs start straight away; packages are updated automatically
rem when requirements.txt changes.
rem   run_windows.bat                open the app
rem   run_windows.bat "E:\seq"       open the app on a folder (or drag a folder onto this file)
rem   run_windows.bat --setup-only   install / update without starting
rem Set TLS_NO_PAUSE=1 to never wait for a key press (scripts, CI).
cd /d "%~dp0"
title Timelapse Studio
set "VENV=%~dp0.venv"
set "STAMP=%VENV%\.installed"
set "FRESH="

if not exist "%VENV%\Scripts\python.exe" goto create
if not exist "%STAMP%" goto install
fc /b "%~dp0requirements.txt" "%STAMP%" >nul 2>nul && goto installed
echo requirements.txt changed - updating the Python packages...
goto install

:create
echo Setting up Timelapse Studio (first run only, takes a few minutes)...
set "PY="
rem Prefer Python versions with known-good wheels for every dependency, newest first.
for %%P in ("py -3.13" "py -3.12" "py -3.14" "py -3.11" "py -3.10" "py -3" "python") do (
    if not defined PY (
        %%~P -c "import sys; sys.exit(0 if sys.version_info >= (3, 10) else 1)" >nul 2>nul && set "PY=%%~P"
    )
)
if not defined PY goto nopython
echo Using: %PY%
%PY% -m venv "%VENV%" || goto fail
set "FRESH=1"

:install
"%VENV%\Scripts\python.exe" -m pip install --disable-pip-version-check --upgrade pip || goto fail
"%VENV%\Scripts\python.exe" -m pip install --disable-pip-version-check -r "%~dp0requirements.txt" || goto fail
copy /y "%~dp0requirements.txt" "%STAMP%" >nul

:installed
if /i "%~1"=="--setup-only" exit /b 0
start "" "%VENV%\Scripts\pythonw.exe" "%~dp0launch.py" %*
exit /b 0

:nopython
echo.
echo Python 3.10 or newer is required: https://www.python.org/downloads/
echo While installing, tick "Add python.exe to PATH", then run this file again.
echo Or download the ready-made app (no Python needed) from the project's Releases page.
if not defined TLS_NO_PAUSE pause
exit /b 1

:fail
echo.
echo Setup failed - see the messages above. Fix the problem and run this file again.
if defined FRESH if exist "%VENV%" rmdir /s /q "%VENV%"
if not defined TLS_NO_PAUSE pause
exit /b 1
