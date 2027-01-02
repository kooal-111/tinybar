"""Verify TinyBar's unsigned NSIS debug bundle. Use --inspect on development machines."""

import argparse
import json
import lzma
import os
from pathlib import Path
import struct
import subprocess
import sys
import time
import zlib


ROOT = Path(__file__).resolve().parents[1]
DEBUG = ROOT / "target/debug"
VERSION = json.loads((ROOT / "tauri.conf.json").read_text(encoding="utf-8"))["version"]
SETUP = DEBUG / f"bundle/nsis/TinyBar_{VERSION}_x64-setup.exe"
UNINSTALL = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\TinyBar"


def verify_payload():
    # Tauri temporarily patches this marker when it runs makensis.
    binary = (DEBUG / "tinybar.exe").read_bytes()
    marker = b"__TAURI_BUNDLE_TYPE_VAR_UNK"
    if binary.count(marker) != 1:
        raise ValueError("Expected one Tauri bundle type marker in the debug executable")
    expected = binary.replace(marker, b"__TAURI_BUNDLE_TYPE_VAR_NSS")
    setup = SETUP.read_bytes()
    # NSIS CRC covers everything except the first sector and the checksum itself.
    if zlib.crc32(setup[512:-4]) != struct.unpack_from("<I", setup, -4)[0]:
        raise ValueError("NSIS checksum mismatch")
    start = setup.index(b"\xef\xbe\xad\xdeNullsoftInst") - 4
    header_len, archive_len = struct.unpack_from("<II", setup, start + 20)
    if start + archive_len != len(setup):
        raise ValueError("Unexpected NSIS archive size")
    # The unsigned Tauri installer uses solid LZMA with the size field omitted.
    stream = start + 28
    source = setup[stream:stream + 5] + b"\xff" * 8 + setup[stream + 5:-4]
    decoder = lzma.LZMADecompressor(format=lzma.FORMAT_ALONE, memlimit=128 << 20)
    unpacked = memoryview(decoder.decompress(source, max_length=len(expected) + (32 << 20)))
    if not decoder.eof or struct.unpack_from("<I", unpacked)[0] != header_len:
        raise ValueError("Incomplete NSIS stream or unexpected compression")
    offset = header_len + 4
    matches = 0
    while offset < len(unpacked):
        size = struct.unpack_from("<I", unpacked, offset)[0]
        offset += 4
        if unpacked[offset:offset + size] == expected:
            matches += 1
        offset += size
    if offset != len(unpacked) or matches != 1:
        raise ValueError("Expected exactly one copy of the bundled TinyBar executable")
    print(f"NSIS CRC and TinyBar payload verified ({len(expected):,} bytes)")
    return expected


def registered(key):
    import winreg

    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key):
            return True
    except FileNotFoundError:
        return False


def install_and_remove(expected):
    import winreg

    install = Path(os.environ["LOCALAPPDATA"]) / "TinyBar"
    app = install / "tinybar.exe"
    uninstall = install / "uninstall.exe"
    start_menu = Path(os.environ["APPDATA"]) / "Microsoft/Windows/Start Menu/Programs/TinyBar.lnk"
    desktop = Path(os.environ["USERPROFILE"]) / "Desktop/TinyBar.lnk"
    files = [install, start_menu, desktop]
    if any(p.exists() for p in files) or registered(UNINSTALL) or registered(r"Software\TinyBar\TinyBar"):
        raise RuntimeError("The VM already has a TinyBar installation or preferences")
    subprocess.run([SETUP, "/S"], check=True, timeout=180)
    if not uninstall.is_file():
        raise RuntimeError("NSIS did not create an uninstaller")
    try:
        if app.read_bytes() != expected or not all(p.is_file() for p in (start_menu, desktop)):
            raise RuntimeError("Wrong executable or missing shortcuts after installation")
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, UNINSTALL) as key:
            for name, value in {
                "DisplayName": "TinyBar",
                "DisplayVersion": VERSION,
                "DisplayIcon": f'"{app}"',
                "UninstallString": f'"{uninstall}"',
            }.items():
                if winreg.QueryValueEx(key, name)[0] != value:
                    raise RuntimeError(f"Incorrect uninstall registry field: {name}")
    finally:
        subprocess.run([uninstall, "/S"], check=True, timeout=90)
        # NSIS relaunches the uninstaller from a temporary directory.
        deadline = time.monotonic() + 60
        while registered(UNINSTALL) or any(p.exists() for p in files):
            if time.monotonic() >= deadline:
                raise RuntimeError("Uninstall left files, shortcuts or its registry entry behind")
            time.sleep(0.25)
    print("TinyBar installed and removed in the disposable Windows runner")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--inspect", action="store_true", help="Only inspect the bundle in memory")
    args = parser.parse_args()
    if args.inspect:
        verify_payload()
    elif (
        sys.platform == "win32"
        and os.environ.get("GITHUB_ACTIONS") == "true"
        and os.environ.get("TINYBAR_INSTALLER_RUNNER") == "github-hosted"
    ):
        install_and_remove(verify_payload())
    else:
        parser.error("Installation requires a disposable GitHub-hosted Windows VM. Use --inspect.")
