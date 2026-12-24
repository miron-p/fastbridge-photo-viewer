"""Build a Windows MSI and portable ZIP from an explicit file list. Python 3.11+."""
import argparse
import platform
import struct
import zipfile
from pathlib import Path
import hashlib
import subprocess
import tomllib
import uuid
import xml.etree.ElementTree as ET
from notices import notices, source

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--arch", choices=["arm64","x64"],
                    default="arm64" if platform.machine().lower()=="arm64" else "x64")
parser.add_argument("--autoplay", action="store_true", help="Build an all-users installer with Windows camera and card AutoPlay support")
args = parser.parse_args()
ARCH = args.arch
AUTOPLAY = args.autoplay
NAME = "FastBridge Photo Viewer"
VERSION = tomllib.loads(source("Cargo.toml").decode())["package"]["version"]
UPGRADE = uuid.UUID("2f2bfa8d-fc99-4c12-838e-4d54787429f0")
WIX = Path("target/wix")
OUT = Path("target/installer-autoplay" if AUTOPLAY else "target/installer")
OUT.mkdir(parents=True, exist_ok=True)
STEM = f"FastBridge-Photo-Viewer-{VERSION}-{ARCH}"
OUTFILE = OUT / (STEM + ("-AutoPlay.msi" if AUTOPLAY else ".msi"))
PORTABLE = OUT / (STEM + ".zip")
for filename in ("fastbridge.exe", "libraw.dll"):
    data = source("target/release/" + filename)
    pe, = struct.unpack_from("<I", data, 60)
    signature, machine = struct.unpack_from("<4sH", data, pe)
    if signature != b"PE\0\0" or machine != {"x64":0x8664,"arm64":0xaa64}[ARCH]:
        raise ValueError(f"{filename} is not a Windows {ARCH} image")
    if filename.endswith(".exe") and (VERSION + "\0").encode("utf-16le") not in data:
        raise ValueError("Rebuild fastbridge.exe to match Cargo.toml before packaging")
del data
if hashlib.sha256(source("target/wix.zip")).hexdigest() != "6ac824e1642d6f7277d0ed7ea09411a508f6116ba6fae0aa5f2c7daa2ff43d31":
    raise ValueError("Expected the WiX 3.14.1 binaries archive")
raw = Path("vendor/arm64" if ARCH == "arm64" else "vendor") / "LibRaw-0.22.3"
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
add(product, "Package", InstallerVersion="500", Compressed="yes", InstallScope="perMachine" if AUTOPLAY else "perUser", Platform=ARCH)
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
if AUTOPLAY:
    programs = add(root, "Directory", Id="ProgramFiles64Folder")
else:
    local = add(root, "Directory", Id="LocalAppDataFolder")
    programs = add(local, "Directory", Id="UserPrograms", Name="Programs")
app = add(programs, "Directory", Id="INSTALLDIR", Name=NAME)
legal = add(app, "Directory", Id="Notices", Name="notices")
feature = add(product, "Feature", Id="Main", Title=NAME, Level="1")

# MSI upgrades remove the previous architecture before writing shared paths.
# Reject a second installation of the same version under a different product ID.
upgrade = add(product, "Upgrade", Id=str(UPGRADE))
add(upgrade, "UpgradeVersion", Minimum=VERSION, Maximum=VERSION, IncludeMinimum="yes",
    IncludeMaximum="yes", OnlyDetect="yes", Property="SAMEVERSION")
add(product, "Condition", Message="Remove the existing FastBridge installation before switching architectures or reinstalling this version.").text = "Installed OR NOT SAMEVERSION"

def component(directory):
    key = directory.get("Id")
    item = add(directory, "Component", Id="Cmp"+key, Guid=str(uuid.uuid5(UPGRADE, "machine"+ARCH+key if AUTOPLAY else (key if ARCH=="x64" else ARCH+key))), Win64="yes")
    add(item, "RegistryValue", Root="HKLM" if AUTOPLAY else "HKCU", Key=r"Software\FastBridge Photo Viewer",
        Name=key, Value=VERSION, Type="string", KeyPath="yes")
    add(item, "RemoveFolder", Id="Clean"+key, On="uninstall")
    add(feature, "ComponentRef", Id="Cmp"+key)
    return item

payload = {}
folders = {"CmpINSTALLDIR":"", "CmpNotices":"notices/", "CmpLenses":"lenses/"}
def install(item, path, name=None):
    source(str(path))
    filename = name or Path(path).name
    payload[folders[item.get("Id")]+filename] = path
    return add(item, "File", Id="File"+hashlib.sha256(filename.encode()).hexdigest()[:20],
               Source=str(path), Name=filename)

