"""Pack native Halo builds and assemble a portable executable or ZIP."""

import argparse
import gzip
import hashlib
import io
import json
from pathlib import Path
import re
import stat
import tarfile
import zipfile
import zlib


ROOT = Path(__file__).resolve().parents[1]
BUNDLE = "halo-universal.zip"
BUNDLE_HASH = BUNDLE + ".sha256"


def readme():
    # Use LF even when different runners have different checkout settings.
    text = (ROOT / "halo/RELEASE.md").read_text(encoding="utf-8").rstrip()
    if not text:
        raise ValueError("empty halo/RELEASE.md")
    text += "\n\n## License terms\n\nChoose either the MIT License or the Apache License 2.0.\n"
    for name in ("LICENSE-MIT", "LICENSE-APACHE"):
        terms = (ROOT / name).read_text(encoding="utf-8").rstrip("\n")
        if not terms.strip():
            raise ValueError(f"empty {name}")
        text += f"\n### {name}\n\n```text\n{terms}\n```\n"
    return text.encode("utf-8")


def names(target):
    if not re.fullmatch(r"[a-z0-9_]+(?:[.-][a-z0-9_]+)*-[a-z0-9_]+-[a-z0-9_]+", target):
        raise ValueError(f"invalid Rust target {target!r}")
    if "windows" in target.split("-"):
        return f"halo-{target}.zip", "halo.exe"
    return f"halo-{target}.tar.gz", "halo"


def write_tar(path, files):
    with path.open("wb") as raw, gzip.GzipFile(filename="", fileobj=raw, mode="wb", mtime=0) as gz:
        with tarfile.open(fileobj=gz, mode="w") as archive:
            for name, mode, content in files:
                info = tarfile.TarInfo(name)
                info.mode, info.size = mode, len(content)
                archive.addfile(info, io.BytesIO(content))


def write_zip(path, files, *, append=False):
    with zipfile.ZipFile(path, "a" if append else "w") as archive:
        for name, mode, content in files:
            info = zipfile.ZipInfo(name)
            info.create_system = 3  # Unix permissions, including on Windows runners.
            info.external_attr = (stat.S_IFREG | mode) << 16
            archive.writestr(info, content, compress_type=zipfile.ZIP_DEFLATED)


def pack(target, binary, out):
    filename, program = names(target)
    data = binary.read_bytes()
    if not data:
        raise ValueError(f"empty binary {binary}")
    files = [(program, 0o755, data), ("README.md", 0o644, readme())]
    out.mkdir(parents=True, exist_ok=True)
    path = out / filename
    if path.is_symlink() or path.resolve() == binary.resolve():
        raise ValueError(f"invalid output path {path}")
    if path.suffix == ".zip":
        write_zip(path, files)
    else:
        write_tar(path, files)
    return path


def zip_members(path, archive, items):
    for item in items:
        attributes = item.external_attr >> 16
        if item.create_system != 3 or item.is_dir() or not stat.S_ISREG(attributes):
            raise ValueError(f"{path} requires regular files with Unix permissions")
        yield item.orig_filename, stat.S_IMODE(attributes), archive.read(item)


def members(path, compressed):
    if path.suffix == ".zip":
        with zipfile.ZipFile(io.BytesIO(compressed)) as archive:
            yield from zip_members(path, archive, archive.infolist())
    else:
        # Read the gzip trailer too. A tar reader alone stops at its end marker.
        with tarfile.open(fileobj=io.BytesIO(gzip.decompress(compressed)), mode="r:") as archive:
            for item in archive:
                if not item.isfile():
                    raise ValueError(f"{path} contains a non-file entry")
                yield item.name, item.mode, archive.extractfile(item).read()


def release_archives():
    matrix = json.loads((ROOT / "scripts/targets.json").read_text(encoding="utf-8"))
    filenames = set()
    for group, rows in matrix.items():
        if not rows:
            raise ValueError(f"empty target list for {group}")
        for row in rows:
            filename, _ = names(row["target"])
            if filename in filenames:
                raise ValueError(f"duplicate target for {filename}")
            filenames.add(filename)
    return filenames


