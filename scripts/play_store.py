#!/usr/bin/env python3
"""Inspect native Google Play on the selected Android device. Python 3.9+."""
import argparse
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
import time


@dataclass(frozen=True)
class Package:
    name: str
    sha256: str
    certificate: str


STORE = "com.android.vending"
PACKAGES = (
    Package("com.google.android.gsf", "41c0d547ac1466e87ccf783e36192cacbda0f6010128327a2503b4330dc8b534", "7ce83c1b71f3d572fed04c8d40c5cb10ff75e6d87d9df6fbd53f0468c2905053"),
    Package("com.google.android.gms", "7e8da09f20d490af64f3432ffa0b82fd035546e54bc6c7b9ac6650edbe8533b3", "5f2391277b1dbd489000467e4c2fa6af802430080457dce2f618992e9dfb5402"),
    Package(STORE, "8ee254546102d2a6accf269abe62869c54b098e1ba54fd538a47d2f79b9991d2", "7ce83c1b71f3d572fed04c8d40c5cb10ff75e6d87d9df6fbd53f0468c2905053"),
)
STORE_INTENT = ("-a", "android.intent.action.MAIN", "-c", "android.intent.category.LAUNCHER", "-p", STORE)


class Problem(Exception):
    def __init__(self, code, message, retryable=False):
        super().__init__(message)
        self.code = code
        self.retryable = retryable


def state_root():
    if os.name == "nt":
        return Path(os.getenv("LOCALAPPDATA") or Path.home()) / "StepX Companion" / "google-play"
    if sys.platform == "darwin":
        return Path.home() / "Library/Application Support/StepX Companion/google-play"
    return Path(os.getenv("XDG_STATE_HOME") or Path.home() / ".local/state") / "stepx-companion/google-play"


def run(args, timeout=35):
    try:
        return subprocess.run(args, capture_output=True, text=True, encoding="utf-8",
                              errors="replace", timeout=timeout, check=False)
    except subprocess.TimeoutExpired as exc:
        raise Problem("timeout", "本次设备操作超时，需要重新核对手机上的组件状态。", True) from exc
    except OSError as exc:
        raise Problem("tool_unavailable", "无法完成本机工具调用。请检查 Android 工具和设备连接。", True) from exc


class Phone:
    def __init__(self, adb, serial, expected_hardware):
        if not serial or serial.startswith("-") or re.search(r"[\s\x00]", serial):
            raise Problem("device_required", "请先选择并授权一台手机。")
        self.prefix = [adb, "-s", serial]
        self.hardware = self.shell("getprop", "ro.serialno").strip()
        if not self.hardware or (expected_hardware and self.hardware != expected_hardware):
            raise Problem("device_changed", "当前连接的手机与所选设备不一致，请重新选择。", True)

    def command(self, *args, timeout=35):
        try:
            result = run(self.prefix + list(args), timeout)
        except Problem as exc:
            if exc.code == "timeout" and args[0] in ("install", "install-multi-package"):
                raise Problem("commit_unconfirmed", "Android 安装器尚未确认结果。请查看手机安装提示，再重新检测已安装的组件。") from exc
            raise
        output = (result.stdout + "\n" + result.stderr).strip()
        if result.returncode or re.search(r"(?m)^Failure\s*\[", output):
            if "USER_RESTRICTED" in output or "CANCELED_BY_USER" in output:
                raise Problem("install_permission", "手机未允许本次安装，请查看手机上的安装确认提示。")
            if "INSUFFICIENT_STORAGE" in output:
                raise Problem("storage_full", "手机存储空间不足，请清理后重试。")
            if "UPDATE_INCOMPATIBLE" in output:
                raise Problem("signature_mismatch", "Android 拒绝覆盖签名不匹配的组件，请核对已有组件的来源。")
            if "ALREADY_EXISTS" in output:
                raise Problem("package_changed", "手机组件的安装状态已变化，请重新检测。", True)
            raise Problem("adb_failed", "手机未完成此次操作，请确认连接和当前用户后重新检测。", True)
        return result.stdout.strip()

    def shell(self, *args):
        return self.command("shell", shlex.join(args))

    def assert_owner(self):
        if self.shell("getprop", "ro.serialno") != self.hardware or self.shell("am", "get-current-user") != "0":
            raise Problem("device_changed", "所选设备或手机用户已切换，请重新检测。", True)
        if self.shell("am", "get-started-user-state", "0") != "RUNNING_UNLOCKED":
            raise Problem("unlock_required", "请先解锁手机主用户再继续。", True)


