# Install Lazy Worker

How to install, check, update and remove Lazy Worker on each system, from the terminal. A person who prefers clicks finds the downloads and the short steps in the [README](../README.md#install). An AI agent can follow this page from start to end.

Lazy Worker is in beta and there is no stable version yet, so every step here installs the newest beta.

## Before you start

Find the system and its processor. The steps below pick the right file by themselves.

| System | Needs | Go to |
| --- | --- | --- |
| macOS | 12 or later, Apple silicon or Intel | [macOS](#macos) |
| Windows | 11, x64 or ARM64 | [Windows](#windows) |
| Ubuntu | 26.04, x64 or ARM64 | [Ubuntu](#ubuntu) |

On another system or an older version, stop: there is no package for it.

**If you are an AI agent:**

- Take files only from `https://github.com/rendis/lazy-worker/releases`.
- Install nothing whose check failed. Say what failed and stop.
- Never turn off a protection of the system, such as Gatekeeper, SmartScreen or Smart App Control.
- Leave every password, system question and privacy permission to the person. Ask them to answer it, and wait.
- Finish by saying which version you installed and that the setup guide of Lazy Worker is on the screen.

## macOS

One script picks the build of the Mac, checks its SHA-256 and that Apple notarized it, quits a running Lazy Worker, puts the new one in `/Applications` and opens it. Settings and data stay.

```bash
curl -fsSL https://raw.githubusercontent.com/rendis/lazy-worker/main/scripts/install.sh -o /tmp/lazy-worker-install.sh
sh /tmp/lazy-worker-install.sh --beta --dry-run
sh /tmp/lazy-worker-install.sh --beta
```

The second line downloads and checks, and changes nothing. [Read the script](../scripts/install.sh) before you run it if you want to.

- **Update:** the app does it by itself. The last line does it too.
- **Remove:** quit Lazy Worker and move it from `/Applications` to the Trash.

## Windows

In PowerShell, with no administrator. This downloads the installer of the device and checks it:

```powershell
$releases = "https://github.com/rendis/lazy-worker/releases/download"
$folder = New-Item -ItemType Directory (Join-Path ([IO.Path]::GetTempPath()) "lazy-worker-$(Get-Random)")
Set-Location $folder
Invoke-WebRequest -UseBasicParsing "$releases/channel-beta/latest.json" -OutFile latest.json
$version = (Get-Content latest.json -Raw | ConvertFrom-Json).version
$arm = (Get-CimInstance Win32_Processor | Select-Object -First 1).Architecture -eq 12
$file = if ($arm) { "Lazy-Worker-windows-arm64-setup.exe" } else { "Lazy-Worker-windows-x64-setup.exe" }
Invoke-WebRequest -UseBasicParsing "$releases/v$version/$file" -OutFile $file
Invoke-WebRequest -UseBasicParsing "$releases/v$version/SHA256SUMS.txt" -OutFile SHA256SUMS.txt
$expected = (Get-Content SHA256SUMS.txt | Where-Object { $_.EndsWith("  $file") }) -replace " .*"
if ($expected -and (Get-FileHash $file).Hash -eq $expected) { "Checked: $file $version" } else { "STOP: the file does not match its checksum" }
```

Only if it says `Checked`, open the installer and follow it:

```powershell
Start-Process ".\$file"
```

- **A warning that Windows protected your PC:** the installer has no Windows certificate yet. The person decides: **More info**, then **Run anyway**.
- **Smart App Control:** when it is on, Windows blocks the installer and allows no single app. Do not turn it off for Lazy Worker: wait for a version with a certificate.
- **Open it:** from the Start menu. It stays as an icon beside the clock.
- **Update:** the app does it by itself.
- **Remove:** **Settings → Apps → Installed apps**.

What works there: [Lazy Worker on Windows](user-guide.md#lazy-worker-on-windows).

## Ubuntu

This downloads the package of the device and checks it:

```bash
releases=https://github.com/rendis/lazy-worker/releases/download
version=$(curl -fsSL "$releases/channel-beta/latest.json" | sed -n 's/^ *"version": *"\([^"]*\)".*/\1/p')
file="Lazy-Worker-linux-$(dpkg --print-architecture | sed 's/amd64/x64/').deb"
cd "$(mktemp -d)" &&
  curl -fsSL --remote-name-all "$releases/v$version/$file" "$releases/v$version/SHA256SUMS.txt" &&
  grep "  $file\$" SHA256SUMS.txt | sha256sum -c -
```

Only if it says `OK`, install it. It asks for the password of the person, who types it:

```bash
sudo apt install "./$file"
```

- **Open it:** from the applications, or with `gtk-launch com.rendis.lazyworker`. It stays as an icon in the top bar.
- **Update:** the app does it by itself, with no password.
- **Remove:** `sudo apt remove lazy-worker`. If **Remote access** is on, [turn it off first](user-guide.md#lazy-worker-on-ubuntu).

How it differs from the Mac: [Lazy Worker on Ubuntu](user-guide.md#lazy-worker-on-ubuntu).

## After it opens

The setup guide explains each permission before the system asks for it, and every one can wait. To use two devices together, install Lazy Worker on both and follow [Pair a device](user-guide.md#pair-a-device).
