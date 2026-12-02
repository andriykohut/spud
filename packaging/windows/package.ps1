<#
Builds spud for 64-bit Windows and packs it as a per-user installer and a zip:

    packaging/windows/package.ps1 -Version <version> -Notices <notices-file> -OutDir <dir>

writes spud-<version>-windows-x64-setup.exe and spud-<version>-windows-x64.zip into <dir>. Needs the
Visual Studio C++ build tools and Inno Setup 6.7 or later.
#>
param(
    [Parameter(Mandatory)] [string] $Version,
    [Parameter(Mandatory)] [string] $Notices,
    [Parameter(Mandatory)] [string] $OutDir
)
$ErrorActionPreference = 'Stop'

$Notices = (Resolve-Path $Notices).Path
New-Item -ItemType Directory -Force $OutDir | Out-Null
$OutDir = (Resolve-Path $OutDir).Path
Set-Location (Join-Path $PSScriptRoot '..\..')

# The C runtime goes into the exe, so it runs on a Windows without the Visual C++ Redistributable.
$env:RUSTFLAGS = '-C target-feature=+crt-static'
cargo build --release --locked -p spud-fm
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }

$work = Join-Path ([IO.Path]::GetTempPath()) "spud-package-$PID"
$stage = Join-Path $work 'spud'
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item target\release\spud.exe $stage
Copy-Item LICENSE (Join-Path $stage 'LICENSE')
Copy-Item $Notices (Join-Path $stage 'THIRD-PARTY-LICENSES.txt')
Copy-Item crates\app\fonts\OFL.txt (Join-Path $stage 'LICENSE-JetBrains-Mono.txt')
Copy-Item crates\app\icons\kinds\LICENSE (Join-Path $stage 'LICENSE-Lucide.txt')

Compress-Archive -Path $stage -DestinationPath (Join-Path $OutDir "spud-$Version-windows-x64.zip") -Force

$iscc = Get-ChildItem "$env:ProgramFiles\Inno Setup *\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup *\ISCC.exe" -ErrorAction SilentlyContinue |
    Sort-Object { $_.VersionInfo.FileVersionRaw } |
    Select-Object -Last 1
if (-not $iscc) { throw "Inno Setup's ISCC.exe not found" }
& $iscc.FullName "/DAppVersion=$Version" "/DStageDir=$stage" "/O$OutDir" packaging\windows\spud.iss
if ($LASTEXITCODE -ne 0) { throw 'Inno Setup failed' }

Remove-Item -Recurse -Force $work