def listed(phone, user, *options):
    rows = phone.shell("pm", "list", "packages", *options, "--user", str(user)).splitlines()
    if "package:android" not in rows or any(not re.fullmatch(r"package:[\w.]+", row) for row in rows):
        raise Problem("inventory_incomplete", "手机应用清单读取不完整，请重新检测。", True)
    return {row[8:] for row in rows}


def discover_launcher(phone, user):
    response = phone.shell("cmd", "package", "resolve-activity", "--brief", "--user", str(user), *STORE_INTENT)
    last = response.splitlines()[-1] if response else ""
    return last if re.fullmatch(r"com\.android\.vending/[\w.$]+", last) else ""


def local_apk(directory, package):
    for name in (package.name + "@mtg16-20261021.apk", package.name + ".apk"):
        path = directory / name
        if path.is_file():
            return path
    return None


def record_path(state, hardware):
    return state / (hashlib.sha256(hardware.encode()).hexdigest() + ".json")


def read_record(path, identity):
    try:
        item = json.loads(path.read_text(encoding="utf-8"))
        if item["identity"] == identity and item["state"] in ("foreground", "system_permission"):
            return item["state"]
    except (OSError, ValueError, KeyError, TypeError):
        pass
    return "unchecked"


def write_record(path, identity, state):
    try:
        path.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
        with tempfile.NamedTemporaryFile("w", dir=path.parent, encoding="utf-8", delete=False) as f:
            tmp = Path(f.name)
            json.dump({"identity": identity, "state": state}, f)
        try:
            os.replace(tmp, path)
        finally:
            tmp.unlink(missing_ok=True)
    except OSError:
        # A read-only computer can still report the result for the current request.
        pass


def inspect_phone(phone, directory, state):
    user_text = phone.shell("am", "get-current-user")
    sdk_text = phone.shell("getprop", "ro.build.version.sdk")
    firmware = phone.shell("getprop", "ro.build.fingerprint")
    if not user_text.isdecimal() or not sdk_text.isdecimal() or not firmware:
        raise Problem("inventory_incomplete", "无法读取当前手机用户或系统版本。", True)
    user, sdk = int(user_text), int(sdk_text)
    abi = phone.shell("getprop", "ro.product.cpu.abilist").split(",")
    installed = listed(phone, user)
    enabled = listed(phone, user, "-e")
    retained = listed(phone, user, "-u")
    packages = {}
    store_stamp = ""
    for package in PACKAGES:
        name = package.name
        version = ""
        if name in installed:
            info = phone.shell("dumpsys", "package", name)
            v = re.search(r"(?m)^\s*versionName=(.+)$", info)
            version = v[1].strip() if v else "版本未知"
            if name == STORE:
                stamps = re.findall(r"(?m)^\s*(versionCode=\d+|lastUpdateTime=[^\r\n]+|android\.permission\.(?:MANAGE_USERS|CREATE_USERS): granted=true)", info)
                store_stamp = json.dumps(sorted(set(stamps)))
        packages[name] = {"installed": name in installed, "enabled": name in enabled, "retained": name in retained and name not in installed, "version": version}
    blocked_package = any(p["retained"] or (p["installed"] and not p["enabled"]) for p in packages.values())
    missing = [p for p in PACKAGES if not packages[p.name]["installed"]]
    has_media = all(local_apk(directory, p) for p in missing)
    compatible = user == 0 and sdk >= 36 and "arm64-v8a" in abi
    available = compatible and not blocked_package and has_media
    if user != 0:
        reason = "请切换到手机主用户后安装。"
    elif not compatible:
        reason = "当前固定版本安装包适用于 Android 16 及以上、支持 arm64 的手机。"
    elif blocked_package:
        reason = "部分组件已停用或保有原安装记录。请在手机应用设置中确认启用状态。"
    elif not has_media:
        reason = "缺少经核验的本地安装包。已有组件、版本和商店启动仍可检测。"
    elif missing:
        reason = "可通过 Android 普通安装补齐缺少的组件。"
    else:
        reason = "三项组件已安装，可验证 Play 商店是否能在手机上打开。"
    launcher = discover_launcher(phone, user) if packages[STORE]["enabled"] else ""
    identity = hashlib.sha256((firmware + "|" + str(user) + "|" + store_stamp).encode()).hexdigest()
    observed = read_record(record_path(state, phone.hardware), identity) if launcher else "unchecked"
    if phone.shell("getprop", "ro.serialno") != phone.hardware or phone.shell("am", "get-current-user") != str(user):
        raise Problem("device_changed", "读取期间手机或当前用户已切换，请重新检测。", True)
    return ({"schema": 1, "user": user, "standard_install": True, "install_available": available,
             "needs_media": compatible and not blocked_package and not has_media,
             "install_blocked": not available, "store_launchable": bool(launcher), "store_state": observed,
             "reason": reason, "packages": packages}, identity, launcher)


