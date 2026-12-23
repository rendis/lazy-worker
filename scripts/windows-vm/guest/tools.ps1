# The build tools of Lazy Worker, each checked by its signature or its published hash. It can run again.
$ErrorActionPreference = 'Continue'; $ProgressPreference = 'SilentlyContinue'
$d = 'C:\lw-tools'; New-Item $d -ItemType Directory -Force | Out-Null
function Signed($f) { $s = Get-AuthenticodeSignature $f; "$f $($s.Status) $($s.SignerCertificate.Subject)"; if ($s.Status -ne 'Valid') { throw "bad signature: $f" } }
if (-not (Test-Path 'C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\MSVC')) {
  curl.exe -fsSL -o "$d\vs.exe" https://aka.ms/vs/17/release/vs_BuildTools.exe; Signed "$d\vs.exe"
  $p = Start-Process "$d\vs.exe" -Wait -PassThru -ArgumentList '--quiet --wait --norestart --nocache --add Microsoft.VisualStudio.Component.VC.Tools.ARM64 --add Microsoft.VisualStudio.Component.VC.Tools.x86.x64 --add Microsoft.VisualStudio.Component.Windows11SDK.26100 --add Microsoft.VisualStudio.Component.VC.Llvm.Clang'
  "vs exit $($p.ExitCode)"
}
if (-not (Test-Path "$env:USERPROFILE\.cargo\bin\rustc.exe")) {
  # Under any other name this program acts as `rustup` itself.
  curl.exe -fsSL -o "$d\rustup-init.exe" https://static.rust-lang.org/rustup/dist/aarch64-pc-windows-msvc/rustup-init.exe
  $want = ((curl.exe -fsSL https://static.rust-lang.org/rustup/dist/aarch64-pc-windows-msvc/rustup-init.exe.sha256) -split '\s')[0]
  if ((Get-FileHash "$d\rustup-init.exe").Hash -ne $want) { throw 'rustup hash' }
  & "$d\rustup-init.exe" -y --default-toolchain stable --profile minimal -c clippy 2>&1 | Out-String
}
if (-not (Test-Path 'C:\Program Files\nodejs\node.exe')) {
  $sums = curl.exe -fsSL https://nodejs.org/dist/latest-v22.x/SHASUMS256.txt
  $line = $sums | Where-Object { $_ -match 'arm64\.msi$' } | Select-Object -First 1; $hash, $name = $line -split '\s+'
  curl.exe -fsSL -o "$d\node.msi" "https://nodejs.org/dist/latest-v22.x/$name"
  if ((Get-FileHash "$d\node.msi").Hash -ne $hash) { throw 'node hash' }
  (Start-Process msiexec -Wait -PassThru -ArgumentList "/i $d\node.msi /qn /norestart").ExitCode
}
& "$env:USERPROFILE\.cargo\bin\rustc.exe" -Vv; & 'C:\Program Files\nodejs\node.exe' -v
Get-ChildItem 'C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\MSVC' | Select-Object Name
'tools done'
