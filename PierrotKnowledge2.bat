@echo off
rem PierrotKnowledge2 - this application's own command.
rem
rem Named after the app rather than "okf", which is a short generic word and
rem likely to collide with another tool on the same PATH. Everything after the
rem command name is passed straight through:
rem
rem   PierrotKnowledge2 Update
rem   PierrotKnowledge2 Update --apply
rem   PierrotKnowledge2 ui
rem
rem Kept to plain ASCII with no parenthesised blocks: cmd.exe parses this file
rem line by line in whatever code page the console happens to be in, and a
rem multi-byte character inside an if-block loses the closing paren.

setlocal
set "ROOT=%~dp0"

if exist "%ROOT%build\cli\okf.exe" goto :compiled

rem No executable yet: an install that ran on Bun until 0.11 has just been
rem updated, or setup never ran. Install it once, then carry on.
rem To stderr: whoever runs this command may be reading its output.
powershell -NoProfile -ExecutionPolicy Bypass -File "%ROOT%scripts\setup.ps1" -BinariesOnly 1>&2
if errorlevel 1 exit /b 1

:compiled
"%ROOT%build\cli\okf.exe" %*
exit /b %ERRORLEVEL%
