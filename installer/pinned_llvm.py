#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 keepvaibin
# SPDX-License-Identifier: GPL-3.0-only
"""The pinned LLVM's clang and lld for the Setups GitHub builds (.github/workflows/release.yml).

    pinned_llvm.py get FOLDER        clang, lld and clang's own headers in FOLDER, each file as pinned
    pinned_llvm.py digest ARCHIVE    the line for KEPT below of one of LLVM's release archives

LumaLink installs this compiler, so every build has to take the same one. The version is lumalink-core's build::LLVM. A FOLDER
that is there already (GitHub's cache) is held against KEPT, one digest over every file's path and SHA-256, and thrown away when a
file is another, missing or new. Otherwise LLVM's release archive is fetched, held against ARCHIVES, its SHA-256 as LLVM's release
page gives it, and only the files the Setup and the test kit use are unpacked: some 100 to 400 MB of 5 GB and more.

A new LLVM: its version in build.rs, the five archives' SHA-256 here, and `digest` on each of them. For the Intel Mac LLVM has no
archive; .github/actions/llvm-source builds that one.
"""
import hashlib
import os
import pathlib
import platform
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile

RELEASES = "https://github.com/llvm/llvm-project/releases/download/llvmorg-%s/"
# (version, system): (the archive's name, its SHA-256)
ARCHIVES = {
    ("22.1.6", "windows-x64"): ("clang+llvm-22.1.6-x86_64-pc-windows-msvc.tar.xz", "657343edf361ca463bd642e39c74b251c6338b96cdbd55ff277555298b027696"),
    ("22.1.6", "windows-arm64"): ("clang+llvm-22.1.6-aarch64-pc-windows-msvc.tar.xz", "841278d0f7e091653af22cea7643fbeba587f702edf19247713180036c5b4cdb"),
    ("22.1.6", "linux-x64"): ("LLVM-22.1.6-Linux-X64.tar.xz", "c5ac8ef89ca39d30cb32e9b83772f995dd891c685ebc188d593c943a64d5f8b5"),
    ("22.1.6", "linux-arm64"): ("LLVM-22.1.6-Linux-ARM64.tar.xz", "b67817634e8e1c2632dfc056af14d61b94f8e6502f4e557560eea227aa22ce37"),
    ("22.1.6", "macos-arm64"): ("LLVM-22.1.6-macOS-ARM64.tar.xz", "8059d9d9eeb059c30d812b4a37291888f8dcba04d2b5ace61fd12d2904eaa0e9"),
}
# (version, system): the digest of what is kept of it
KEPT = {
    ("22.1.6", "windows-x64"): "ed211e2fc28014056bdddc676e84f3c8d8c3b6c9a8b2b01c26de14db55281756",
    ("22.1.6", "windows-arm64"): "c2955b83659541bdee75d9a595084a97a5dabcd2f61a254c4c9b538cc1a5f7e7",
    ("22.1.6", "linux-x64"): "6d74eb57bf4a9c40062fe9224200061e4ca9db046c8e1130e6bd96501bcaec85",
    ("22.1.6", "linux-arm64"): "1dacdee098b85613f2253bdcb1f2e244c8a8c7202dee4ee7840c47bf1780cc4c",
    ("22.1.6", "macos-arm64"): "0610880db405884306885a4a3e193a6a0abef31b1f5767756f50038ccfb9c194",
}
PROGRAMS = ("clang", "clang++", "clang-%s", "lld", "ld.lld", "ld64.lld", "lld-link")


class Wrong(Exception):
    pass


def kept(path, version):
    """Whether a file of the archive (its path under the top folder) is one the Setup or the test kit uses."""
    major = version.partition(".")[0]
    programs = {"bin/" + (p % major if "%" in p else p) for p in PROGRAMS}
    return path in programs or path in {p + ".exe" for p in programs} or path.startswith("lib/clang/%s/include/" % major)


def digest_of(lines):
    return hashlib.sha256("".join(line + "\n" for line in sorted(lines)).encode()).hexdigest()


def file_sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as data:
        while block := data.read(1 << 20):
            digest.update(block)
    return digest.hexdigest()


