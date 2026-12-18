@echo off
setlocal
cd /d "%~dp0"
where ffprobe.exe >nul 2>nul && where ffmpeg.exe >nul 2>nul && goto ready
echo R-Music Bridge requires FFmpeg. Installing with Windows Package Manager...
winget install --id Gyan.FFmpeg -e --source winget || goto failure
echo Close this window and run this installer again after Windows updates PATH.
pause
exit /b 0
:ready
set "DEST=%LOCALAPPDATA%\Programs\R-Music Bridge"
if not exist "%DEST%" mkdir "%DEST%"
copy /Y "rmusic-bridge.exe" "%DEST%\" || goto failure
powershell -NoProfile -Command "$s=(New-Object -ComObject WScript.Shell).CreateShortcut([IO.Path]::Combine([Environment]::GetFolderPath('Programs'),'R-Music Bridge.lnk')); $s.TargetPath=Join-Path $env:DEST 'rmusic-bridge.exe'; $s.WorkingDirectory=$env:DEST; $s.Save()" || goto failure
start "" "%DEST%\rmusic-bridge.exe"
exit /b 0
:failure
echo Install FFmpeg, close any running R-Music Bridge and try again.
pause
exit /b 1
