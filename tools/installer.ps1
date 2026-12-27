# Builds the installer from target/release/sweep.exe: target/installer/Sweep-Setup-VERSION.exe
$ErrorActionPreference = 'Stop'
$version = (Select-String -Path "$PSScriptRoot/../Cargo.toml" -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$numbers = $version -replace '-[a-z]+\.', '.'       # 2.0.0-rc.1 is 2.0.0.1 for Windows
& "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" /Q "/DAppVersion=$version" "/DNumbers=$numbers" "$PSScriptRoot\..\installer\Sweep.iss"
if ($LASTEXITCODE -ne 0) { throw "Inno Setup: exit code $LASTEXITCODE" }
$setup = Get-Item "$PSScriptRoot/../target/installer/Sweep-Setup-$version.exe"
"$($setup.Name): $([math]::Round($setup.Length / 1MB, 2)) MB"
