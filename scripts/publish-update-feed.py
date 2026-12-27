#!/usr/bin/env python3
"""Maintainer CLI for Iris's signed update feed (`policy.json` on the orphan `updates` branch).

Signs a single atomic `policy.json` envelope with the split Ed25519 policy key (separate from the
Windows installer signing key), verifies live GitHub release assets exist BEFORE allowing a
required/unsafe flip, runs Iris's own `--verify-policy --eval` binary across every released version,
and pushes atomically to `imaxisXD/iris` branch `updates` (only when `--push` is given; dry-run by
default).

Usage:
  uv run --with cryptography python3 scripts/publish-update-feed.py \\
    --platform all --latest 0.9.6 --level recommended \\
    --why "Actionable update cards, faster answers, and lighter writing." \\
    --note "Smoother flower and faster opening." \\
    --push

  uv run --with cryptography python3 scripts/publish-update-feed.py \\
    --platform all --latest 0.9.6 --level required --min-version 0.9.6 \\
    --why "This version can paste the wrong text in some chat apps. Updating takes about a minute." \\
    --push
"""

from __future__ import annotations

import argparse
import base64
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import urllib.error
import urllib.request
from pathlib import Path

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
from cryptography.hazmat.primitives.serialization import load_pem_private_key

REPO_ROOT = Path(__file__).resolve().parent.parent
FEED_URL = "https://raw.githubusercontent.com/imaxisXD/iris/updates/policy.json"
DOWNLOADS_BASE = "https://github.com/imaxisXD/iris/releases/download/"
PUBLIC_REPO_REMOTE = "https://github.com/imaxisXD/iris.git"
POLICY_DOMAIN = b"iris-update-policy-v1\n"
DEFAULT_KEY_PATH = Path.home() / ".config/iris/update-keys/iris-policy-primary.pem"

# Committed public Windows release keys (mirrors gpui/src/update_win.rs) so we verify live
# Windows installer signatures before ever flipping a hard update toward a Windows build.
WINDOWS_RELEASE_PUB_HEXES = [
    "ae33a43cf482523d05b7ea1a0098cf651c944a75f317aaf6b61a54501f9ce26e",
    "89fe729fc6e8bf9edb745aae5bd5709eba2bc1495238c07c541562a61939df4a",
]

PLATFORMS = ("macos-arm64", "windows-x64", "windows-arm64")
# Windows on ARM: Windows 11 only (the native ARM installer refuses anything older).
DEFAULT_MIN_OS = {"macos-arm64": "14.0", "windows-x64": "10.0.19041", "windows-arm64": "10.0.22000"}
EVAL_OS = {"macos-arm64": "15.2", "windows-x64": "10.0.22631", "windows-arm64": "10.0.22631"}
# Each Windows platform's installer on a release (its .manifest and .manifest.sig sit beside it).
WINDOWS_SETUP = {"windows-x64": "Iris-Setup-x64", "windows-arm64": "Iris-Setup-arm64"}
SEMVER_RE = re.compile(r"^v?(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?$")
FORBIDDEN_COPY_RE = re.compile(r"(https?://|www\.|://|[<>])", re.IGNORECASE)


def fail(msg: str) -> None:
    print(f"publish-update-feed: ERROR: {msg}", file=sys.stderr)
    sys.exit(1)


def parse_semver(raw: str) -> tuple[int, int, int, str]:
    m = SEMVER_RE.match(raw.strip())
    if not m:
        fail(f"invalid SemVer: {raw!r} (expected MAJOR.MINOR.PATCH)")
    return (int(m.group(1)), int(m.group(2)), int(m.group(3)), m.group(4) or "")


def semver_key(raw: str) -> tuple[int, int, int, int, str]:
    maj, min_, pat, pre = parse_semver(raw)
    # Stable release sorts higher than prerelease of same core version.
    return (maj, min_, pat, 1 if not pre else 0, pre)