def checked_members(path, entries, files):
    expected = {name: (mode, content) for name, mode, content in files}
    contents = {}
    for name, mode, data in entries:
        required_mode, required_data = expected.pop(name, (None, None))
        if mode != required_mode:
            raise ValueError(f"{path} has an unexpected member, duplicate or wrong mode for {name!r}")
        if not data or (required_data is not None and data != required_data):
            raise ValueError(f"{path} has invalid contents for {name}")
        contents[name] = data
    if expected:
        raise ValueError(f"{path} is missing {', '.join(expected)}")
    return contents


def collect(directory, complete):
    """Read the executable bytes directly from validated archives, without extracting them."""
    manual = readme()
    checksums = {}
    binaries = []
    for path in sorted(directory.iterdir(), key=lambda p: p.name):
        if path.is_symlink() or not path.is_file():
            raise ValueError(f"expected only regular release files, found {path}")
        if path.name in ("SHA256SUMS", BUNDLE, BUNDLE_HASH):
            continue
        match = re.fullmatch(r"halo-(.+)\.(?:zip|tar\.gz)", path.name)
        if not match:
            raise ValueError(f"unexpected asset {path}")
        filename, program = names(match[1])
        if filename != path.name:
            raise ValueError(f"unexpected asset {path}")
        compressed = path.read_bytes()
        expected = [(program, 0o755, None), ("README.md", 0o644, manual)]
        contents = checked_members(path, members(path, compressed), expected)
        destination = f"halo-universal/bin/halo-{match[1]}{Path(program).suffix}"
        binaries.append((destination, 0o755, contents[program]))
        checksums[filename] = hashlib.sha256(compressed).hexdigest()
    if not checksums:
        raise ValueError(f"no release archives in {directory}")
    if complete:
        required = release_archives()
        archives = set(checksums)
        if archives != required:
            raise ValueError(f"missing {sorted(required - archives)}, extra {sorted(archives - required)}")
    return checksums, manual, binaries


def bundle_files(manual, binaries):
    launcher = (ROOT / "halo.sh").read_text(encoding="utf-8")
    windows = (ROOT / "scripts/halo.cmd").read_text(encoding="utf-8").replace("\n", "\r\n")
    mac = (ROOT / "scripts/halo.command").read_text(encoding="utf-8")
    desktop = (ROOT / "scripts/halo.desktop").read_text(encoding="utf-8")
    if not launcher.startswith("#!") or not mac.startswith("#!") or not windows.strip():
        raise ValueError("invalid or empty launcher")
    return [
        ("halo-universal/halo", 0o755, launcher.encode("utf-8")),
        ("halo-universal/halo.cmd", 0o755, windows.encode("utf-8")),
        ("halo-universal/halo.command", 0o755, mac.encode("utf-8")),
        ("halo-universal/halo.desktop", 0o755, desktop.encode("utf-8")),
        ("halo-universal/README.md", 0o644, manual),
        *binaries,
    ]


def bundle(directory, complete=False):
    path = directory / BUNDLE
    standalone = (directory / BUNDLE_HASH).exists()
    if standalone or (directory / "SHA256SUMS").exists():
        # A finalized distribution must remain intact, including its checksums.
        if not path.exists():
            raise ValueError("bundle before creating checksums or use a fresh directory")
        verify(directory, complete, standalone)
        return path
    _, manual, binaries = collect(directory, complete)
    write_zip(path, bundle_files(manual, binaries))
    return path


