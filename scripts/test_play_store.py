"""Ordinary package-manager paths; fixtures never mutate a phone or reach a network."""
from contextlib import ExitStack
import hashlib
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import play_store as app


class FixturePhone:
    hardware = "fixture-handset"

    def __init__(self):
        self.user = "0"
        self.sdk = "36"
        self.abi = "arm64-v8a"
        self.firmware = "fixture:26"
        self.installed = {}
        self.disabled = set()
        self.retained = set()
        self.paths = {}
        self.hashes = {}
        self.launch = app.STORE + "/.Activity"
        self.focus = app.STORE + "/.Activity"
        self.fail_after_start = False
        self.crashes = ""
        self.started = False
        self.commands = []
        self.unlocked = True

    def assert_owner(self):
        app.Phone.assert_owner(self)

    def shell(self, *args):
        props = {"ro.serialno": self.hardware, "ro.build.version.sdk": self.sdk,
                 "ro.build.fingerprint": self.firmware, "ro.product.cpu.abilist": self.abi}
        if args[0] == "getprop":
            return props[args[1]]
        if args == ("am", "get-current-user"):
            return self.user
        if args[:2] == ("am", "get-started-user-state"):
            return "RUNNING_UNLOCKED" if self.unlocked else "RUNNING_LOCKED"
        if args[:3] == ("pm", "list", "packages"):
            names = {"android", *self.installed}
            if "-e" in args:
                names -= self.disabled
            if "-u" in args:
                names |= self.retained
            return "\n".join("package:" + name for name in sorted(names))
        if args[:2] == ("dumpsys", "package"):
            version = self.installed[args[2]]
            return f" versionName={version}\n versionCode={version} targetSdk=36\n lastUpdateTime=2026-11-30"
        if args[:2] == ("cmd", "package"):
            assert args[-1] == app.STORE
            return self.launch
        if args[:2] == ("am", "start"):
            self.started = True
            return "Starting: Intent"
        if args[0] == "logcat":
            if self.fail_after_start and self.started:
                return self.crashes + "\n" + crash("123", app.STORE)
            return self.crashes
        if args[:2] == ("dumpsys", "window"):
            return " mCurrentFocus=Window{fff u0 " + self.focus + "}"
        if args[:2] == ("pm", "path"):
            return "\n".join("package:" + v for v in self.paths.get(args[-1], ["/data/app/" + args[-1] + ".apk"]))
        if args[0] == "sha256sum":
            digest = self.hashes.get(args[1])
            if digest is None:
                name = Path(args[1]).name.removesuffix(".apk")
                digest = next(p.sha256 for p in app.PACKAGES if p.name == name)
            return digest + "  " + args[1]
        raise AssertionError(args)

    def command(self, *args, timeout=35):
        self.commands.append(args)
        if args[0] in ("install", "install-multi-package"):
            assert args[1:4] == ("-R", "--user", "0")
            for item in args[4:]:
                self.installed[Path(item).stem] = "1"
        elif args[0] == "pull":
            Path(args[-1]).write_bytes(b"newer")


def crash(pid, owner, ts="123"):
    return (f"{ts}.001 {pid} 5 E AndroidRuntime: Process: {owner}, PID: {pid}\n"
            f"{ts}.002 {pid} 5 E AndroidRuntime: java.lang.SecurityException: requires android.permission.MANAGE_USERS")