def normalize_ver(raw: str) -> str:
    maj, min_, pat, pre = parse_semver(raw)
    return f"{maj}.{min_}.{pat}" + (f"-{pre}" if pre else "")


def validate_copy(label: str, text: str, max_len: int) -> str:
    cleaned = " ".join(text.strip().split())
    if not cleaned:
        fail(f"{label} cannot be empty")
    if len(cleaned) > max_len:
        fail(f"{label} is {len(cleaned)} chars (max {max_len}): {cleaned!r}")
    if FORBIDDEN_COPY_RE.search(cleaned):
        fail(f"{label} contains a URL or markup (forbidden in signed policy): {cleaned!r}")
    return cleaned


def changelog_versions() -> list[str]:
    cl = REPO_ROOT / "Sources/Iris/Resources/Changelog.md"
    if not cl.exists():
        return ["0.4.0", "0.5.0", "0.6.0", "0.7.0", "0.8.0"]
    found = []
    for line in cl.read_text(encoding="utf-8").splitlines():
        m = re.match(r"^#\s+v?(\d+\.\d+\.\d+)", line.strip())
        if m and m.group(1) not in found:
            found.append(m.group(1))
    return sorted(found, key=semver_key)


def load_base_policy(base_path: str | None) -> dict:
    if base_path:
        raw = Path(base_path).read_bytes()
        env = json.loads(raw)
        if "payload" in env:
            return json.loads(base64.b64decode(env["payload"]))
        return env
    try:
        req = urllib.request.Request(FEED_URL, headers={"User-Agent": "iris-publish-feed/1"})
        with urllib.request.urlopen(req, timeout=10) as resp:
            if resp.status == 200:
                env = json.loads(resp.read())
                return json.loads(base64.b64decode(env["payload"]))
    except urllib.error.HTTPError as e:
        if e.code != 404:
            print(f"note: could not fetch live feed ({e.code}); starting fresh at seq 1", file=sys.stderr)
    except Exception as e:
        print(f"note: could not fetch live feed ({e}); starting fresh at seq 1", file=sys.stderr)
    return {"v": 1, "seq": 0, "platforms": {}}


def http_head_length(url: str) -> int:
    req = urllib.request.Request(url, method="HEAD", headers={"User-Agent": "iris-publish-feed/1"})
    try:
        with urllib.request.urlopen(req, timeout=20) as resp:
            if resp.status != 200:
                fail(f"asset check failed ({resp.status}): {url}")
            return int(resp.headers.get("Content-Length") or "0")
    except urllib.error.HTTPError as e:
        fail(f"asset missing ({e.code}): {url}")
    except Exception as e:
        fail(f"asset unreachable ({e}): {url}")
    return 0


def http_get_bytes(url: str) -> bytes:
    req = urllib.request.Request(url, headers={"User-Agent": "iris-publish-feed/1"})
    try:
        with urllib.request.urlopen(req, timeout=20) as resp:
            if resp.status != 200:
                fail(f"asset download failed ({resp.status}): {url}")
            return resp.read()
    except Exception as e:
        fail(f"could not fetch {url}: {e}")
    return b""


