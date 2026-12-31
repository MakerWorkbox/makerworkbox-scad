"""Stage the integrated Workbox binary for a tagged release or a CI packaging check."""
import os
from pathlib import Path
import platform
import plistlib
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
APP = ROOT / "workbox"
OUTPUT = ROOT / "target/workbox-packages"
NAME = "Maker Workbox"


def version():
    manifest = (APP / "Cargo.toml").read_text(encoding="utf-8")
    number = re.search(r'^version = "([0-9]+[.][0-9]+[.][0-9]+(?:-rc[.][0-9]+)?)"$', manifest, re.M)[1]
    if os.environ.get("GITHUB_REF_TYPE") != "tag":
        return number
    tag = os.environ["GITHUB_REF_NAME"]
    if tag != "workbox-v" + number:
        raise SystemExit(f"Expected workbox-v{number} to match workbox/Cargo.toml")
    return number


def check_binary(binary, system, machine):
    # A cross-compiled binary can differ from the build host.
    if system == "macos":
        subprocess.run(["lipo", binary, "-verify_arch", machine], check=True)
        build = subprocess.check_output(["xcrun", "vtool", "-show-build", binary], text=True)
        minimum = os.environ["MACOSX_DEPLOYMENT_TARGET"]
        if not re.search(rf"^\s*minos\s+{re.escape(minimum)}(?:[.]0)?\s*$", build, re.M):
            raise SystemExit(f"Expected macOS {minimum} as the minimum OS version")
        return
    with binary.open("rb") as file:
        if system == "windows":
            file.seek(60)
            file.seek(int.from_bytes(file.read(4), "little"))
            if file.read(6) != bytes.fromhex("50 45 00 00 64 86"):
                raise SystemExit("Expected a Windows x64 executable")
        else:
            header = file.read(20)
            if header[:6] != bytes.fromhex("7f 45 4c 46 02 01") or header[18:] != bytes.fromhex("3e 00"):
                raise SystemExit("Expected a Linux x64 executable")


def mac_bundle(folder, binary, number):
    bundle = folder / (NAME + ".app")
    contents = bundle / "Contents"
    (contents / "MacOS").mkdir(parents=True)
    (contents / "Resources").mkdir()
    shutil.copy2(binary, contents / "MacOS" / NAME)
    shutil.copy2(ROOT / "desktop/icons/icon.icns", contents / "Resources/icon.icns")
    base = number.split("-")[0]
    info = {
        "CFBundleName": NAME,
        "CFBundleExecutable": NAME,
        "CFBundleIconFile": "icon.icns",
        "CFBundleIdentifier": "com.makerworkbox.workbox",
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": base,
        "CFBundleVersion": base,
        "LSMinimumSystemVersion": os.environ["MACOSX_DEPLOYMENT_TARGET"],
        "NSHighResolutionCapable": True,
    }
    (contents / "Info.plist").write_bytes(plistlib.dumps(info))
    subprocess.run(["codesign", "--force", "--sign", "-", bundle], check=True)
    subprocess.run(["codesign", "--verify", "--strict", bundle], check=True)


def package(target, number):
    machine = platform.machine().lower().replace("amd64", "x86_64")
    system = {"win32": "windows", "darwin": "macos", "linux": "linux"}[sys.platform]
    if target != f"{system}-{machine}":
        raise SystemExit(f"Expected {target}, running on {system}-{machine}")
    filename = "makerworkbox-desktop" + (".exe" if system == "windows" else "")
    binary = APP / "target/release" / filename
    check_binary(binary, system, machine)
    OUTPUT.mkdir(parents=True, exist_ok=True)
    prefix = f"makerworkbox-{number}-{target}"
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp) / NAME
        folder.mkdir()
        shutil.copy2(ROOT / "LICENSE", folder / "LICENSE.txt")
        shutil.copy2(APP / "licenses.txt", folder / "libraries.txt")
        shutil.copy2(APP / "models/NOTICE.txt", folder / "NOTICE.txt")
        shutil.copy2(APP / "README.md", folder / "README.md")
        if system == "macos":
            mac_bundle(folder, binary, number)
            archive_path = OUTPUT / (prefix + ".zip")
            subprocess.run(["ditto", "-c", "-k", "--keepParent", folder, archive_path], check=True)
        else:
            shutil.copy2(binary, folder / filename)
            if system == "linux":
                with tarfile.open(OUTPUT / (prefix + ".tar.gz"), "w:gz") as archive:
                    archive.add(folder, arcname=NAME)
            else:
                with zipfile.ZipFile(OUTPUT / (prefix + ".zip"), "w", zipfile.ZIP_DEFLATED) as archive:
                    for file in folder.iterdir():
                        archive.write(file, arcname=NAME + "/" + file.name)


if __name__ == "__main__":
    release = version()
    if sys.argv[1] != "check":
        package(sys.argv[1], release)
