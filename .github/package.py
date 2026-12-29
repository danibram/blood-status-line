import gzip
import io
import re
import sys
import tarfile
from pathlib import Path


def package(platform, compiler):
    version = re.search(r'version: "(\d+\.\d+\.\d+)"', Path("src/package.blood").read_text())[1]
    archive = Path("dist") / f"blood-status-line-{version}-{platform}.tar.gz"
    archive.parent.mkdir(exist_ok=True)
    files = {"blood-status-line": Path("build/blood-status-line"), "LICENSE": Path("LICENSE")}
    for name in ("LICENSE", "THIRD-PARTY-NOTICES.md", "UNICODE-LICENSE.txt"):
        files[f"licenses/blood/{name}"] = compiler / name

    with archive.open("wb") as output, gzip.GzipFile(filename="", fileobj=output, mode="wb", mtime=0) as stream:
        with tarfile.open(fileobj=stream, mode="w", format=tarfile.USTAR_FORMAT) as tar:
            for name, source in files.items():
                data = source.read_bytes()
                if not data:
                    raise ValueError(f"Empty file: {source}")
                info = tarfile.TarInfo(name)
                info.mode = 0o755 if name == "blood-status-line" else 0o644
                info.size = len(data)
                tar.addfile(info, io.BytesIO(data))
    print(archive)


if __name__ == "__main__":
    package(sys.argv[1], Path(sys.argv[2]))
