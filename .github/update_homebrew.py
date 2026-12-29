import hashlib
import re
import sys
import tempfile
from pathlib import Path

PLATFORMS = {"macos-arm64", "linux-arm64", "linux-x86_64"}
BASE = "https://github.com/danibram/blood-status-line/releases/download"
PAIR = re.compile(
    rf'^(?P<indent> *)url "{re.escape(BASE)}/v(?P<version>[0-9.]+)/'
    r'blood-status-line-(?P=version)-(?P<platform>[a-z0-9_-]+)\.tar\.gz"\n'
    r'(?P=indent)sha256 "[0-9a-f]{64}"$', re.MULTILINE
)


def version_tuple(version):
    if not re.fullmatch(r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}", version):
        raise ValueError(f"Invalid release version: {version}")
    return tuple(map(int, version.split(".")))


def update(tag, assets, formula):
    if not tag.startswith("v"):
        raise ValueError("Expected a vX.Y.Z release tag")
    version = tag[1:]
    target = version_tuple(version)
    source = formula.read_text()
    pairs = list(PAIR.finditer(source))
    if len(pairs) != len(PLATFORMS) or {m["platform"] for m in pairs} != PLATFORMS:
        raise ValueError("Expected one URL and checksum per supported platform")
    current = pairs[0]["version"]
    if any(m["version"] != current for m in pairs) or version_tuple(current) > target:
        raise ValueError("Refusing to overwrite newer or inconsistent formula versions")

    names = {p: f"blood-status-line-{version}-{p}.tar.gz" for p in PLATFORMS}
    if {f.name for f in assets.glob("*.tar.gz")} != set(names.values()):
        raise ValueError(f"Unexpected or missing release archives for {tag}")
    hashes = {name: hashlib.sha256((assets / name).read_bytes()).hexdigest() for name in names.values()}
    manifest = sorted(f"{digest}  {name}" for name, digest in hashes.items())
    if sorted((assets / "SHA256SUMS").read_text().splitlines()) != manifest:
        raise ValueError("SHA256SUMS does not match the three release archives")

    def replace(match):
        name = names[match["platform"]]
        indent = match["indent"]
        return f'{indent}url "{BASE}/{tag}/{name}"\n{indent}sha256 "{hashes[name]}"'

    result = PAIR.sub(replace, source)
    if result == source:
        return
    if current == version:
        raise ValueError(f"Checksums changed for published version {tag}")
    with tempfile.TemporaryDirectory(dir=formula.parent) as tmp:
        staged = Path(tmp) / formula.name
        staged.write_text(result)
        staged.chmod(formula.stat().st_mode)
        staged.replace(formula)


if __name__ == "__main__":
    if len(sys.argv) != 4:
        sys.exit("Usage: update_homebrew.py vX.Y.Z ARCHIVES FORMULA")
    update(sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3]))
