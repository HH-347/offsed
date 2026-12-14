@echo off
chcp 65001 >nul
cd /d "%~dp0"
set "OFFSED=%~dp0..\offsed.exe"
if exist "%~dp0offsed.exe" set "OFFSED=%~dp0offsed.exe"
if not exist "%OFFSED%" set "OFFSED=offsed"

echo === 1. dump: all text in the Word, PowerPoint and Excel examples ===
"%OFFSED%" dump invitation.docx
"%OFFSED%" dump deck.pptx
"%OFFSED%" dump budget.xlsx
echo.
echo === 2. replace: ACME -^> Globex in deck.pptx and budget.xlsx, saved in output ===
"%OFFSED%" replace ACME Globex deck.pptx budget.xlsx -o output
echo.
echo === 3. fill: one invitation per guest in guests.csv, saved in output ===
"%OFFSED%" fill invitation.docx guests.csv -o output --name "{{name}} invitation"
echo.
echo Done. Opening the output folder...
start "" "%~dp0output"
pause
