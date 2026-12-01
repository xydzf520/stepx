from contextlib import ExitStack
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import publish_release as release


class GithubFixture:
    def __init__(self):
        self.item = None
        self.assets = {}
        self.previous = {"tag_name": "v0.2.186", "id": 1}
        self.refs = []
        self.mutations = []
        self.ref_exists = False
        self.corrupt_upload = False
        self.fail_mid_upload = False
        self.advance_branch_on_publish = False
        self.latest = self.previous

    def release(self):
        return self.item

    def check_refs(self, commit):
        self.refs.append(commit)
        if self.advance_branch_on_publish and len(self.refs) > 1:
            raise ValueError("release branch has moved")
        return self.ref_exists

    def asset_map(self, rid):
        return dict(self.assets)

    def upload(self, path):
        if self.fail_mid_upload and len(self.assets) > 1:
            raise RuntimeError("interrupted")
        self.mutations.append(("upload", path.name))
        digest = release.sha(path) if not self.corrupt_upload else "0"*64
        self.assets[path.name] = {"name": path.name, "id": len(self.assets)+1,
                                  "state": "uploaded", "size": path.stat().st_size, "digest": "sha256:" + digest}

    def api(self, endpoint, method="GET", data=None, missing_ok=False):
        if method != "GET":
            self.mutations.append((method, endpoint))
        if endpoint == "releases" and method == "POST":
            self.item = {**data, "id": 2, "html_url": "https://example.test/release"}
            return self.item
        if endpoint == "releases/latest":
            return self.latest
        if endpoint == "releases/2":
            if method == "PATCH":
                self.item.update(data)
                self.latest = self.item
                self.ref_exists = True
            return self.item
        raise AssertionError((endpoint,method))


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        self.stack = ExitStack()
        self.addCleanup(self.stack.close)
        root = Path(self.stack.enter_context(tempfile.TemporaryDirectory()))
        notes = root/"release.md"
        notes.write_text("StepX Companion " + release.VERSION)
        self.stack.enter_context(patch.object(release, "NOTES", str(notes)))
        self.assets = root/"stage"
        self.assets.mkdir()
        for name in release.matrix_payloads() + list(release.MATERIALS.values()):
            (self.assets/name).write_bytes(name.encode())
        self.rehash()
        self.git = GithubFixture()
        self.commit = "f"*40

    def rehash(self):
        lines = [f"{release.sha(p)}  {p.name}\n" for p in sorted(self.assets.iterdir()) if p.name != release.CHECKSUMS]
        (self.assets/release.CHECKSUMS).write_text("".join(lines))

    def publish(self):
        return release.publish(self.git, self.commit, self.assets)

    def test_four_archives_apk_media_text_checksums(self):
        self.assertEqual(len(release.matrix_payloads()), 4)
        self.assertEqual(len(release.validate_payloads(self.assets)), 8)

    def test_retired_payload_paths_do_not_enter_the_source_archive(self):
        release.public_tree(["scripts/play_store.py", "desktop/assets/stepx-bridge.jar"])
        for path in ("scripts/stage-release-resources.py", "desktop/assets/stepx-native-gui-readiness.dex"):
            with self.subTest(path=path), self.assertRaises(ValueError):
                release.public_tree(["scripts/play_store.py", path])

    def test_public_materials_exclude_personal_identifiers(self):
        release.public_copy("StepX Companion 0.2.187，微信群更新视频，Android 16")
        for text in ("/home/example/notes", r"C:\Users\example\file", "测试号码 13800000000", "作者个人微信"):
            with self.subTest(text=text), self.assertRaises(ValueError):
                release.public_copy(text)

    def test_matrix_receipts_checked_while_assembling_uploads(self):
        root = self.assets.parent
        archives = root / "matrix"
        archives.mkdir()
        staged = root / "publication"
        for name in release.matrix_payloads():
            archive = archives / name
            archive.write_bytes(name.encode())
            (archives / (name + ".sha256")).write_text(f"{release.sha(archive)}  {name}\n")
        support = {str(self.assets / target): target for target in release.MATERIALS.values()}
        with patch.object(release, "verify_source"), patch.object(release, "OUT_DIR", staged), patch.object(release, "MATERIALS", support):
            release.stage(archives)
            self.assertEqual(len(release.validate_payloads(staged)), 8)
            name = release.matrix_payloads()[0]
            (archives / name).write_bytes(b"storage error")
            with patch.object(release, "OUT_DIR", root / "retry"), self.assertRaisesRegex(ValueError, "hash mismatch"):
                release.stage(archives)

    def test_missing_corrupt_or_extra_asset_prevents_any_mutation(self):
        path=self.assets/release.matrix_payloads()[0]
        saved=path.read_bytes()
        path.unlink()
        with self.assertRaises(ValueError):
            self.publish()
        path.write_bytes(b"truncated")
        with self.assertRaises(ValueError):
            self.publish()
        path.write_bytes(saved)
        (self.assets/"note.tmp").write_text("extra")
        with self.assertRaises(ValueError):
            self.publish()
        self.assertFalse(self.git.mutations)

    def test_verified_draft_becomes_latest_and_rerun_is_read_only(self):
        self.assertEqual(self.publish(), "https://example.test/release")
        self.assertFalse(self.git.item["draft"])
        self.assertFalse(self.git.item["prerelease"])
        self.assertEqual(self.git.latest["id"], self.git.item["id"])
        self.assertEqual(len(self.git.assets), 8)
        self.git.mutations.clear()
        self.publish()
        self.assertFalse(self.git.mutations)

    def test_preserves_existing_published_release(self):
        self.publish()
        self.git.mutations.clear()
        self.git.assets.pop(next(iter(self.git.assets)))
        with self.assertRaisesRegex(ValueError, "leaving it untouched"):
            self.publish()
        self.assertFalse(self.git.mutations)

    def test_partial_draft_resumes_without_reuploading_existing_bytes(self):
        self.git.fail_mid_upload = True
        with self.assertRaisesRegex(RuntimeError, "interrupted"):
            self.publish()
        self.assertTrue(self.git.item["draft"])
        uploaded = set(self.git.assets)
        self.git.mutations.clear()
        self.git.fail_mid_upload = False
        self.publish()
        self.assertTrue(uploaded.isdisjoint(n for action,n in self.git.mutations if action=="upload"))

    def test_rejects_corrupt_server_bytes(self):
        self.git.corrupt_upload = True
        with self.assertRaisesRegex(ValueError, "SHA-256"):
            self.publish()
        self.assertTrue(self.git.item["draft"])
        self.assertEqual(self.git.latest["id"], 1)

    def test_newer_release_keeps_existing_latest(self):
        major, minor, patch = map(int, release.VERSION.split("."))
        self.git.latest = {"tag_name": f"v{major}.{minor}.{patch + 1}", "id": 4}
        with self.assertRaisesRegex(ValueError, "newer"):
            self.publish()
        self.assertTrue(self.git.item["draft"])
        self.assertEqual(self.git.latest["id"], 4)

    def test_moved_branch_blocks_publication_after_staging(self):
        self.git.advance_branch_on_publish = True
        with self.assertRaisesRegex(ValueError, "branch has moved"):
            self.publish()
        self.assertTrue(self.git.item["draft"])

    def test_refuses_unrelated_draft(self):
        self.git.item={"id": 2, "tag_name": release.TAG, "target_commitish": "other",
                       "body": "Someone's draft", "draft": True, "prerelease": False}
        with self.assertRaisesRegex(ValueError, "another draft"):
            self.publish()
        self.assertFalse(self.git.mutations)


if __name__=="__main__":
    unittest.main()
