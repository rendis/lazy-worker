# Runs a PowerShell file in the desktop session of the person, prints what it wrote and ends with its exit code:
# desk.ps1 <file> <seconds>. A command that arrives over SSH has no desktop of its own.
param([string]$File, [int]$Seconds = 60)
$run = "C:\lw-tools\desk-$([guid]::NewGuid().ToString('N').Substring(0, 8))"
"@echo off`r`nchcp 65001 >nul`r`npowershell -NoProfile -ExecutionPolicy Bypass -File $File > $run.out 2>&1`r`n>$run.done echo %ERRORLEVEL%" | Set-Content -Encoding ascii "$run.cmd"
# Without a window of its own, which would cover the app in a photograph and take its focus.
$action = New-ScheduledTaskAction -Execute conhost.exe -Argument "--headless cmd.exe /c $run.cmd"
$who = New-ScheduledTaskPrincipal -UserId "$env:COMPUTERNAME\$env:USERNAME" -LogonType Interactive
# Windows holds a task back on a battery, and a virtual machine may report one.
$how = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit 0
$name = Split-Path $run -Leaf
Register-ScheduledTask -TaskName $name -Action $action -Principal $who -Settings $how -Force | Out-Null
Start-ScheduledTask -TaskName $name
$end = (Get-Date).AddSeconds($Seconds)
while (-not (Test-Path "$run.done") -and (Get-Date) -lt $end) { Start-Sleep -Milliseconds 300 }
$code = 124
if (Test-Path "$run.done") { $code = [int](Get-Content "$run.done") } else {
  "TIMED OUT after $Seconds s"
  # To stop the task leaves what it started running.
  Get-CimInstance Win32_Process -Filter "Name = 'cmd.exe' AND CommandLine LIKE '%$name.cmd%'" | ForEach-Object { taskkill /T /F /PID $_.ProcessId | Out-Null }
}
Start-Sleep -Milliseconds 200
[Console]::OutputEncoding = [Text.Encoding]::UTF8
Get-Content -Raw -Encoding UTF8 "$run.out"
Unregister-ScheduledTask -TaskName $name -Confirm:$false
Remove-Item "$run.*" -ErrorAction SilentlyContinue
exit $code