def sha256_file(src, dst=None):
    digest = hashlib.sha256()
    with src.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(block)
            if dst is not None:
                dst.write(block)
    return digest.hexdigest()


def signing_tool():
    # The release places this module under Resources/scripts (macOS) or
    # scripts (Windows and Linux), with the read-only runtime alongside it.
    runtime = Path(__file__).resolve().parent.parent / "runtime"
    bundled_java = runtime / "java" / "bin" / ("java.exe" if os.name == "nt" else "java")
    bundled_signer = runtime / "android-build-tools" / "lib" / "apksigner.jar"
    if bundled_java.is_file() and bundled_signer.is_file():
        return [str(bundled_java), "-jar", str(bundled_signer)]
    found = shutil.which("apksigner")
    if found and os.name != "nt":
        return [found]
    for key in ("ANDROID_SDK_ROOT", "ANDROID_HOME"):
        if not os.getenv(key):
            continue
        tools = Path(os.environ[key]) / "build-tools"
        for path in sorted(tools.glob("*/lib/apksigner.jar"), reverse=True):
            java = shutil.which("java")
            if java:
                return [java, "-jar", str(path)]
    raise Problem("signature_tool_required", "已有不同版本的 Google 组件。请安装 Android SDK 的 apksigner 再验证，手机数据会保留。")


def verify_installed(phone, package, temp):
    lines = phone.shell("pm", "path", "--user", "0", package.name).splitlines()
    files = [line[8:] for line in lines if line.startswith("package:/") and line.endswith(".apk")]
    if not files or len(files) != len(lines) or len(files) > 64 or len(set(files)) != len(files):
        raise Problem("unreadable_component", "无法验证已有组件的安装路径，已停止安装。")
    for index, remote in enumerate(files):
        if ".." in Path(remote).parts:
            raise Problem("unreadable_component", "已有组件的安装路径无效，已停止安装。")
        result = phone.shell("sha256sum", remote).split()
        if not result or not re.fullmatch(r"[0-9a-f]{64}", result[0]):
            raise Problem("unreadable_component", "无法校验手机上的已有组件。", True)
        if len(files) == 1 and result[0] == package.sha256:
            return
        local = temp / ("verify-" + str(index) + ".apk")
        phone.command("pull", remote, str(local), timeout=180)
        if sha256_file(local) != result[0]:
            raise Problem("package_changed", "手机组件在验证期间变化，请重新检测。", True)
        checked = run(signing_tool() + ["verify", "--print-certs", str(local)], 100)
        digests = re.findall(r"(?im)^Signer #\d+ certificate SHA-256 digest:\s*([0-9a-f]{64})\s*$", checked.stdout)
        if checked.returncode or not digests or set(map(str.lower, digests)) != {package.certificate}:
            raise Problem("signature_mismatch", "已有 Google 组件签名与受信任来源不一致，已停止安装。")
        local.unlink()


def standard_install(phone, directory, state):
    phone.assert_owner()
    before = inspect_phone(phone, directory, state)[0]
    if not before["install_available"]:
        raise Problem("install_unavailable", before["reason"])
    with tempfile.TemporaryDirectory(prefix="stepx-play-") as scratch:
        temp = Path(scratch)
        staged = {}
        for package in PACKAGES:
            if before["packages"][package.name]["installed"]:
                verify_installed(phone, package, temp)
                continue
            src = local_apk(directory, package)
            if src is None:
                raise Problem("apk_missing", "找不到固定版本安装包，已停止安装。")
            dest = temp / (package.name + ".apk")
            with dest.open("xb") as write:
                digest = sha256_file(src, write)
            if digest != package.sha256:
                raise Problem("invalid_apk", "安装包摘要与已核验签名的固定版本不一致，手机尚未更改。")
            staged[package.name] = dest
        phone.assert_owner()
        # A concurrent install must not get overwritten. Android -R additionally
        # enforces this at commit time for each child in the atomic session.
        current = inspect_phone(phone, directory, state)[0]
        if not current["install_available"]:
            raise Problem("install_unavailable", current["reason"])
        install = []
        for package in PACKAGES:
            if current["packages"][package.name]["installed"]:
                if package.name in staged or current["packages"][package.name] != before["packages"][package.name]:
                    verify_installed(phone, package, temp)
            elif package.name in staged:
                install.append(str(staged[package.name]))
            else:
                raise Problem("package_changed", "设备组件状态已变化，请重新检测。", True)
        if install:
            phone.assert_owner()
            action = "install-multi-package" if len(install) > 1 else "install"
            phone.command(action, "-R", "--user", "0", *install, timeout=240)
        phone.assert_owner()
        final = inspect_phone(phone, directory, state)[0]["packages"]
        if not all(p["installed"] and p["enabled"] for p in final.values()):
            raise Problem("incomplete_install", "安装后仍有缺项或已停用的组件，请重新检测。", True)
        for package in PACKAGES:
            verify_installed(phone, package, temp)
    return {"installed": True, "new_packages": len(install)}


