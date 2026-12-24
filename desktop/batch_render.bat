@echo off
setlocal EnableExtensions
rem Render many sequences without opening the app (running from source).
rem Drag one or more image-sequence folders onto this file, or run:
rem   batch_render.bat "E:\seq1" "E:\seq2" --size 1920x1080 --codec h265
rem Each folder uses the settings saved for it in the app (curve, anchors, output), or the defaults.
rem With the downloaded app, use tlstudio.exe --batch ... instead.
cd /d "%~dp0"
call "%~dp0run_windows.bat" --setup-only || exit /b 1
if "%~1"=="" (
    echo Drag one or more image-sequence folders onto batch_render.bat.
    echo Options can be added on the command line, e.g.  batch_render.bat "E:\seq" --size 1920x1080 --codec h265
    if not defined TLS_NO_PAUSE pause
    exit /b 1
)
"%~dp0.venv\Scripts\python.exe" "%~dp0launch.py" --batch %*
set "RC=%ERRORLEVEL%"
echo.
if not defined TLS_NO_PAUSE pause
exit /b %RC%