class PlayStoreTests(unittest.TestCase):
    def setUp(self):
        self.stack = ExitStack()
        self.addCleanup(self.stack.close)
        base = Path(self.stack.enter_context(tempfile.TemporaryDirectory()))
        self.state = base / "state"
        self.media = base / "media"
        self.media.mkdir()
        self.phone = FixturePhone()
        self.patch(app.time, "sleep")
        self.packages = [app.Package(p.name, hashlib.sha256(p.name.encode()).hexdigest(), p.certificate) for p in app.PACKAGES]
        self.patch(app, "PACKAGES", self.packages)

    def patch(self, obj, name, *args, **kwargs):
        return self.stack.enter_context(patch.object(obj, name, *args, **kwargs))

    def inspect(self):
        return app.inspect_phone(self.phone, self.media, self.state)[0]

    def install(self):
        return app.standard_install(self.phone, self.media, self.state)

    def verify(self):
        return app.verify(self.phone, self.media, self.state)

    def local_media(self):
        for p in self.packages:
            (self.media / (p.name + ".apk")).write_bytes(p.name.encode())

    def present(self):
        self.phone.installed = {p.name: "1" for p in self.packages}

    def test_explicit_device_required(self):
        for device in (None, "-d", "one two"):
            with self.subTest(device=device), self.assertRaisesRegex(app.Problem, "选择"):
                app.Phone("adb", device, None)

    def test_missing_media_is_actionable(self):
        result = self.inspect()
        self.assertFalse(result["install_available"])
        self.assertTrue(result["needs_media"])
        self.assertIn("本地安装包", result["reason"])
        self.assertFalse(result["store_launchable"])
        self.assertEqual(self.phone.commands, [])

    def test_all_packages_no_archives_already_installed(self):
        self.present()
        self.assertFalse(self.inspect()["needs_media"])
        self.assertEqual(self.install(), {"installed": True, "new_packages": 0})
        self.assertEqual(self.phone.commands, [])

    def test_unconfirmed_install_or_signature_conflict_does_not_trigger_assisted_retry(self):
        phone = object.__new__(app.Phone)
        phone.prefix = ["adb", "-s", "fixture"]
        with patch.object(app, "run", side_effect=app.Problem("timeout", "timeout", True)):
            for cmd, code in (("install", "commit_unconfirmed"), ("install-multi-package", "commit_unconfirmed"), ("shell", "timeout")):
                with self.assertRaises(app.Problem) as failure:
                    phone.command(cmd, "fixture")
                self.assertEqual(failure.exception.code, code)
                self.assertEqual(failure.exception.retryable, cmd == "shell")
        failure = subprocess.CompletedProcess([], 1, "", "Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE]")
        with patch.object(app, "run", return_value=failure), self.assertRaises(app.Problem) as problem:
            phone.command("install", "fixture")
        self.assertEqual(problem.exception.code, "signature_mismatch")
        self.assertFalse(problem.exception.retryable)

    def test_only_a_missing_archive_offers_a_directory_picker(self):
        self.assertTrue(self.inspect()["needs_media"])
        for key, value in (("user", "10"), ("sdk", "35"), ("abi", "x86"), ("retained", {app.STORE})):
            with self.subTest(key=key), patch.object(self.phone, key, value):
                self.assertFalse(self.inspect()["needs_media"])
        self.phone.installed[app.STORE] = "1"
        self.phone.disabled.add(app.STORE)
        self.assertFalse(self.inspect()["needs_media"])

    def test_every_subset_installs_missing_items_atomically(self):
        self.local_media()
        for has in range(8):
            with self.subTest(has=has):
                self.phone = FixturePhone()
                self.phone.installed = {p.name: "4" for i, p in enumerate(self.packages) if has & (1 << i)}
                before = self.phone.installed.copy()
                expected = {p.name for p in self.packages} - set(before)
                result = self.install()
                self.assertEqual(result["new_packages"], len(expected))
                for name in before:
                    self.assertEqual(self.phone.installed[name], "4")
                if expected:
                    self.assertEqual(len(self.phone.commands), 1)
                    cmd = self.phone.commands[0]
                    self.assertEqual(cmd[0], "install" if len(expected) == 1 else "install-multi-package")
                    self.assertEqual({Path(s).stem for s in cmd[4:]}, expected)

    def test_disabled_or_retained_stops_install(self):
        self.local_media()
        ctx = self.packages[0].name
        self.phone.retained.add(ctx)
        self.assertFalse(self.inspect()["needs_media"])
        with self.assertRaisesRegex(app.Problem, "原安装记录"):
            self.install()
        self.phone.retained.clear()
        self.phone.installed[ctx] = "1"
        self.phone.disabled.add(ctx)
        self.assertFalse(self.inspect()["packages"][ctx]["enabled"])
        with self.assertRaisesRegex(app.Problem, "停用"):
            self.install()
        self.assertEqual(self.phone.commands, [])

    def test_changed_or_incompatible_input(self):
        self.local_media()
        for key, v in (("sdk", "35"), ("user", "10"), ("abi", "x86_64")):
            with self.subTest(key=key), patch.object(self.phone, key, v):
                self.assertTrue(self.inspect()["install_blocked"])
                self.assertFalse(self.inspect()["needs_media"])
                with self.assertRaises(app.Problem):
                    self.install()
        self.assertEqual(self.phone.commands, [])

    def test_damaged_input_stops_before_android(self):
        self.local_media()
        (self.media / (self.packages[-1].name + ".apk")).write_bytes(b"wrong")
        with self.assertRaisesRegex(app.Problem, "安装包摘要"):
            self.install()
        self.assertFalse(self.phone.commands)

    def test_existing_newer_version_requires_valid_apk_signature(self):
        self.local_media()
        p = self.packages[0]
        self.phone.installed[p.name] = "4"
        self.phone.hashes["/data/app/" + p.name + ".apk"] = hashlib.sha256(b"newer").hexdigest()
        self.patch(app, "signing_tool", return_value=["apksigner"])
        signer = self.patch(app, "run", return_value=subprocess.CompletedProcess([], 0, stdout="Signer #1 certificate SHA-256 digest: " + "1"*64))
        with self.assertRaisesRegex(app.Problem, "签名"):
            self.install()
        self.assertEqual([entry[0] for entry in self.phone.commands], ["pull"])
        self.phone.commands.clear()
        signer.return_value = subprocess.CompletedProcess([], 0, stdout="Signer #1 certificate SHA-256 digest: " + p.certificate)
        self.assertEqual(self.install()["new_packages"], 2)
        self.assertEqual(self.phone.installed[p.name], "4")

    def test_unlocked_owner_required(self):
        self.phone.unlocked = False
        with self.assertRaisesRegex(app.Problem, "解锁"):
            self.verify()
        self.assertFalse(self.phone.started)

    def test_bundled_signer_precedes_external_tools(self):
        resources = self.media / "Resources"
        scripts = resources / "scripts"
        scripts.mkdir(parents=True)
        module = scripts / "play_store.py"
        module.touch()
        java = resources / "runtime" / "java" / "bin" / ("java.exe" if app.os.name == "nt" else "java")
        jar = resources / "runtime" / "android-build-tools" / "lib" / "apksigner.jar"
        for path in (java, jar):
            path.parent.mkdir(parents=True); path.touch()
        with patch.object(app, "__file__", str(module)), patch.object(app.shutil, "which", side_effect=AssertionError):
            self.assertEqual(app.signing_tool(), [str(java), "-jar", str(jar)])

    def test_oem_market_not_used_for_play(self):
        self.present()
        self.phone.launch = "com.oem.market/.Activity"
        self.assertFalse(self.inspect()["store_launchable"])
        with self.assertRaisesRegex(app.Problem, "原生"):
            self.verify()
        self.assertFalse(self.phone.started)

    def test_focus_and_cache_invalidation(self):
        self.present()
        self.assertEqual(self.verify(), {"state": "foreground"})
        self.assertEqual(self.inspect()["store_state"], "foreground")
        self.phone.firmware = "new-build"
        self.assertEqual(self.inspect()["store_state"], "unchecked")
        self.verify()
        self.phone.installed[app.STORE] = "2"
        self.assertEqual(self.inspect()["store_state"], "unchecked")

    def test_current_permission_crash_read_back_later(self):
        self.present()
        self.phone.focus = "Application Error: " + app.STORE
        self.phone.fail_after_start = True
        with self.assertRaisesRegex(app.Problem, "系统用户管理权限") as caught:
            self.verify()
        self.assertEqual(caught.exception.code, "store_system_permission")
        self.assertIn("SecurityException", str(caught.exception))
        self.assertIn("MANAGE_USERS", str(caught.exception))
        self.assertNotIn("CREATE_USERS", str(caught.exception))
        self.assertEqual(self.inspect()["store_state"], "system_permission")

    def test_stale_and_unrelated_crashes_do_not_become_verified(self):
        self.present()
        self.phone.focus = "com.android.launcher/.Home"
        self.phone.crashes = crash("10",app.STORE) + "\n" + crash("11","com.other")
        with self.assertRaisesRegex(app.Problem, "未观察到"):
            self.verify()
        self.assertEqual(self.inspect()["store_state"], "unchecked")


if __name__ == "__main__":
    unittest.main()
