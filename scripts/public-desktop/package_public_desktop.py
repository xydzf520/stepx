#!/usr/bin/env python3
"""Package native StepX using an explicit, audited application resource list."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import shutil
import struct
import zlib
import subprocess
import sys
import tarfile
import tempfile
import zipfile

HERE = Path(__file__).resolve().parent
TOOLS = {
    "linux-x86_64": ("scrcpy-linux-x86_64-v5.0.1.tar.gz", "9f969d30cc574816077edecda65719c1c70b0aee1df1ba5fa00779ac07b8fd6e", 620992699),
    "macos-arm64": ("scrcpy-macos-aarch64-v5.0.1.tar.gz", "33611e51977a8289e2e124b220f727895181ef2eb9060e0987a4dc2db9cf0d6b", 620992787),
    "macos-x86_64": ("scrcpy-macos-x86_64-v5.0.1.tar.gz", "31a5467a9e907f162b093267cbbab1276b15c6e709c2ea8159566a8d165beb50", 620992832),
    "windows-x86_64": ("scrcpy-win64-v5.0.1.zip", "b12a2c4ee8be317422451fc7dcf8ee20a71b5ea7ef9ad73ddd825a25316227a5", 620992965),
}
REVIEWED_APK = "00b409c82597eeaab91b73de5adcb29f899b2a04c094ecb408413b26df015864"
APP_CERTIFICATE = "eaee84e11f3765c48acbd7b8ae80beea4fc95818551c83f0a421f363212c410b"
BRIDGE_JAR = "df13d7e34aaa67bc27bc50db36379f93f558a5a0e7d1669943381a14564ef9cc"
BRIDGE_DEX = "83274b27d65a8dd53c8c3228ac58ceef2323adddd064092bb5f5ba97f7bc98fb"

# Reviewed ordinary source must not dispatch any legacy system privilege helper.
EXCLUDED = (
    "root_worker.py", "root_bridge.py", "install_adapter.py", "build_payload.py",
    "ubuntu_zygote", "stepx-companion-permissions.dex", "companion-permissions.py",
    "google-play-compat.py", "gui-native-patch.py", "neo-agent-touch/instrument.py",
    ".gemini/antigravity/brain/",
)
MACH_MAGIC = {bytes.fromhex(h) for h in ("feedface","feedfacf","cefaedfe","cffaedfe","cafebabe","cafebabf","bebafeca","bfbafeca")}


def sha(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def verify_android(source):
    apk = source / "desktop/assets/stepx-companion.apk"
    jar = source / "desktop/assets/stepx-bridge.jar"
    if sha(apk) != REVIEWED_APK or sha(jar) != BRIDGE_JAR:
        raise ValueError("Android companion or standard bridge changed; re-audit before pinning")
    with zipfile.ZipFile(jar) as z:
        if set(z.namelist()) - {"META-INF/", "META-INF/MANIFEST.MF", "classes.dex"}:
            raise ValueError("unexpected bridge archive member")
        if hashlib.sha256(z.read("classes.dex")).hexdigest() != BRIDGE_DEX:
            raise ValueError("wrong bridge bytecode")
    with zipfile.ZipFile(apk) as z:
        if [n for n in z.namelist() if n.endswith(".dex")] != ["classes.dex"]:
            raise ValueError("unexpected Android companion dex files")
        if any(n.endswith((".jar",".apk",".so",".zip",".py",".sh")) for n in z.namelist()):
            raise ValueError("unexpected secondary executable in APK")
    sdk = os.environ.get("ANDROID_SDK_ROOT") or os.environ["ANDROID_HOME"]
    signer = Path(sdk) / "build-tools/36.0.0" / ("apksigner.bat" if os.name == "nt" else "apksigner")
    out = subprocess.check_output([str(signer), "verify", "--print-certs", str(apk)], text=True)
    signers = re.findall(r"^Signer #[0-9]+ certificate SHA-256 digest: (\w+)$",out,re.M)
    if signers != [APP_CERTIFICATE]:
        raise ValueError("Android companion signed by unexpected certificate")


def check_binary(source, binary):
    blob = binary.read_bytes()
    disallowed = (*EXCLUDED, str(Path.home()) + os.sep)
    found = [name for name in disallowed if name.encode() in blob or name.encode("utf-16le") in blob]
    # Inspect DEX content even if an archive is renamed, compressed, or removed from the source tree.
    with zipfile.ZipFile(source/"desktop/assets/stepx-companion.apk") as z:
        accepted = {BRIDGE_DEX, hashlib.sha256(z.read("classes.dex")).hexdigest()}
    seen = set()
    for match in re.finditer(rb"dex\n[0-9]{3}\x00", blob):
        pos = match.start()
        if pos + 112 > len(blob):
            continue
        size, header, endian = struct.unpack_from("<III", blob, pos + 32)
        if header in (112, 120) and endian == 0x12345678 and 112 <= size <= len(blob) - pos:
            seen.add(hashlib.sha256(blob[pos:pos + size]).hexdigest())
    for match in re.finditer(rb"PK\x03\x04", blob):
        pos = match.start()
        if pos + 30 > len(blob):
            continue
        name_len, extra_len = struct.unpack_from("<HH", blob, pos + 26)
        if name_len > 200:
            continue
        filename = blob[pos+30:pos+30+name_len]
        if not re.fullmatch(rb"(?:.*/)?classes[0-9]*\.dex", filename):
            continue
        start = pos + 30 + name_len + extra_len
        method = struct.unpack_from("<H", blob, pos+8)[0]
        compressed = struct.unpack_from("<I", blob, pos+18)[0]
        length = compressed or (16 * 1024 * 1024)
        if method == 8:
            inflater=zlib.decompressobj(-15)
            data=inflater.decompress(blob[start:start+length],16*1024*1024)
            if not inflater.eof: raise ValueError("unverifiable embedded compressed DEX")
        elif method == 0 and compressed:
            data=blob[start:start+compressed]
        else:
            raise ValueError("unverifiable embedded DEX")
        seen.add(hashlib.sha256(data).hexdigest())
    if seen != accepted:
        raise ValueError(f"unexpected or missing embedded Android executable: {seen ^ accepted}")
    for name in ("stepx-ota.jar", "stepx-companion-permissions.dex", "stepx-amoo-background.dex",
                 "stepx-native-gui-task.dex", "stepx-native-gui.dex", "stepx-native-gui-readiness.dex",
                 "stepx-native-gui-isolated-probe.dex"):
        src = source / "desktop/assets" / name
        if src.is_file() and src.read_bytes() in blob:
            found.append("embedded " + name)
    if found:
        raise ValueError("desktop still contains restricted resources or dispatch paths: " + ", ".join(found))
    if (source/"desktop/assets/stepx-companion.apk").read_bytes() not in blob:
        raise ValueError("desktop does not embed the verified companion APK")
    if (source/"desktop/assets/stepx-bridge.jar").read_bytes() not in blob:
        raise ValueError("desktop does not embed the verified ordinary Android bridge")


def audited_app_resources(source):
    paths = json.loads((HERE/"public_desktop_files.json").read_text(encoding="utf-8"))
    for name in paths:
        rel = Path(name)
        full = source / rel
        if rel.is_absolute() or ".." in rel.parts or not full.is_file() or full.resolve() != full:
            raise ValueError("missing or invalid ordinary resource: " + name)
        if any(marker.lower() in name.lower() for marker in EXCLUDED):
            raise ValueError("legacy resource selected: " + name)
        if rel.suffix in (".py",".cjs"):
            blob = full.read_bytes()
            if any(marker.encode() in blob for marker in EXCLUDED):
                raise ValueError("unapproved runtime dependency in " + name)
        yield name, full


def host_platform():
    os_name = {"Windows":"windows", "Darwin":"macos", "Linux":"linux"}[platform.system()]
    machine = {"arm64":"arm64","aarch64":"arm64","x86_64":"x86_64","amd64":"x86_64"}[platform.machine().lower()]
    return f"{os_name}-{machine}"


def mirror_tools(platform_name, source_archive, out, scratch):
    from release_download import download_verified_tool
    filename, expected, asset_id = TOOLS[platform_name]
    if source_archive is None:
        source_archive = scratch / filename
        download_verified_tool("https://github.com/Genymobile/scrcpy/releases/download/v5.0.1/" + filename,
                               source_archive, expected, asset_api_url=f"https://api.github.com/repos/Genymobile/scrcpy/releases/assets/{asset_id}")
    if sha(source_archive) != expected:
        raise ValueError("unexpected platform tools hash")
    extracted = scratch/"mirror"
    extracted.mkdir()
    if filename.endswith(".zip"):
        with zipfile.ZipFile(source_archive) as z:
            z.extractall(extracted)
    else:
        with tarfile.open(source_archive) as t:
            t.extractall(extracted, filter="data")
    dirs = list(extracted.iterdir())
    if len(dirs) != 1 or not dirs[0].is_dir():
        raise ValueError("unexpected upstream tool layout")
    shutil.copytree(dirs[0], out, symlinks=True)


def public_tar_header(header):
    header.uid = header.gid = 0
    header.uname = header.gname = "root"
    header.pax_headers.pop("atime", None)
    header.pax_headers.pop("ctime", None)
    return header


def checked(command, **kwargs):
    return subprocess.run([str(c) for c in command], check=True, timeout=120, **kwargs)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source",required=True,type=Path)
    parser.add_argument("--binary",type=Path)
    parser.add_argument("--platform",choices=TOOLS,default=host_platform())
    parser.add_argument("--dist",type=Path)
    parser.add_argument("--version",required=True)
    parser.add_argument("--tools-archive",type=Path)
    parser.add_argument("--audit-only",action="store_true")
    args=parser.parse_args()
    source=args.source.resolve()
    sys.path.insert(0,str(source/"scripts"))
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+",args.version):
        parser.error("invalid version")
    import tomllib
    build_version=tomllib.loads((source/"desktop/Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    if build_version != args.version:
        parser.error(f"Cargo version {build_version} differs from requested {args.version}")
    resources=list(audited_app_resources(source))
    verify_android(source)
    if args.binary:
        check_binary(source,args.binary)
    if args.audit_only:
        print(f"Audited {len(resources)} ordinary resources and signed Android components")
        return
    if not args.binary or not args.dist:
        parser.error("--binary and --dist are required to package")
    if args.platform != host_platform():
        parser.error("use a native runner to build and smoke-test this platform")
    from public_runtime import build_runtime
    args.dist.mkdir(parents=True,exist_ok=True)
    windows=args.platform.startswith("windows")
    mac=args.platform.startswith("macos")
    exe=".exe" if windows else ""
    name=f"StepX-Companion-{args.version}-{args.platform}"
    with tempfile.TemporaryDirectory(dir=args.dist) as temporary:
        temp=Path(temporary).resolve()
        base=temp/name
        app=base/"StepX Companion.app"
        res=app/"Contents/Resources" if mac else base
        bindir=app/"Contents/MacOS" if mac else base
        res.mkdir(parents=True)
        bindir.mkdir(parents=True,exist_ok=True)
        binary=bindir/("stepx-companion"+exe)
        shutil.copy2(args.binary,binary)
        if windows:
            from windows_crt import package_windows_crt, verify_manifest
            package_windows_crt(binary)
            verify_manifest(binary)
        for rel,src in resources:
            target=res/rel
            target.parent.mkdir(parents=True,exist_ok=True)
            shutil.copyfile(src,target)
        mirror=res/"tools/bin"
        mirror_tools(args.platform,args.tools_archive,mirror,temp)
        runtime=build_runtime(res,windows,source)
        if mac:
            (app/"Contents/Info.plist").write_bytes(plistlib.dumps({
                "CFBundleIdentifier":"com.stepx.companion","CFBundleName":"StepX Companion",
                "CFBundleExecutable":"stepx-companion","CFBundlePackageType":"APPL",
                "CFBundleShortVersionString":args.version,"CFBundleVersion":args.version,
                "LSMinimumSystemVersion":"11.0","NSHighResolutionCapable":True,
                "NSMicrophoneUsageDescription":"在电脑接听电话或录制语音时使用麦克风。",
            }))
            for path in sorted(res.rglob("*")):
                if path.is_symlink() or not path.is_file(): continue
                with path.open("rb") as binary_file: magic=binary_file.read(4)
                if magic in MACH_MAGIC: checked(["codesign","-f","-s","-",path])
            checked(["codesign","-f","--deep","-s","-",app])
            checked(["codesign","--verify","--deep","--strict",app])
        check_binary(source,binary)
        version_output = checked([binary,"--version"],capture_output=True,text=True)
        if re.search(r"(?<![\d.])" + re.escape(args.version) + r"(?![\d.])", version_output.stdout or "") is None:
            raise ValueError("packaged executable reports a different version")
        checked([mirror/("adb"+exe),"version"],capture_output=True)
        checked([mirror/("scrcpy"+exe),"--version"],capture_output=True)
        py=runtime/"python"/("python.exe" if windows else "bin/python3")
        checked([py,"-B",res/"scripts/play_store.py","--help"],capture_output=True)
        result = checked([py, "-B", res / "scripts/companion_apk.py", "--package",
                          res / "desktop/assets/stepx-companion.apk", "--verify-signature"],
                         capture_output=True, text=True)
        if json.loads(result.stdout) != {"ok": True, "package": "com.stepx.companion.app"}:
            raise ValueError("bundled Android verification tools could not identify the companion APK")
        native_check = checked([binary, "--check-runtime"], cwd=res, capture_output=True, text=True)
        if "APK package and signature verification OK" not in native_check.stdout:
            raise ValueError("desktop could not locate its bundled Android verification tools")
        signatures={p.relative_to(base).as_posix():sha(p) for p in base.rglob("*") if not p.is_symlink() and p.is_file()}
        if any(any(m in path for m in EXCLUDED) for path in signatures):
            raise ValueError("unexpected system helper in package")
        manifest_path=(base if mac else res)/"public-resources.sha256.json"
        manifest_path.write_text(json.dumps(signatures,sort_keys=True,indent=2)+"\n",encoding="utf-8")
        ext=".zip" if windows or mac else ".tar.gz"
        artifact=temp/(name+ext)
        if mac:
            checked(["ditto","-c","-k","--sequesterRsrc","--keepParent",base,artifact])
        elif windows:
            with zipfile.ZipFile(artifact,"w",zipfile.ZIP_DEFLATED) as z:
                for path in base.rglob("*"):
                    if path.is_file(): z.write(path,path.relative_to(temp).as_posix())
        else:
            with tarfile.open(artifact,"w:gz",compresslevel=6) as t:
                t.add(base,arcname=name,filter=public_tar_header)
        destination=args.dist/artifact.name
        artifact.replace(destination)
        Path(str(destination)+".sha256").write_text(f"{sha(destination)}  {destination.name}\n")
        print(destination)


if __name__ == "__main__":
    main()