def folder_digest(folder):
    lines = []
    for base, folders, files in os.walk(folder):
        for name in files + [f for f in folders if os.path.islink(os.path.join(base, f))]:
            path = os.path.join(base, name)
            at = os.path.relpath(path, folder).replace(os.sep, "/")
            lines.append("link %s %s" % (at, os.readlink(path)) if os.path.islink(path) else "%s %s" % (file_sha256(path), at))
    return digest_of(lines)


def unpack(archive, folder, version):
    """The kept files of the archive, into `folder` (None: only read), and their digest."""
    lines = []
    with tarfile.open(archive, "r|xz") as packed:
        for entry in packed:
            path = entry.name.partition("/")[2]
            if entry.isdir() or not kept(path, version) or ".." in path.split("/"):
                continue
            out = pathlib.Path(folder, path) if folder else None
            if out:
                out.parent.mkdir(parents=True, exist_ok=True)
            if entry.issym():
                lines.append("link %s %s" % (path, entry.linkname))
                if out:
                    os.symlink(entry.linkname, out)
            elif entry.isfile():
                digest = hashlib.sha256()
                with packed.extractfile(entry) as data, open(out or os.devnull, "wb") as to:
                    while block := data.read(1 << 20):
                        digest.update(block)
                        to.write(block)
                if out:
                    os.chmod(out, 0o755 if entry.mode & 0o100 else 0o644)
                lines.append("%s %s" % (digest.hexdigest(), path))
            else:
                raise Wrong("%s: %s is neither a file nor a symbolic link" % (archive, entry.name))
    return digest_of(lines)


def version_and_system():
    source = (pathlib.Path(__file__).resolve().parents[1] / "crates/lumalink-core/src/build.rs").read_text(encoding="utf-8")
    version = re.search(r'^pub const LLVM: &str = "([0-9.]+)";', source, re.M).group(1)
    # The runner's own processor: a Python made for another one may run beside it (Windows on ARM).
    machine = (os.environ.get("RUNNER_ARCH") or platform.machine()).lower()
    system = {"Windows": "windows", "Linux": "linux", "Darwin": "macos"}[platform.system()]
    at = version, "%s-%s" % (system, "arm64" if machine in ("arm64", "aarch64") else "x64")
    if at not in KEPT or at not in ARCHIVES:
        raise Wrong("LLVM %s for %s is not pinned in installer/pinned_llvm.py" % at)
    return at


def get(folder):
    at = version_and_system()
    folder = pathlib.Path(folder)
    if folder.is_dir():
        if folder_digest(folder) == KEPT[at]:
            print("LLVM %s for %s: kept from an earlier run, every file as pinned" % at)
            return
        print("LLVM %s for %s: the kept folder is not the pinned one: fetched again" % at)
        shutil.rmtree(folder)
    name, pin = ARCHIVES[at]
    folder.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=folder.parent, prefix=".llvm-") as work:
        archive = os.path.join(work, "llvm.tar.xz")
        subprocess.run(["curl", "-fsSL", "--retry", "3", "-o", archive, RELEASES % at[0] + name], check=True)
        found = file_sha256(archive)
        if found != pin:
            raise Wrong("%s is not the pinned archive: SHA-256 %s, not %s" % (name, found, pin))
        unpacked = os.path.join(work, "llvm")
        found = unpack(archive, unpacked, at[0])
        if found != KEPT[at]:
            raise Wrong("%s unpacked to files of digest %s, not the pinned %s" % (name, found, KEPT[at]))
        os.rename(unpacked, folder)
    print("LLVM %s for %s: fetched, the archive and every kept file as pinned" % at)


def main(args):
    if len(args) != 2 or args[0] not in ("get", "digest"):
        sys.exit(__doc__.split("\n\n")[1])
    try:
        if args[0] == "get":
            get(args[1])
            return
        for (version, system), (name, _) in ARCHIVES.items():
            if name == os.path.basename(args[1]):
                print('    ("%s", "%s"): "%s",' % (version, system, unpack(args[1], None, version)))
                return
        raise Wrong("%s is none of ARCHIVES" % os.path.basename(args[1]))
    except (Wrong, OSError, subprocess.CalledProcessError, tarfile.TarError) as wrong:
        sys.exit("pinned_llvm.py: %s" % wrong)


if __name__ == "__main__":
    main(sys.argv[1:])