main = component(app)
exe = install(main, "target/release/fastbridge.exe")
if AUTOPLAY:
    # MSI owns the registration and removes it on uninstall. Windows owns the user's choice.
    flag = OUT/"autoplay.flag"
    flag.write_text("Windows AutoPlay registration", encoding="ascii")
    add(main, "File", Id="AutoplayFlag", Name=flag.name, Source=str(flag))
    base = r"Software\Microsoft\Windows\CurrentVersion\Explorer\AutoplayHandlers"
    def reg(key, value, name=None):
        attrs = dict(Root="HKLM", Key=key, Value=value, Type="string")
        if name is not None:
            attrs["Name"] = name
        add(main, "RegistryValue", **attrs)
    prog = "FastBridge.PhotoImport"
    binary = "[#" + exe.get("Id") + "]"
    reg("Software\\Classes\\" + prog + r"\shell\import\command", '"' + binary + '" --autoplay')
    for handler, events in {
        "FastBridgeImportCard": ["ShowPicturesOnArrival", "MixedContentOnArrival", "StorageOnArrival"],
        "FastBridgeImportCamera": [r"WPD\Source\{"+guid+"}" for guid in (
            "4AD2C85E-5E2D-45E5-8864-4F229E3C6CF0", "9261B03C-3D78-4519-85E3-02C5E1F50BB9",
            "EF2107D5-A52A-4243-A26B-62D4176D7603")],
    }.items():
        for label, value in dict(Action="Import photos", Provider=NAME, DefaultIcon=binary+",0",
                                 InvokeProgID=prog, InvokeVerb="import").items():
            reg(base+"\\Handlers\\"+handler, value, label)
        for event in events:
            reg(base+"\\EventHandlers\\"+event, "", handler)
for dest in ["ProgramMenuFolder", "DesktopFolder"]:
    add(exe, "Shortcut", Id="Launch"+dest, Directory=dest, Name=NAME, WorkingDirectory="INSTALLDIR",
        Icon="App.ico", Description="A fast desktop photo viewer, built with Rust.")
for path in ["target/release/libraw.dll","LICENSE","README.md","RELEASE-1.9.5.md","NOTICES.md","HISTORY.md","RECOVERY.md",
             "WORKFLOW-1.9.md","GALLERIES-1.9.md","DETAIL-1.9.md","VERSIONS-1.9.md","EDITING.md","MASKS-1.3.md","PERF-1.3.md","ROADMAP-2.0.md",
             "BROWSER-1.0.md","COLOUR-1.0.md","EXPORT-1.0.md","IMPORT-1.0.md","MERGE-1.0.md",
             "METADATA-1.0.md","MIGRATION-1.0.md","MASK-XMP-INTEROP.md","PLACES-1.0.md",
             "RAW.md","RAW-PLAN.md","RAW-cameras.html","RAW-cameras.csv","raw-compatibility.csv",
             "raw-1.2.2.csv","samples.csv"]:
    install(main,path)
traces = component(add(app, "Directory", Id="PerformanceData", Name="tools"))
folders["CmpPerformanceData"] = "tools/"
for trace in ["perf13_windows_x64.csv", "perf13_windows_x64_final.csv", "perf13_windows_x64_release.csv", "perf18_windows_x64.csv", "perf181_windows_x64.csv", "perf19_windows_x64.csv"]:
    install(traces, Path("tools") / trace)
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
subprocess.run([WIX/"candle.exe","-nologo","-arch",ARCH,"-out",OUT/"app.wixobj",OUT/"app.wxs"],check=True)
subprocess.run([WIX/"light.exe","-nologo","-ext","WixUIExtension","-cultures:en-us",
                "-spdb","-sval","-out",OUTFILE,OUT/"app.wixobj"],check=True)
with zipfile.ZipFile(PORTABLE, "w", compression=zipfile.ZIP_DEFLATED) as archive:
    for dest,path in sorted(payload.items()):
        archive.writestr(STEM+"/"+dest, source(str(path)))
    archive.writestr(STEM+"/portable.flag", b"")
    archive.writestr(STEM+"/PORTABLE.txt", (
        "Extract this folder to a writable location and run fastbridge.exe.\r\n"
        "Your catalog and previews are stored in UserData. Back it up before replacing this folder.\r\n"
        "Do not redistribute the folder after use. It may contain private data.\r\n"))
with (OUT/"SHA256SUMS.txt").open("w",encoding="ascii",newline="\n") as checksums:
    for artifact in (OUTFILE, PORTABLE):
        digest = hashlib.sha256(artifact.read_bytes()).hexdigest()
        checksums.write(f"{digest}  {artifact.name}\n")
        print(artifact, digest)