def verify_live_assets(platform: str, version: str) -> None:
    tag = f"v{version}"
    if platform == "macos-arm64":
        url = f"{DOWNLOADS_BASE}{tag}/Iris.zip"
        length = http_head_length(url)
        if length < 1_000_000:
            fail(f"macOS asset looks too small ({length} bytes): {url}")
        print(f"  ✓ verified live macOS asset: {url} ({length / 1_000_000:.1f} MB)")
    elif platform in WINDOWS_SETUP:
        setup = WINDOWS_SETUP[platform]
        exe_url = f"{DOWNLOADS_BASE}{tag}/{setup}.exe"
        man_url = f"{DOWNLOADS_BASE}{tag}/{setup}.manifest"
        sig_url = f"{DOWNLOADS_BASE}{tag}/{setup}.manifest.sig"
        length = http_head_length(exe_url)
        if length < 1_000_000:
            fail(f"Windows installer looks too small ({length} bytes): {exe_url}")
        manifest = http_get_bytes(man_url)
        sig = http_get_bytes(sig_url)
        if len(sig) != 64:
            fail(f"Windows manifest signature has wrong length ({len(sig)}): {sig_url}")
        verified = False
        for hex_key in WINDOWS_RELEASE_PUB_HEXES:
            pub = Ed25519PublicKey.from_public_bytes(bytes.fromhex(hex_key))
            try:
                pub.verify(sig, manifest)
                verified = True
                break
            except Exception:
                continue
        if not verified:
            fail(f"Windows manifest signature does not verify against Iris release keys: {sig_url}")
        lines = manifest.decode("utf-8", errors="replace").splitlines()
        if len(lines) < 3 or lines[0].strip() != "iris windows release v1" or lines[1].strip() != f"version {version}":
            fail(f"Windows manifest version mismatch (expected {version}): {lines!r}")
        print(f"  ✓ verified live Windows installer + signed manifest ({platform}): {exe_url} ({length / 1_000_000:.1f} MB)")


def find_iris_binary(explicit: str | None) -> Path:
    if explicit:
        p = Path(explicit)
        if not p.exists():
            fail(f"--iris-bin not found: {p}")
        return p
    for cand in [
        REPO_ROOT / "gpui/target/release/iris",
        REPO_ROOT / "gpui/target/debug/iris",
        REPO_ROOT / "build/Iris.app/Contents/MacOS/Iris",
    ]:
        if cand.exists():
            return cand
    fail("no compiled Iris binary found (build gpui first or pass --iris-bin)")
    raise AssertionError


def run_binary_matrix(iris_bin: Path, policy_path: Path, payload: dict, test_keys: bool) -> None:
    cmd = [str(iris_bin), "--verify-policy", str(policy_path)]
    if test_keys:
        cmd.append("--test-keys")
    res = subprocess.run(cmd, capture_output=True, text=True)
    if res.returncode != 0:
        fail(f"compiled binary rejected signed policy!\nstdout: {res.stdout}\nstderr: {res.stderr}")
    print(f"✓ binary verification: {res.stdout.strip()}")

    versions = changelog_versions()
    for entry in payload["platforms"].values():
        for v in [entry.get("latest"), entry.get("min_version"), *entry.get("blocked", [])]:
            if v and v not in versions:
                versions.append(v)
    versions = sorted(set(versions), key=semver_key) + ["dev"]

    print("\nVerdict matrix (as evaluated by compiled Iris binary):")
    print(f"  {'platform':<14} {'installed':<10} {'verdict':<16} {'target':<10} why")
    print("  " + "-" * 78)
    by_plat_verdict: dict[str, dict[str, list[str]]] = {}
    for plat in sorted(payload["platforms"].keys()):
        os_ver = EVAL_OS.get(plat, "15.0")
        groups: dict[str, list[str]] = {}
        for inst in versions:
            ecmd = [str(iris_bin), "--verify-policy", str(policy_path)]
            if test_keys:
                ecmd.append("--test-keys")
            ecmd += ["--eval", plat, inst, os_ver]
            eres = subprocess.run(ecmd, capture_output=True, text=True)
            if eres.returncode != 0:
                fail(f"eval failed for {plat} {inst}: {eres.stderr}")
            parts = eres.stdout.strip().split("\t")
            kind = parts[0] if len(parts) > 0 else "?"
            tgt = parts[1] if len(parts) > 1 else "-"
            why = parts[2] if len(parts) > 2 else "-"
            print(f"  {plat:<14} {inst:<10} {kind:<16} {tgt:<10} {why}")
            if inst != "dev":
                groups.setdefault(kind, []).append(inst)
        by_plat_verdict[plat] = groups

    ux_desc = {
        "unsafe": "HARD KILL-SWITCH (no way on without it, blocks Open Iris & Quick Fix)",
        "recalled-unsafe": "RECALLED UNSAFE (no fix yet, blocks checking text)",
        "required": "HARD GATE (pre-stage + clickable card + Open Iris/Quick Fix gate)",
        "recalled": "RECALLED (fix on the way, bypassable)",
        "recommended": "RECOMMENDED (pre-stage + clickable card + panel strip, non-blocking)",
        "available": "SOFT (version-scoped clickable card + panel strip, downloads on click)",
        "up-to-date": "up-to-date (no prompt)",
    }
    print("\nWho gets what:")
    for plat, groups in by_plat_verdict.items():
        e = payload["platforms"][plat]
        print(f"  [{plat}] latest={e['latest']} level={e['level']} min_version={e.get('min_version') or '-'} blocked={e.get('blocked') or []}")
        for kind in ("unsafe", "recalled-unsafe", "required", "recalled", "recommended", "available", "up-to-date"):
            vers = groups.get(kind)
            if vers:
                print(f"    • {', '.join(vers):<30} → {ux_desc.get(kind, kind)}")
        if e.get("min_version") and semver_key(e["min_version"]) < semver_key(e["latest"]):
            print(
                f"    ! Note: min_version ({e['min_version']}) < latest ({e['latest']}): "
                f"versions >= {e['min_version']} get {e['level'].upper()}, NOT a hard gate. "
                f"Pass --level required --min-version {e['latest']} to hard-push everyone."
            )


