[CmdletBinding()]
param(
    [string]$ProfileDir = "target/release",
    [string]$OutputDir = "dist"
)
$ErrorActionPreference = 'Stop'
$profilePath = (Resolve-Path -LiteralPath $ProfileDir).Path
$runtime = Join-Path $profilePath 'naui-winappsdk'
foreach ($file in @('naui-winappsdk.manifest','Microsoft.ui.xaml.dll','WindowsAppSDK-LICENSE.txt','WindowsAppSDK-NOTICE.txt')) {
    if (!(Test-Path -LiteralPath (Join-Path $runtime $file))) {
        throw "Missing $file. Run cargo build --locked --release --features portable first."
    }
}
$null = New-Item -ItemType Directory -Force -Path $OutputDir
$folder = Join-Path $OutputDir 'MicaFocus-win-x64'
if (Test-Path -LiteralPath $folder) {
    throw "Choose a clean -OutputDir. $folder already exists."
}
$null = New-Item -ItemType Directory -Path $folder
Copy-Item -LiteralPath (Join-Path $profilePath 'micafocus.exe') -Destination (Join-Path $folder 'MicaFocus.exe')
Get-ChildItem -LiteralPath $runtime -Force | Copy-Item -Destination $folder -Recurse
Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../README.md') -Destination $folder
$docs = New-Item -ItemType Directory -Path (Join-Path $folder 'docs')
Copy-Item -LiteralPath (Join-Path $PSScriptRoot '../docs/preview.png') -Destination $docs.FullName
$zip = Join-Path $OutputDir 'MicaFocus-win-x64.zip'
[IO.Compression.ZipFile]::CreateFromDirectory((Resolve-Path -LiteralPath $folder).Path, [IO.Path]::GetFullPath($zip),
    [IO.Compression.CompressionLevel]::Optimal, $true)
$hash = (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash.ToLowerInvariant()
"$hash  MicaFocus-win-x64.zip" | Set-Content -LiteralPath "$zip.sha256" -Encoding ascii
Write-Output "SHA-256 $hash"
