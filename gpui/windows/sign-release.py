"""Signs a Windows release of Iris: writes the installer's manifest (label, version, the
installer's SHA-256) and its Ed25519 signature, .manifest.sig, beside the installer, under the
installer's own name (Iris-Setup-x64.exe -> Iris-Setup-x64.manifest; Iris-Setup-arm64.exe ->
Iris-Setup-arm64.manifest). Iris installs a release only when the signature matches a key built
into it (update_win.rs). Run it once per installer.

usage: uv run --with cryptography python sign-release.py <Iris-Setup-x64.exe | Iris-Setup-arm64.exe> <version> <private-key.pem>
The private key never goes in the repository.
"""
import hashlib, sys
from pathlib import Path
from cryptography.hazmat.primitives.serialization import load_pem_private_key

setup, version, key = Path(sys.argv[1]), sys.argv[2].lstrip("v"), Path(sys.argv[3])
if setup.name not in ("Iris-Setup-x64.exe", "Iris-Setup-arm64.exe"):
    sys.exit(f"{setup.name}: a release's installer is Iris-Setup-x64.exe or Iris-Setup-arm64.exe (Iris looks for the manifest under that name)")
digest = hashlib.sha256()
with setup.open("rb") as installer:
    for chunk in iter(lambda: installer.read(1 << 20), b""):
        digest.update(chunk)
sha = digest.hexdigest()
manifest = f"iris windows release v1\nversion {version}\nsha256 {sha}\n".encode()
private = load_pem_private_key(key.read_bytes(), password=None)
(setup.parent / f"{setup.stem}.manifest").write_bytes(manifest)
(setup.parent / f"{setup.stem}.manifest.sig").write_bytes(private.sign(manifest))
print(f"signed Iris {version} ({setup.name}): sha256 {sha}")
