@echo off
rem Builds out\PlispModelPreviews.exe with the C# compiler that ships with Windows (.NET Framework 4.x).
rem No SDK or download needed.
setlocal
set CSC=%WINDIR%\Microsoft.NET\Framework64\v4.0.30319\csc.exe
if not exist "%CSC%" (
  echo Could not find %CSC%. It ships with Windows 10 and 11.
  exit /b 1
)
if not exist "%~dp0out" mkdir "%~dp0out"
set REFS=/r:System.dll /r:System.Core.dll /r:System.Drawing.dll /r:System.Windows.Forms.dll /r:System.Xml.dll /r:System.IO.Compression.dll /r:System.IO.Compression.FileSystem.dll
"%CSC%" /nologo /codepage:65001 /optimize+ /platform:x64 /target:winexe /nowarn:1690 /win32icon:"%~dp0assets\icon.ico" /out:"%~dp0out\PlispModelPreviews.exe" %REFS% "%~dp0src\Previews.cs"
exit /b %ERRORLEVEL%
