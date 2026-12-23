# Runs once, at the first login of the test machine: gives the Mac that hosts it a way in with an SSH key.
$ErrorActionPreference = 'Continue'
Start-Transcript C:\lw-setup.log -Append

# The guest tools of UTM bring the network driver and the guest agent.
$tools = Get-Volume | Where-Object DriveType -eq 'CD-ROM' | Where-Object DriveLetter | ForEach-Object { Get-ChildItem "$($_.DriveLetter):\" -Filter '*guest-tools*.exe' -ErrorAction SilentlyContinue } | Select-Object -First 1
if ($tools) { Start-Process $tools.FullName -ArgumentList '/S' -Wait } else { Write-Warning 'Guest tools not found' }
for ($i = 0; $i -lt 60 -and -not (Test-Connection 1.1.1.1 -Count 1 -Quiet); $i++) { Start-Sleep 2 }
Get-NetConnectionProfile | Set-NetConnectionProfile -NetworkCategory Private

# The account has no password, which Windows refuses over the network: only the key gets in. An expired one would stop the
# automatic login.
Set-LocalUser -Name lw -PasswordNeverExpires $true
New-Item 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\OOBE' -Force | Out-Null
Set-ItemProperty 'HKLM:\SOFTWARE\Policies\Microsoft\Windows\OOBE' DisablePrivacyExperience 1

# OpenSSH Server, with keys only and for this network only. Windows reads the keys of administrators from this one file,
# and ignores it when anybody else may write to it.
$server = Get-WindowsCapability -Online -Name 'OpenSSH.Server*'
if ($server.State -ne 'Installed') { Add-WindowsCapability -Online -Name $server.Name }
Start-Service sshd; Set-Service sshd -StartupType Automatic
$conf = 'C:\ProgramData\ssh\sshd_config'
$text = @('PasswordAuthentication no', 'KbdInteractiveAuthentication no') + (Get-Content $conf | Where-Object { $_ -notmatch '^\s*#?\s*(PasswordAuthentication|KbdInteractiveAuthentication)\b' })
Set-Content $conf $text -Encoding ascii
$keys = 'C:\ProgramData\ssh\administrators_authorized_keys'
Copy-Item "$PSScriptRoot\key.pub" $keys -Force; attrib -R $keys
icacls $keys /inheritance:r /grant '*S-1-5-32-544:F' /grant '*S-1-5-18:F' | Out-Null
New-ItemProperty 'HKLM:\SOFTWARE\OpenSSH' DefaultShell -Value 'C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe' -Force | Out-Null
Get-NetFirewallRule -Name 'OpenSSH-Server-In-TCP' -ErrorAction SilentlyContinue | Remove-NetFirewallRule
New-NetFirewallRule -Name 'OpenSSH-Server-In-TCP' -DisplayName 'OpenSSH Server (host only)' -Direction Inbound -Protocol TCP -LocalPort 22 -RemoteAddress LocalSubnet -Action Allow | Out-Null

powercfg /change standby-timeout-ac 0; powercfg /change monitor-timeout-ac 0
Restart-Service sshd
Stop-Transcript
New-Item C:\lw-tools -ItemType Directory -Force | Out-Null
New-Item C:\lw-tools\ready -ItemType File -Force | Out-Null