def validate_release(directory, complete, require_bundle):
    checksums, manual, binaries = collect(directory, complete)
    path = directory / BUNDLE
    published = directory / BUNDLE_HASH
    if path.exists():
        compressed = path.read_bytes()
        checked_members(path, members(path, compressed), bundle_files(manual, binaries))
        checksums[path.name] = hashlib.sha256(compressed).hexdigest()
    elif require_bundle or published.exists():
        raise ValueError(f"missing {BUNDLE}")

    # Check both existing manifests before writing either one.
    full = directory / "SHA256SUMS"
    lines = {name: f"{digest}  {name}\n".encode("ascii") for name, digest in sorted(checksums.items())}
    manifests = {full: b"".join(lines.values()), published: lines.get(BUNDLE)}
    for manifest, content in manifests.items():
        if manifest.exists() and manifest.read_bytes() != content:
            raise ValueError(f"{manifest} does not match the release archives")
    return manual, binaries, manifests


def verify(directory, complete=False, standalone=False):
    _, _, manifests = validate_release(directory, complete, complete or standalone)
    output = directory / (BUNDLE_HASH if standalone else "SHA256SUMS")
    if not output.exists():
        output.write_bytes(manifests[output])
    return output


def portable(directory, launcher, output, complete=False):
    """Append the validated download tree to a Cosmopolitan executable."""
    manual, binaries, _ = validate_release(directory, complete, require_bundle=False)
    files = bundle_files(manual, binaries)
    prefix = launcher.read_bytes()
    if not prefix.startswith(b"MZqF"):
        raise ValueError(f"{launcher} is not a Cosmopolitan APE launcher")

    # APEs can already contain symbol tables and an empty .cosmo marker.
    # Leave their local headers and data in place, replacing only the ZIP index.
    image = io.BytesIO(prefix)
    start = len(prefix)
    resources = []
    if zipfile.is_zipfile(image):
        with zipfile.ZipFile(image) as archive:
            start = archive.start_dir
            for item in archive.infolist():
                if item.orig_filename.startswith("halo-universal/"):
                    raise ValueError(f"{launcher} already contains Halo resources")
                resources.append((item.orig_filename, item.header_offset, archive.read(item)))
    write_zip(image, files, append=True)
    if not image.getvalue().startswith(prefix[:start]):
        raise ValueError("launcher prefix changed while packaging")
    with zipfile.ZipFile(image) as archive:
        items = archive.infolist()
        saved = [(item.orig_filename, item.header_offset, archive.read(item))
                 for item in items[:len(resources)]]
        if saved != resources:
            raise ValueError("launcher resources changed while packaging")
        checked_members(output, zip_members(output, archive, items[len(resources):]), files)

    output.parent.mkdir(parents=True, exist_ok=True)
    with output.open("xb") as dest:
        dest.write(image.getvalue())
    output.chmod(0o755)
    return output


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    build = commands.add_parser("pack", help="produce one target archive")
    build.add_argument("target")
    build.add_argument("binary", type=Path)
    build.add_argument("--out", type=Path, default=Path("artifacts"))
    combine = commands.add_parser("bundle", help="combine native archives and launchers into one ZIP")
    single = commands.add_parser("portable", help="embed the native builds in one Cosmopolitan executable")
    check = commands.add_parser("verify", help="validate release archives and checksums")
    check.add_argument("--standalone", action="store_true", help=f"write only {BUNDLE_HASH} for publishing")
    for command in (combine, check, single):
        command.add_argument("directory", type=Path)
        command.add_argument("--complete", action="store_true", help="require exactly the CI target set")
    single.add_argument("launcher", type=Path)
    single.add_argument("output", type=Path)
    args = parser.parse_args()
    try:
        if args.command == "pack":
            print(pack(args.target, args.binary, args.out))
        elif args.command == "bundle":
            print(bundle(args.directory, complete=args.complete))
        elif args.command == "portable":
            print(portable(args.directory, args.launcher, args.output, complete=args.complete))
        else:
            print(verify(args.directory, complete=args.complete, standalone=args.standalone))
    except (ValueError, OSError, EOFError, tarfile.TarError, zipfile.BadZipFile, zlib.error) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
