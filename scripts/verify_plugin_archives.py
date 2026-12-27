"""Compare distributable plugin archives with staging before loading any plugin."""
import argparse
import hashlib
from pathlib import Path
import stat
import tarfile
import tomllib
import zipfile


def verify(staging: Path, extract: Path | None) -> None:
    files = {}
    for path in staging.rglob("*"):
        if path.is_symlink():
            raise SystemExit(f"Unexpected symlink in plugin package: {path}")
        if path.is_file():
            files[path.relative_to(staging).as_posix()] = hashlib.sha256(path.read_bytes()).hexdigest()
    if not files:
        raise SystemExit(f"Empty plugin directory: {staging}")

    # Check every cross-built package too, even when this host cannot load it.
    manifests = list(Path("plugins").glob("*/plugin.toml"))
    names = {p.parent.name for p in manifests}
    if names != {path.parent.name for path in Path("plugins").glob("*/Cargo.toml")}:
        raise SystemExit("Every bundled plugin crate must have a manifest")
    if not manifests or {name.split("/")[0] for name in files} != names:
        raise SystemExit("Packaged plugin names differ from the workspace")
    for source in manifests:
        package = staging / source.parent.name
        checksums = tomllib.loads((package / "checksums.toml").read_text())["files"]
        if (package / "plugin.toml").read_bytes() != source.read_bytes():
            raise SystemExit(f"Stale manifest for {package.name}")
        payloads = {p.name for p in package.iterdir() if p.name not in ("checksums.toml", "README.md")}
        plugin = tomllib.loads(source.read_text())["plugin"]
        entry = plugin["entrypoint"]
        if plugin.get("runtime", "native") == "native":
            if staging.name.startswith("plugins-windows-"):
                entry += ".dll"
            elif staging.name.startswith("plugins-macos-"):
                entry = f"lib{entry}.dylib"
            else:
                entry = f"lib{entry}.so"
        if payloads != {"plugin.toml", entry} or set(checksums) != payloads:
            raise SystemExit(f"Incomplete checksum inventory for {package.name}")
        for name, expected in checksums.items():
            if files.get(f"{package.name}/{name}") != expected:
                raise SystemExit(f"Checksum mismatch for {package.name}/{name}")

    def check_directory(name):
        if name not in (".", "./") and name.removeprefix("./").removesuffix("/") not in names:
            raise SystemExit(f"Unexpected archive directory: {name}")

    def check(name, stream, seen, destination=None):
        # Only write known regular files once, using names from the staging tree.
        name = name.removeprefix("./")
        if name not in files or name in seen:
            raise SystemExit(f"Unexpected or duplicate archive entry: {name}")
        data = stream.read()
        if hashlib.sha256(data).hexdigest() != files[name]:
            raise SystemExit(f"Archived bytes differ for {name}")
        seen.add(name)
        if destination:
            target = destination / name
            target.parent.mkdir(parents=True, exist_ok=True)
            with target.open("xb") as output:
                output.write(data)

    if extract:
        extract.mkdir()
    seen = set()
    with zipfile.ZipFile(staging.with_suffix(".zip")) as archive:
        for member in archive.infolist():
            if stat.S_ISLNK(member.external_attr >> 16):
                raise SystemExit(f"ZIP link: {member.filename}")
            if member.is_dir():
                check_directory(member.filename)
            else:
                with archive.open(member) as stream:
                    check(member.filename, stream, seen, extract)
    if seen != files.keys():
        raise SystemExit(f"ZIP is missing {sorted(files.keys() - seen)}")

    if not staging.name.startswith("plugins-windows-"):
        seen.clear()
        with tarfile.open(staging.with_suffix(".tar.gz"), "r:gz") as archive:
            for member in archive:
                if member.isdir():
                    check_directory(member.name)
                    continue
                if not member.isfile():
                    raise SystemExit(f"Non-file TAR entry: {member.name}")
                with archive.extractfile(member) as stream:
                    check(member.name, stream, seen)
        if seen != files.keys():
            raise SystemExit(f"TAR is missing {sorted(files.keys() - seen)}")

    print(f"Verified {len(manifests)} plugin manifests and {len(files)} archived files for {staging.name}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("staging", type=Path)
    parser.add_argument("--extract", type=Path, help="New directory for native runtime checks")
    options = parser.parse_args()
    verify(options.staging, options.extract)
