"""Build a per-user Windows x64 MSI from an explicit file list. Python 3.11+."""
from pathlib import Path
import hashlib
import subprocess
import tomllib
import uuid
import xml.etree.ElementTree as ET
from notices import notices, source

NAME = "FastBridge Photo Viewer"
VERSION = tomllib.loads(source("Cargo.toml").decode())["package"]["version"]
UPGRADE = uuid.UUID("2f2bfa8d-fc99-4c12-838e-4d54787429f0")
WIX = Path("target/wix")
OUT = Path("target/installer")
OUT.mkdir(parents=True, exist_ok=True)
OUTFILE = OUT / f"FastBridge-Photo-Viewer-{VERSION}-x64.msi"
if hashlib.sha256(source("target/wix.zip")).hexdigest() != "6ac824e1642d6f7277d0ed7ea09411a508f6116ba6fae0aa5f2c7daa2ff43d31":
    raise ValueError("Expected the WiX 3.14.1 binaries archive")
raw = Path("vendor/LibRaw-0.22.3")
if (raw/"bin/libraw.dll").read_bytes() != source("target/release/libraw.dll"):
    raise ValueError("LibRaw mismatch")
(OUT/"Cargo.txt").write_bytes(notices(source("THIRD-PARTY.csv"), "win"))
license_text = source("LICENSE").decode().replace("\r","").replace("\n",r"\par ")
(OUT/"license.rtf").write_text(r"{\rtf1\ansi\deff0{\fonttbl{\f0 Segoe UI;}}\fs18 "
    + license_text + r"\par Third-party components retain their own licences. See NOTICES.md in the application folder.}", encoding="ascii")

def add(parent, tag, **attrs):
    return ET.SubElement(parent, tag, attrs)

xml = ET.Element("Wix", xmlns="http://schemas.microsoft.com/wix/2006/wi")
product = add(xml, "Product", Id="*", Name=NAME, Manufacturer="miron-p", Language="1033",
              Version=VERSION, UpgradeCode=str(UPGRADE))
add(product, "Package", InstallerVersion="500", Compressed="yes", InstallScope="perUser", Platform="x64")
add(product, "MajorUpgrade", DowngradeErrorMessage="A newer version is already installed.")
add(product, "MediaTemplate", EmbedCab="yes", CompressionLevel="high")
add(product, "Icon", Id="App.ico", SourceFile="assets/fastbridge.ico")
add(product, "Property", Id="ARPPRODUCTICON", Value="App.ico")
add(product, "Property", Id="ARPURLINFOABOUT", Value="https://github.com/miron-p/fastbridge-photo-viewer")
add(product, "UIRef", Id="WixUI_Minimal")
add(product, "WixVariable", Id="WixUILicenseRtf", Value=str(OUT/"license.rtf"))
root = add(product, "Directory", Id="TARGETDIR", Name="SourceDir")
add(root, "Directory", Id="DesktopFolder")
add(root, "Directory", Id="ProgramMenuFolder")
local = add(root, "Directory", Id="LocalAppDataFolder")
programs = add(local, "Directory", Id="UserPrograms", Name="Programs")
app = add(programs, "Directory", Id="INSTALLDIR", Name=NAME)
legal = add(app, "Directory", Id="Notices", Name="notices")
feature = add(product, "Feature", Id="Main", Title=NAME, Level="1")

def component(directory):
    key = directory.get("Id")
    item = add(directory, "Component", Id="Cmp"+key, Guid=str(uuid.uuid5(UPGRADE,key)), Win64="yes")
    add(item, "RegistryValue", Root="HKCU", Key=r"Software\FastBridge Photo Viewer",
        Name=key, Value=VERSION, Type="string", KeyPath="yes")
    add(item, "RemoveFolder", Id="Clean"+key, On="uninstall")
    add(feature, "ComponentRef", Id="Cmp"+key)
    return item

def install(item, path, name=None):
    source(str(path))
    filename = name or Path(path).name
    return add(item, "File", Id="File"+hashlib.sha256(filename.encode()).hexdigest()[:20],
               Source=str(path), Name=filename)

main = component(app)
exe = install(main, "target/release/fastbridge.exe")
for dest in ["ProgramMenuFolder", "DesktopFolder"]:
    add(exe, "Shortcut", Id="Launch"+dest, Directory=dest, Name=NAME, WorkingDirectory="INSTALLDIR",
        Icon="App.ico", Description="A fast desktop photo viewer, built with Rust.")
for path in ["target/release/libraw.dll","LICENSE","README.md","NOTICES.md","HISTORY.md","RECOVERY.md",
             "BROWSER-1.0.md","COLOUR-1.0.md","EXPORT-1.0.md","IMPORT-1.0.md","MERGE-1.0.md",
             "METADATA-1.0.md","MIGRATION-1.0.md","PLACES-1.0.md"]:
    install(main,path)
deps = component(legal)
install(deps,OUT/"Cargo.txt")
install(deps,"THIRD-PARTY.csv")
for filename in ["COPYRIGHT", "LICENSE.CDDL", "LICENSE.LGPL"]:
    install(deps,raw/filename,"LibRaw-"+filename+".txt")
share = Path("vendor/lensfun-0.3.4/usr/share")
if share.exists():
    install(deps,share/"doc/liblensfun-data-v1/copyright","Lensfun.txt")
    lenses = component(add(app, "Directory", Id="Lenses", Name="lenses"))
    data = share/"lensfun/version_1"
    files = sorted(data.glob("*.xml"))
    if len(files) != 55:
        raise ValueError("Expected the complete Lensfun 0.3.4 dataset")
    for path in files + [data/"timestamp.txt"]:
        install(lenses,path)

ET.indent(xml)
ET.ElementTree(xml).write(OUT/"app.wxs",encoding="utf-8",xml_declaration=True)
subprocess.run([WIX/"candle.exe","-nologo","-arch","x64","-out",OUT/"app.wixobj",OUT/"app.wxs"],check=True)
subprocess.run([WIX/"light.exe","-nologo","-ext","WixUIExtension","-cultures:en-us",
                "-spdb","-sval","-out",OUTFILE,OUT/"app.wixobj"],check=True)
digest = hashlib.sha256(OUTFILE.read_bytes()).hexdigest()
(OUT/"SHA256SUMS.txt").write_text(f"{digest}  {OUTFILE.name}\n",encoding="ascii")
print(OUTFILE, digest)

