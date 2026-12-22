param(
    [switch]$Samples,
    [switch]$Installer,
    [ValidateSet('x64','arm64')][string]$Arch = $(if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64' -or $env:PROCESSOR_ARCHITEW6432 -eq 'ARM64') {'arm64'} else {'x64'})
)
$ErrorActionPreference = 'Stop'
Push-Location $PSScriptRoot
function Get-FastBridgeAsset($Url, $Path, $Hash) {
    if (!(Test-Path -LiteralPath $Path)) {
        for ($attempt = 1; $attempt -le 4; $attempt++) {
            try {
                Invoke-WebRequest -Uri $Url -OutFile "$Path.partial" -TimeoutSec 120 -ErrorAction Stop
                break
            } catch {
                if ($attempt -eq 4) { throw "Download failed for $Path after $attempt attempts. $($_.Exception.Message)" }
                $delay = 2 -shl ($attempt - 1)
                Write-Warning "Download failed for $Path (attempt $attempt). Retrying in $delay seconds."
                Start-Sleep -Seconds $delay
            }
        }
        if ((Get-FileHash -LiteralPath "$Path.partial").Hash -ne $Hash) { throw "Download checksum mismatch for $Path" }
        Move-Item -LiteralPath "$Path.partial" -Destination $Path
    }
    if ((Get-FileHash -LiteralPath $Path).Hash -ne $Hash) { throw "Local checksum mismatch for $Path" }
}
try {
    New-Item -ItemType Directory -Force vendor | Out-Null
    Get-FastBridgeAsset 'https://www.libraw.org/data/LibRaw-0.22.3-Win64.zip' 'vendor/libraw.zip' '4E2213A0B10E32199A30B9114A61376CDB40F94DF861262B4A6DCA659701276B'
    if ($Arch -eq 'arm64') {
        # The pinned upstream archive contains the full source alongside x64 binaries.
        # Extract source into a separate tree. Never reuse the x64 DLL or import library.
        $base = 'vendor/arm64/LibRaw-0.22.3'
        New-Item -ItemType Directory -Force "$base/bin","$base/lib","$base/object" | Out-Null
        tar.exe -xf vendor/libraw.zip -C vendor/arm64 --exclude '*/bin/*' --exclude '*/lib/*' --exclude '*/object/*'
        if ($LASTEXITCODE -ne 0) {throw 'LibRaw source extraction failed'}
        $vswhere = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio\Installer\vswhere.exe'
        $vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.ARM64 -property installationPath
        if (!$vs) {throw 'Install Visual Studio C++ ARM64 build tools with a Windows SDK'}
        $vsdev = Join-Path $vs 'Common7\Tools\VsDevCmd.bat'
        $hostArch = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64') {'arm64'} else {'x64'}
        Push-Location $base
        try {
            & $env:ComSpec /d /c ('call "{0}" -no_logo -arch=arm64 -host_arch={1} && nmake /nologo /A /F Makefile.msvc bin\libraw.dll' -f $vsdev,$hostArch)
            if ($LASTEXITCODE -ne 0) {throw 'ARM64 LibRaw build failed'}
        } finally { Pop-Location }
    } else {
        if (!(Test-Path vendor/LibRaw-0.22.3/bin/libraw.dll)) {
            Expand-Archive -LiteralPath vendor/libraw.zip -DestinationPath vendor
        }
        # AV1 acceleration on x86-64 uses NASM at compile time only.
        Get-FastBridgeAsset 'https://www.nasm.us/pub/nasm/releasebuilds/2.16.03/win64/nasm-2.16.03-win64.zip' 'vendor/nasm.zip' '3EE4782247BCB874378D02F7EAB4E294A84D3D15F3F6EE2DE2F47A46AA7226E6'
        if (!(Test-Path vendor/nasm-2.16.03/nasm.exe)) {
            Expand-Archive -LiteralPath vendor/nasm.zip -DestinationPath vendor
        }
        if (!(Test-Path .cargo/config.toml)) {
            New-Item -ItemType Directory -Force .cargo | Out-Null
            Set-Content .cargo/config.toml -Encoding ascii -Value '[env]','NASM = {value = "vendor/nasm-2.16.03/nasm.exe", relative = true}'
        }
    }
    # Bindgen uses libclang only at build time. Extract the native DLL from
    # a pinned wheel without installing Python packages into the user's system.
    if (!$env:LIBCLANG_PATH) {
        $wheel = "vendor/clang-$Arch.zip"
        if ($Arch -eq 'arm64') {
            Get-FastBridgeAsset 'https://files.pythonhosted.org/packages/71/cf/e01dc4cc79779cd82d77888a88ae2fa424d93b445ad4f6c02bfc18335b70/libclang-18.1.1-py2.py3-none-win_arm64.whl' $wheel '3F0E1F49F04D3CD198985FEA0511576B0AEE16F9FF0E0F0CAD7F9C57EC3C20E8'
        } else {
            Get-FastBridgeAsset 'https://files.pythonhosted.org/packages/0b/2d/3f480b1e1d31eb3d6de5e3ef641954e5c67430d5ac93b7fa7e07589576c7/libclang-18.1.1-py2.py3-none-win_amd64.whl' $wheel '4DD2D3B82FAB35E2BF9CA717D7B63AC990A3519C7E312F19FA8E86DCC712F7FB'
        }
        New-Item -ItemType Directory -Force vendor/llvm,.cargo | Out-Null
        tar.exe -xf $wheel -C vendor/llvm --strip-components 2 libclang-18.1.1.data/platlib/clang/native/libclang.dll
        if ($LASTEXITCODE -ne 0) {throw 'libclang extraction failed'}
        $config = '.cargo/config.toml'
        $line = 'LIBCLANG_PATH = {value = "vendor/llvm/clang/native", relative = true}'
        if (!(Test-Path $config)) {
            Set-Content $config -Encoding ascii -Value '[env]',$line
        } else {
            $text = Get-Content $config -Raw
            if ($text -notmatch '(?m)^\s*LIBCLANG_PATH\s*=') {
                if ($text -match '(?m)^\[env\]\s*$') {
                    $text = $text -replace '(?m)^\[env\]', "[env]`n$line"
                } else {
                    $text += "`n[env]`n$line`n"
                }
                [IO.File]::WriteAllText((Resolve-Path $config).Path, $text, [Text.UTF8Encoding]::new($false))
            }
        }
    }
    if ($Installer) {
        New-Item -ItemType Directory -Force target | Out-Null
        $data = "vendor/lensfun-0.3.4"
        New-Item -ItemType Directory -Force $data | Out-Null
        Get-FastBridgeAsset 'https://archive.ubuntu.com/ubuntu/pool/universe/l/lensfun/liblensfun-data-v1_0.3.4-2_all.deb' 'target/lenses.deb' 'ACA7548E4EE47DC16F78593F1372E90B07F8BBB880FF3B4AB6DEA647BE8BD5C1'
        tar.exe -xf target/lenses.deb -C target data.tar.zst
        if ($LASTEXITCODE) {throw 'Cannot read the Lensfun archive'}
        tar.exe -xf target/data.tar.zst -C $data
        if ($LASTEXITCODE) {
            # Older versions of Windows tar lack zstd support.
            7z.exe x -y -otarget target/data.tar.zst
            if ($LASTEXITCODE) {throw 'Extracting lens data requires zstd support or a current 7-Zip'}
            tar.exe -xf target/data.tar -C $data
            if ($LASTEXITCODE) {throw 'Cannot extract Lensfun profiles'}
        }
        Get-FastBridgeAsset 'https://github.com/wixtoolset/wix3/releases/download/wix3141rtm/wix314-binaries.zip' 'target/wix.zip' '6AC824E1642D6F7277D0ED7EA09411A508F6116BA6FAE0AA5F2C7DAA2FF43D31'
        Expand-Archive -LiteralPath target/wix.zip -DestinationPath target/wix -Force
    }
    if ($Samples) {
        New-Item -ItemType Directory -Force samples | Out-Null
        foreach ($row in Import-Csv samples.csv) {
            if ($row.File -ne [IO.Path]::GetFileName($row.File) -or $row.URL -notlike 'https://raw.pixls.us/getfile.php/*') {throw 'Invalid sample'}
            Get-FastBridgeAsset $row.URL "samples/$($row.File)" $row.SHA256
        }
    }
} finally { Pop-Location }
