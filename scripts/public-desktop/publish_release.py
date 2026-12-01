#!/usr/bin/env python3
"""Stage audited 0.2.187 outputs and atomically publish their verified draft."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
from urllib.error import HTTPError
from urllib.parse import quote
from urllib.request import Request, urlopen

REPO = "xydzf520/stepx"
VERSION = "0.2.187"
TAG = "v" + VERSION
BRANCH = "codex/release-" + VERSION
TITLE = "StepX Companion 0.2.187 · 壁纸库、Google Play 与手机 MCP"
PREFIX = "StepX-Companion-" + VERSION
PLATFORMS = {"linux-x86_64": ".tar.gz", "macos-arm64": ".zip", "macos-x86_64": ".zip", "windows-x86_64": ".zip"}
MATERIALS = {
    "desktop/assets/stepx-companion.apk": PREFIX + "-android.apk",
    "docs/releases/0.2.187/update.mp4": PREFIX + "-update.mp4",
    "docs/releases/0.2.187/wechat.txt": PREFIX + "-wechat.txt",
}
NOTES = "docs/releases/0.2.187/release.md"
CHECKSUMS = "SHA256SUMS.txt"
MARKER = f"<!-- StepX verified release {TAG} -->"
OUT_DIR = Path("dist-publication")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def output(*args):
    return subprocess.check_output(args, text=True).strip()


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def public_tree(files):
    forbidden = ("handoff/google-play-stepx/", "desktop/companion-permissions/", "desktop/amoo-background/",
                 "desktop/gui-native/", "desktop/ota-probe/", "scripts/neo-agent-touch/", "scripts/gui-native-",
                 "scripts/build-native-gui", "desktop/assets/stepx-native-gui")
    paths = {"desktop/assets/stepx-companion-permissions.dex", "desktop/assets/stepx-amoo-background.dex",
             "desktop/assets/stepx-ota.jar", "scripts/companion-permissions.py", "scripts/google-play-compat.py",
             "scripts/build-companion-permissions.sh", "scripts/package-release.py", "scripts/stage-release-resources.py",
             ".github/workflows/release-177-presentation.yml"}
    require(not any(p.startswith(forbidden) or p in paths for p in files),
            "the tagged source tree contains a retired system helper or release entry point")


def public_copy(body):
    patterns = (r"(?:/home/|/Users/|[A-Za-z]:[\\/]Users[\\/])[^\s/\\]+[\\/]",
                r"(?<![0-9])1[3-9][0-9]{9}(?![0-9])", r"\b(?:gh[opusr]_|github_pat_)[A-Za-z0-9_]{12,}",
                r"(?:个人微信|微信号|求职|欢迎内推)")
    require(not any(re.search(pattern, body) for pattern in patterns),
            "public release copy or video metadata contains a personal or local identifier")


def verify_source():
    import tomllib
    version = tomllib.loads(Path("desktop/Cargo.toml").read_text(encoding="utf-8"))["package"]["version"]
    require(version == VERSION, "release and Cargo versions differ")
    files = set(subprocess.check_output(["git", "ls-files", "-z"]).decode().split("\0"))
    # A GitHub release also exposes an automatic archive of the tagged tree.
    # Audit both that tree and the packager's independent binary allowlist.
    public_tree(files)
    for name in (*MATERIALS.keys(), NOTES):
        p = Path(name)
        require(name in files and p.is_file() and not p.is_symlink() and 0 < p.stat().st_size < 2**31,
                f"release input missing, untracked, linked, empty or oversized: {name}")
    probe = json.loads(output("ffprobe", "-v", "error", "-show_entries", "stream=codec_type,codec_name,width,height:format=duration:format_tags",
                              "-of", "json", "docs/releases/0.2.187/update.mp4"))
    require(any(s.get("codec_type") == "video" and s.get("codec_name") == "h264" for s in probe["streams"])
            and any(s.get("codec_type") == "audio" and s.get("codec_name") == "aac" for s in probe["streams"])
            and float(probe["format"]["duration"]) > 5, "group video must be playable H.264 with AAC audio")
    tags = probe["format"].get("tags", {})
    require(not any("location" in key.lower() for key in tags), "group video contains location metadata")
    public_copy(json.dumps(tags, ensure_ascii=False))
    for name in [NOTES, "docs/releases/0.2.187/wechat.txt"]:
        body = Path(name).read_text(encoding="utf-8")
        public_copy(body)
        require(VERSION in body and len(body.strip()) > 40, f"missing 0.2.187 user-facing copy in {name}")


def matrix_payloads():
    return [PREFIX + "-" + platform + ext for platform, ext in PLATFORMS.items()]


def stage(source):
    verify_source()
    require(not OUT_DIR.exists(), "staging destination must be fresh")
    OUT_DIR.mkdir()
    for name in matrix_payloads():
        archive = source / name
        receipt = source / (name + ".sha256")
        require(archive.is_file() and 0 < archive.stat().st_size < 2**31, f"missing or oversized archive: {name}")
        parts = receipt.read_text(encoding="utf-8").split()
        require(len(parts) == 2 and parts[1] == name and parts[0] == sha(archive), f"hash mismatch: {name}")
        shutil.copy2(archive, OUT_DIR / name)
    for relative, name in MATERIALS.items():
        shutil.copy2(relative, OUT_DIR / name)
    manifest = "".join(f"{sha(p)}  {p.name}\n" for p in sorted(OUT_DIR.iterdir()))
    (OUT_DIR / CHECKSUMS).write_text(manifest, encoding="utf-8", newline="\n")


class Github:
    def __init__(self, token):
        self.token = token
        self.root = f"https://api.github.com/repos/{REPO}/"

    def api(self, endpoint, method="GET", data=None, missing_ok=False):
        url = self.root + endpoint
        req = Request(url, method=method, headers={
            "Authorization": "Bearer " + self.token,
            "Accept": "application/vnd.github+json", "X-GitHub-Api-Version": "2022-11-28",
            "Content-Type": "application/json", "User-Agent": "stepx-verified-release",
        }, data=json.dumps(data).encode("utf-8") if data is not None else None)
        try:
            with urlopen(req, timeout=40) as response:
                body = response.read()
                return json.loads(body) if body else None
        except HTTPError as error:
            if missing_ok and error.code == 404:
                return None
            raise RuntimeError(f"GitHub {method} {endpoint} failed with HTTP {error.code}") from error

    def release(self):
        for page in range(1, 101):
            records = self.api(f"releases?per_page=100&page={page}")
            matches = [r for r in records if r["tag_name"] == TAG]
            require(len(matches) <= 1, "ambiguous release list")
            if matches:
                return self.api("releases/" + str(matches[0]["id"]))
            if len(records) < 100:
                return None
        raise ValueError("release list too long to inspect safely")

    def check_refs(self, commit):
        branch = self.api("git/ref/heads/" + quote(BRANCH, safe="/"))
        require(branch["object"]["type"] == "commit" and branch["object"]["sha"] == commit,
                "release branch has moved; publishing stopped")
        tag = self.api("git/ref/tags/" + TAG, missing_ok=True)
        if tag:
            obj = tag["object"]
            if obj["type"] == "tag":
                obj = self.api("git/tags/" + obj["sha"])["object"]
            require(obj["type"] == "commit" and obj["sha"] == commit, "existing tag points at another commit")
        return bool(tag)

    def asset_map(self, rid):
        records = self.api(f"releases/{rid}/assets?per_page=100")
        require(len(records) == len({r["name"] for r in records}), "duplicate release asset names")
        return {r["name"]: r for r in records}

    def upload(self, path):
        # gh streams large assets and obtains credentials only from the job env.
        subprocess.run(["gh", "release", "upload", TAG, str(path), "--repo", REPO], check=True)


def matches(item, path, digest):
    return item.get("state") == "uploaded" and item.get("size") == path.stat().st_size and item.get("digest") == "sha256:" + digest


def validate_payloads(folder):
    names = set(matrix_payloads()) | set(MATERIALS.values())
    require({p.name for p in folder.iterdir()} == names | {CHECKSUMS}, "staged payload names differ from the release list")
    hashes = {p.name: sha(p) for p in sorted(folder.iterdir())}
    lines = [f"{hashes[name]}  {name}" for name in sorted(names)]
    require((folder / CHECKSUMS).read_text(encoding="utf-8").splitlines() == lines, "SHA256SUMS.txt no longer matches staged assets")
    return hashes


def publish(git, commit, folder):
    local = validate_payloads(folder)
    tag_exists = git.check_refs(commit)
    release = git.release()
    body = Path(NOTES).read_text(encoding="utf-8").strip() + "\n\n" + MARKER
    if release is not None and not release["draft"]:
        # A successful run is rerunnable without ever modifying published bytes.
        assets = git.asset_map(release["id"])
        require(tag_exists and not release["prerelease"] and set(assets) == set(local)
                and all(matches(assets[n], folder / n, d) for n, d in local.items()),
                "an existing published release differs; leaving it untouched")
        return release["html_url"]
    if release is None:
        release = git.api("releases", "POST", {"tag_name": TAG, "target_commitish": commit, "name": TITLE,
                          "body": body, "draft": True, "prerelease": False, "make_latest": "false"})
    rid = release["id"]
    require(release["draft"] and MARKER in (release.get("body") or "") and release["target_commitish"] == commit,
            "another draft already uses this tag; leaving it untouched")
    assets = git.asset_map(rid)
    require(set(assets) <= set(local), "draft contains assets that do not belong to this release")
    for name, digest in local.items():
        path = folder / name
        if name in assets:
            if matches(assets[name], path, digest):
                continue
            require(assets[name].get("state") == "starter" and assets[name].get("size", 0) == 0,
                    "a draft asset already contains different bytes; leaving it untouched")
            git.api("releases/assets/" + str(assets[name]["id"]), "DELETE")
        git.upload(path)
    assets = git.asset_map(rid)
    require(set(assets) == set(local) and all(matches(assets[n], folder / n, d) for n, d in local.items()),
            "GitHub asset list, lengths or SHA-256 digests differ; release is still a draft")
    git.check_refs(commit)
    latest = git.api("releases/latest", missing_ok=True)
    if latest:
        other = re.fullmatch(r"v?(\d+)\.(\d+)\.(\d+)", latest["tag_name"])
        require(other is not None and tuple(map(int, other.groups())) <= tuple(map(int, VERSION.split("."))),
                "a different newer stable release is already latest; draft preserved")
    current = git.api("releases/" + str(rid))
    require(current["draft"] and current["target_commitish"] == commit and MARKER in (current.get("body") or ""),
            "draft ownership or target changed during upload")
    published = git.api("releases/" + str(rid), "PATCH", {"name": TITLE, "body": body, "draft": False,
                         "prerelease": False, "make_latest": "true"})
    require(not published["draft"] and not published["prerelease"] and published["tag_name"] == TAG,
            "publication state could not be confirmed")
    require(git.api("releases/latest")["id"] == rid, "published but latest could not be confirmed")
    return published["html_url"]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("operation", choices=("check", "stage", "publish"))
    parser.add_argument("--artifacts", type=Path, default=Path("native-artifacts"))
    args = parser.parse_args()
    if args.operation == "check":
        verify_source()
    elif args.operation == "stage":
        stage(args.artifacts)
    else:
        require(os.getenv("GITHUB_REPOSITORY") == REPO and os.getenv("GITHUB_REF") == "refs/heads/" + BRANCH,
                "publication must run in the selected public release branch")
        sha_value = os.environ["GITHUB_SHA"]
        require(re.fullmatch("[0-9a-f]{40}", sha_value) and output("git", "rev-parse", "HEAD") == sha_value, "checkout differs from the run SHA")
        print(publish(Github(os.environ["GH_TOKEN"]), sha_value, OUT_DIR))


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, OSError, RuntimeError, subprocess.SubprocessError) as exc:
        sys.exit("Release step failed: " + str(exc))