def permission_crashes(log):
    owners = set()
    errors = set()
    for line in log.splitlines():
        row = re.match(r"^\s*(\d+(?:\.\d+)?)\s+(\d+)\s+\d+\s+E\s+AndroidRuntime\s*:\s*(.*)", line)
        if not row:
            continue
        stamp, pid, msg = row.groups()
        if msg.startswith("Process:"):
            owners.discard(pid)
            if re.match(r"Process:\s*com\.android\.vending\s*,", msg):
                owners.add(pid)
        elif pid in owners and "SecurityException" in msg and re.search(r"\b(?:MANAGE_USERS|CREATE_USERS)\b", msg):
            errors.add((stamp, pid, msg))
    return errors


def crash_buffer(phone):
    return permission_crashes(phone.shell("logcat", "-b", "crash", "-d", "-t", "400", "-v", "epoch", "-s", "AndroidRuntime:E"))


def verify(phone, directory, state):
    phone.assert_owner()
    _, identity, component = inspect_phone(phone, directory, state)
    if not component:
        raise Problem("store_unavailable", "手机上没有已启用的原生 Play 商店入口。")
    previous = crash_buffer(phone)
    phone.assert_owner()
    phone.shell("am", "start", "--user", "0", "-n", component)
    stable = 0
    for _ in range(9):
        time.sleep(0.6)
        screen = phone.shell("dumpsys", "window", "windows")
        focus = re.search(r"mCurrentFocus=Window\{[^}\n]*?\bu0\s+([^}\n]+)\}", screen)
        if not focus:
            # Some releases emit mCurrentFocus under the display section only.
            focus = re.search(r"mCurrentFocus=Window\{[^}\n]*?\bu0\s+([^}\n]+)\}", phone.shell("dumpsys", "window"))
        current = focus[1] if focus else ""
        if current == "Application Error: " + STORE:
            stable = 0
            break
        stable = stable + 1 if current.startswith(STORE + "/") else 0
    if stable >= 3:
        outcome = "foreground"
    elif new_crashes := crash_buffer(phone) - previous:
        outcome = "system_permission"
    else:
        raise Problem("launch_unconfirmed", "未观察到 Play 商店稳定停留在前台。请解锁手机后重新验证。", True)
    phone.assert_owner()
    if inspect_phone(phone, directory, state)[1] != identity:
        raise Problem("package_changed", "商店或手机系统已更新，请重新验证。", True)
    write_record(record_path(state, phone.hardware), identity, outcome)
    if outcome == "system_permission":
        # Only export the permission names present in this launch's own crash.
        permissions = sorted({name for _, _, message in new_crashes
                              for name in re.findall(r"\b(?:MANAGE_USERS|CREATE_USERS)\b", message)})
        evidence = " / ".join(permissions)
        raise Problem("store_system_permission",
                      f"原生 Play 商店在启动时缺少系统用户管理权限而退出。SecurityException（{evidence}）")
    return {"state": outcome}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("operation", choices=("inspect", "install", "verify"))
    parser.add_argument("--adb", default=os.getenv("STEPX_ADB", "adb"))
    parser.add_argument("--serial", default=os.getenv("STEPX_SERIAL"))
    parser.add_argument("--hardware-serial", default=os.getenv("STEPX_DEVICE_SERIAL"))
    parser.add_argument("--apk-dir", type=Path, default=os.getenv("STEPX_GOOGLE_APK_DIR") or state_root() / "downloads")
    parser.add_argument("--state-dir", type=Path, default=os.getenv("STEPX_GOOGLE_STATE_DIR") or state_root() / "public-store")
    args = parser.parse_args()
    try:
        phone = Phone(args.adb, args.serial, args.hardware_serial)
        if args.operation == "inspect":
            data = inspect_phone(phone, args.apk_dir, args.state_dir)[0]
        elif args.operation == "install":
            data = standard_install(phone, args.apk_dir, args.state_dir)
        else:
            data = verify(phone, args.apk_dir, args.state_dir)
    except (OSError, Problem) as exc:
        error = exc if isinstance(exc, Problem) else Problem("local_io", "本机文件读取失败，请检查可用空间及文件访问权限。", True)
        print("STEPX_GOOGLE_ERROR " + json.dumps({"code": error.code, "message": str(error), "retryable": error.retryable}, ensure_ascii=False), file=sys.stderr)
        return 2
    print(json.dumps(data, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
