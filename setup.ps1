param([switch]$Samples)
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
function Get-GrainstrideAsset($Url, $Path, $Hash) {
    if (!(Test-Path -LiteralPath $Path)) {
        Invoke-WebRequest -Uri $Url -OutFile "$Path.partial"
        if ((Get-FileHash -LiteralPath "$Path.partial").Hash -ne $Hash) { throw "Download checksum mismatch for $Path" }
        Move-Item -LiteralPath "$Path.partial" -Destination $Path
    }
    if ((Get-FileHash -LiteralPath $Path).Hash -ne $Hash) { throw "Local checksum mismatch for $Path" }
}
try {
    New-Item -ItemType Directory -Force vendor | Out-Null
    Get-GrainstrideAsset 'https://www.libraw.org/data/LibRaw-0.22.3-Win64.zip' 'vendor/libraw.zip' '4E2213A0B10E32199A30B9114A61376CDB40F94DF861262B4A6DCA659701276B'
    if (!(Test-Path vendor/LibRaw-0.22.3/bin/libraw.dll)) {
        Expand-Archive -LiteralPath vendor/libraw.zip -DestinationPath vendor
    }
    # AV1 acceleration on x86-64 uses NASM at compile time only.
    Get-GrainstrideAsset 'https://www.nasm.us/pub/nasm/releasebuilds/2.16.03/win64/nasm-2.16.03-win64.zip' 'vendor/nasm.zip' '3EE4782247BCB874378D02F7EAB4E294A84D3D15F3F6EE2DE2F47A46AA7226E6'
    if (!(Test-Path vendor/nasm-2.16.03/nasm.exe)) {
        Expand-Archive -LiteralPath vendor/nasm.zip -DestinationPath vendor
    }
    if (!(Test-Path .cargo/config.toml)) {
        New-Item -ItemType Directory -Force .cargo | Out-Null
        Set-Content .cargo/config.toml -Encoding ascii -Value '[env]','NASM = {value = "vendor/nasm-2.16.03/nasm.exe", relative = true}'
    }
    if ($Samples) {
        New-Item -ItemType Directory -Force samples | Out-Null
        foreach ($row in Import-Csv samples.csv) {
            if ($row.File -ne [IO.Path]::GetFileName($row.File) -or $row.URL -notlike 'https://raw.pixls.us/getfile.php/*') {throw 'Invalid sample'}
            Get-GrainstrideAsset $row.URL "samples/$($row.File)" $row.SHA256
        }
    }
} finally { Pop-Location }