def sign_policy(payload: dict, key_path: Path, key_id: str) -> bytes:
    if not key_path.exists():
        fail(f"policy signing key not found: {key_path}")
    priv = load_pem_private_key(key_path.read_bytes(), password=None)
    compact = json.dumps(payload, separators=(",", ":"), sort_keys=True).encode("utf-8")
    payload_b64 = base64.standard_b64encode(compact).decode("ascii")
    sig = priv.sign(POLICY_DOMAIN + payload_b64.encode("ascii"))
    envelope = {
        "payload": payload_b64,
        "sigs": [
            {
                "key": key_id,
                "sig": base64.standard_b64encode(sig).decode("ascii"),
            }
        ],
    }
    return (json.dumps(envelope, indent=2) + "\n").encode("utf-8")


def push_to_updates_branch(envelope_bytes: bytes, seq: int, summary: str, remote: str) -> None:
    tmp = Path(tempfile.mkdtemp(prefix="iris-updates-branch-"))
    try:
        def git(*args: str, check: bool = True) -> subprocess.CompletedProcess:
            return subprocess.run(["git", "-C", str(tmp), *args], capture_output=True, text=True, check=check)

        git("init", "-q")
        git("remote", "add", "origin", remote)
        fetched = git("fetch", "--depth=1", "origin", "updates", check=False)
        if fetched.returncode == 0:
            git("checkout", "-q", "-B", "updates", "FETCH_HEAD")
        else:
            git("checkout", "-q", "--orphan", "updates")
        (tmp / "policy.json").write_bytes(envelope_bytes)
        git("add", "policy.json")
        git("commit", "-q", "-m", f"policy seq {seq}: {summary}")
        push = git("push", "origin", "updates", check=False)
        if push.returncode != 0:
            fail(f"git push to {remote} updates branch failed:\n{push.stderr}")
        print(f"✓ pushed policy seq {seq} to {remote} (branch: updates)")
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def main() -> None:
    p = argparse.ArgumentParser(description="Sign and publish Iris's update policy feed.")
    p.add_argument("--platform", choices=[*PLATFORMS, "all"], required=True)
    p.add_argument("--latest", help="Latest release version (e.g. 0.8.0)")
    p.add_argument("--level", "--tier", dest="level", choices=["soft", "recommended", "required", "unsafe"], default="soft")
    p.add_argument("--min-version", help="Minimum allowed version (optional; defaults to --latest for required/unsafe unless --block is used)")
    p.add_argument("--clear-min-version", action="store_true", help="Clear min_version (retract a hard floor)")
    p.add_argument("--min-os", help="Minimum OS version for the platform(s)")
    p.add_argument("--block", action="append", default=[], help="Block a specific broken version (repeatable)")
    p.add_argument("--unblock", action="append", default=[], help="Remove a version from blocked (repeatable)")
    p.add_argument("--why", help="Plain-English reason shown for required/unsafe/blocked versions (max 160 chars, no URLs)")
    p.add_argument("--note", action="append", default=[], help="Changelog bullet (repeatable, max 5)")
    p.add_argument("--base", help="Base policy.json file instead of fetching live feed")
    p.add_argument("--key", default=str(DEFAULT_KEY_PATH), help="Ed25519 private policy key PEM")
    p.add_argument("--key-id", help="Key ID (default: policy-2026-a or policy-2026-b for backup key)")
    p.add_argument("--iris-bin", help="Path to compiled Iris binary for --verify-policy")
    p.add_argument("--test-keys", action="store_true", help="Allow compiled test key when verifying")
    p.add_argument("--skip-asset-check", action="store_true", help="Skip live GitHub asset HEAD checks (dry-run only)")
    p.add_argument("--out", help="Write signed policy.json to this local path")
    p.add_argument("--remote", default=PUBLIC_REPO_REMOTE, help="Git remote to push the updates branch to")
    p.add_argument("--push", action="store_true", help="Push signed policy.json to the updates branch (dry-run if omitted)")
    p.add_argument("--yes", action="store_true", help="Skip interactive confirmation prompt")
    args = p.parse_args()

    payload = load_base_policy(args.base)
    current_seq = int(payload.get("seq", 0))
    next_seq = max(1, current_seq + 1)
    payload["v"] = 1
    payload["seq"] = next_seq
    platforms_map = payload.setdefault("platforms", {})

    targets = list(PLATFORMS) if args.platform == "all" else [args.platform]
    why_clean = validate_copy("--why", args.why, 160) if args.why else None
    notes_clean = [validate_copy("--note", n, 140) for n in args.note[:5]] if args.note else None

    for plat in targets:
        entry = dict(platforms_map.get(plat) or {})
        latest = normalize_ver(args.latest) if args.latest else entry.get("latest")
        if not latest:
            fail(f"--latest is required for platform {plat} (not yet in base policy)")
        entry["latest"] = latest
        entry["min_os"] = args.min_os or entry.get("min_os") or DEFAULT_MIN_OS[plat]

        blocked = [normalize_ver(v) for v in entry.get("blocked", [])]
        for b in args.block:
            nb = normalize_ver(b)
            if nb not in blocked:
                blocked.append(nb)
        for ub in args.unblock:
            nub = normalize_ver(ub)
            blocked = [v for v in blocked if v != nub]
        entry["blocked"] = sorted(blocked, key=semver_key)

        prev_min = entry.get("min_version")
        if args.clear_min_version:
            entry["min_version"] = None
            entry["level"] = args.level if args.level in ("soft", "recommended") else "soft"
        elif args.level in ("soft", "recommended"):
            if args.min_version:
                entry["min_version"] = normalize_ver(args.min_version)
            else:
                entry.setdefault("min_version", None)
                if prev_min and semver_key(prev_min) < semver_key(latest):
                    print(
                        f"note: {plat} keeps existing min_version={prev_min} from seq {current_seq} "
                        f"(versions < {prev_min} stay required; >= {prev_min} get {args.level}). "
                        f"Use --clear-min-version to lift the floor.",
                        file=sys.stderr,
                    )
            entry["level"] = args.level
        else:
            if args.min_version:
                entry["min_version"] = normalize_ver(args.min_version)
            elif not entry["blocked"]:
                entry["min_version"] = latest
            entry["level"] = args.level

        if why_clean is not None:
            entry["why"] = why_clean
        elif args.level in ("required", "unsafe") and not entry.get("why"):
            fail(f"--why is required when pushing a {args.level} update")
        elif args.level in ("soft", "recommended") and not entry.get("min_version") and not entry.get("blocked"):
            entry["why"] = None
        elif args.level in ("soft", "recommended") and entry.get("why") and prev_min and semver_key(prev_min) < semver_key(latest):
            print(
                f"note: {plat} carries over previous --why ({entry['why']!r}) for versions < {prev_min}. "
                f"Pass --why to refresh it.",
                file=sys.stderr,
            )

        if notes_clean is not None:
            entry["notes"] = notes_clean
        else:
            entry.setdefault("notes", [])

        # Safety invariants
        if entry.get("min_version") and semver_key(entry["min_version"]) > semver_key(entry["latest"]):
            fail(f"{plat}: min_version ({entry['min_version']}) > latest ({entry['latest']})")
        if entry["latest"] in entry["blocked"]:
            fail(f"{plat}: latest ({entry['latest']}) cannot also be in blocked")

        platforms_map[plat] = entry

    is_hard_any = any(
        e.get("level") in ("required", "unsafe") or e.get("min_version") or e.get("blocked")
        for e in platforms_map.values()
    )
    is_unsafe_any = any(e.get("level") == "unsafe" for e in platforms_map.values())

    if args.skip_asset_check and args.push and is_hard_any:
        fail("--skip-asset-check is forbidden when pushing a required/unsafe update")

    if not args.skip_asset_check:
        print("→ Checking live GitHub release assets…")
        for plat in targets:
            verify_live_assets(plat, platforms_map[plat]["latest"])

    key_path = Path(args.key).expanduser()
    key_id = args.key_id or ("policy-2026-b" if "backup" in key_path.name else "policy-2026-a")
    envelope_bytes = sign_policy(payload, key_path, key_id)

    with tempfile.NamedTemporaryFile(prefix="iris-policy-", suffix=".json", delete=False) as tf:
        tf.write(envelope_bytes)
        tmp_policy = Path(tf.name)

    try:
        iris_bin = find_iris_binary(args.iris_bin)
        run_binary_matrix(iris_bin, tmp_policy, payload, args.test_keys)

        # Remind about legacy 0.4.0-0.7.0 two-half recall if any older version is blocked/below min.
        legacy_hit = []
        for plat, e in platforms_map.items():
            for v in e.get("blocked", []):
                if semver_key(v) <= semver_key("0.7.0"):
                    legacy_hit.append(v)
        if legacy_hit:
            print("\n! Legacy recall reminder (Iris 0.4.0–0.7.0 read GitHub's /releases/latest API):")
            for v in sorted(set(legacy_hit)):
                print(f"    gh release edit v{v} --repo imaxisXD/iris --prerelease")

        if args.out:
            Path(args.out).write_bytes(envelope_bytes)
            print(f"\n✓ wrote signed policy to {args.out}")

        if not args.push:
            print("\nDry run complete (nothing pushed). Re-run with --push to publish.")
            return

        if is_hard_any and not args.yes:
            phrase = "PUBLISH UNSAFE" if is_unsafe_any else "PUBLISH REQUIRED"
            typed = input(f"\nThis publishes a HARD update policy. Type {phrase!r} to continue: ").strip()
            if typed != phrase:
                fail("aborted by user")

        summary = f"{args.platform} {args.level}"
        if args.latest:
            summary += f" latest={normalize_ver(args.latest)}"
        push_to_updates_branch(envelope_bytes, next_seq, summary, args.remote)
    finally:
        tmp_policy.unlink(missing_ok=True)


if __name__ == "__main__":
    main()
