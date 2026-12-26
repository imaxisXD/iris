"""Fetches one of Iris's own model files, as LlamaEngine.swift names and hashes it: model.py <LlamaEngine.swift> <id> <dir>"""
import hashlib, os, re, subprocess, sys

swift, model, folder = open(sys.argv[1], encoding="utf-8").read(), sys.argv[2], sys.argv[3]


def of(var):
    body = swift.split(f"var {var}:", 1)[1].split("\n    }\n", 1)[0]
    return re.search(rf'case \.{model}: "([^"]+)"', body).group(1)


name, repo, revision, sha = of("fileName"), of("repo"), of("revision"), of("sha256")
path = os.path.join(folder, name)
if not os.path.exists(path):
    part = path + ".part"
    subprocess.run(["curl", "-fsSL", "-C", "-", "--retry", "3", "-o", part,
                    f"https://huggingface.co/{repo}/resolve/{revision}/{name}"], check=True)
    h = hashlib.sha256()
    with open(part, "rb") as f:
        while chunk := f.read(1 << 20):
            h.update(chunk)
    if h.hexdigest() != sha:
        os.remove(part)
        sys.exit(f"{name}: wrong file ({h.hexdigest()})")
    os.rename(part, path)
print(path)
