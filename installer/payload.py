# SPDX-FileCopyrightText: 2026 keepvaibin
# SPDX-License-Identifier: GPL-3.0-only
"""The game target in LumaLink's Setup payload, and the check that the payload holds none of the game.

    python installer/payload.py stage-target <sdk .zip or folder> <payload folder>
    python installer/payload.py check <payload folder>
    python installer/payload.py starts <Windows program>...

stage-target puts a target SDK (installer/export-target-sdk.py) in the payload as targets/<id>/, where LumaLink finds
the targets that come with it (crates/lumalink-core/src/targets.rs, bundled_folder). The SDK must be of the Nebula
tree LumaLink is built from (nebula/, at nebula.commit): its release, store version and LUMA_API. check refuses a payload with no
target, or with any part of the game in it: a program or game module of Nebula's, a shader, game files, a packaged
game. LumaLink ships the target SDK and never the game.

starts refuses a Windows program that a new PC cannot start: one that needs a DLL which Windows 10 does not bring, such
as the Visual C++ runtime. Windows ends such a program before its first line, so it cannot say anything itself. check
does the same with every program in the payload, and refuses one of ours without its file details (company, product,
version, description, file name), a program of ours with no manifest that runs it as the user who started it, or one
that names a folder of the machine that built it.
"""

import json
import os
import re
import shutil
import sys
import tempfile
import zipfile
from pathlib import Path

# The game's programs and game module, by name (crates/lumalink-core/src/targets.rs, is_game_file).
GAME_STEMS = {"nebula", "nebulad11", "nebulavk", "smg_game", "smg_game_plain", "libsmg_game", "libsmg_game_plain",
              "nebula-import", "nebula_import", "libnebula_import"}
PROGRAM_ENDINGS = {"", "exe", "dll", "so", "dylib", "pdb"}
GAME_SUFFIXES = (".pak", ".cso", ".dxil", ".spv", ".metallib", ".apk", ".ipa", ".appimage")
FIELDS = {"id": str, "name": str, "nebula": str, "min_nebula": str, "store_version": int, "luma_api": int}
# Schema 2 (crates/lumalink-core/src/targets.rs, SCHEMA): what export-target-sdk.py writes now.
FIELDS_2 = {"schema": int, "id": str, "display_name": str, "nebula_range": str, "min_nebula": str, "bundled_nebula": str,
            "store_schema": dict, "lumacore_api": str, "lumakit_version": (str, type(None)), "sdk_dir": str,
            "names_dir": str, "capabilities_file": (str, type(None))}


# The DLLs of a new Windows 10's system folder that LumaLink's programs may need (lower case), beside its API sets: with
# the Universal C Runtime (api-ms-win-crt-*, ucrtbase), without the Visual C++ runtime (vcruntime140, msvcp140).
WINDOWS_DLLS = frozenset("""
advapi32.dll bcrypt.dll bcryptprimitives.dll cfgmgr32.dll combase.dll comctl32.dll comdlg32.dll crypt32.dll dbghelp.dll
dwmapi.dll dxgi.dll gdi32.dll imm32.dll iphlpapi.dll kernel32.dll ncrypt.dll ntdll.dll ole32.dll oleacc.dll oleaut32.dll
opengl32.dll powrprof.dll propsys.dll psapi.dll rpcrt4.dll secur32.dll setupapi.dll shcore.dll shell32.dll shlwapi.dll
ucrtbase.dll uiautomationcore.dll user32.dll userenv.dll uxtheme.dll version.dll winhttp.dll winmm.dll ws2_32.dll
""".split())


def fail(why):
    sys.exit(f"payload.py: {why}")


def is_game_file(path: Path) -> bool:
    """The game's programs and game module by name, as a program or library (smg_game.luma-self.json is the
    self-description's), its shaders, game files and packaged game."""
    name = path.name.lower()
    stem, _, rest = name.partition(".")
    program = rest in PROGRAM_ENDINGS or rest.startswith("so.")
    return (stem in GAME_STEMS and program) or name.endswith(GAME_SUFFIXES)


def game_files_in(folder: Path) -> list:
    return sorted(p for p in folder.rglob("*") if p.is_file() and is_game_file(p))


def read_manifest(folder: Path) -> dict:
    """The target's id, name, release, store_version, luma_api and names_dir, from either form of target.json, as
    targets.rs reads them. release is the Nebula release the SDK was made from: bundled_nebula, which the first form
    lacks (there it is min_nebula). min_nebula is the first release of the target, 2.0.0 for every 2.0.x."""
    try:
        manifest = json.loads((folder / "target.json").read_text(encoding="utf-8"))
    except (OSError, ValueError) as e:
        fail(f"{folder / 'target.json'} does not read: {e}")
    if not isinstance(manifest, dict):
        fail(f"{folder / 'target.json'} is not a target's")
    fields = FIELDS_2 if "schema" in manifest else FIELDS
    if set(manifest) != set(fields) or any(not isinstance(manifest[k], t) or isinstance(manifest[k], bool) for k, t in fields.items()):
        fail(f"{folder / 'target.json'} is not a target's: it holds {sorted(manifest)}")
    if fields is FIELDS:
        return dict(manifest, release=manifest["min_nebula"], names_dir="luma")
    if manifest["schema"] != 2:
        fail(f"{folder / 'target.json'} is schema {manifest['schema']}; this LumaLink reads 2")
    api = manifest["lumacore_api"].split(".")
    store = manifest["store_schema"]
    if len(api) != 2 or not all(x.isdigit() for x in api) or not isinstance(store.get("major"), int):
        fail(f"{folder / 'target.json'} is not a target's: lumacore_api {manifest['lumacore_api']!r}, store_schema {store}")
    names = Path(manifest["names_dir"])
    if names.is_absolute() or ".." in names.parts:
        fail(f"{folder / 'target.json'} names a folder outside it: {manifest['names_dir']}")
    return {"id": manifest["id"], "name": manifest["display_name"], "release": manifest["bundled_nebula"],
            "store_version": store["major"], "luma_api": int(api[0]), "names_dir": manifest["names_dir"]}


NEBULA = Path(__file__).resolve().parent.parent / "nebula"


def of_the_tree(manifest: dict, nebula: Path):
    """The SDK against the Nebula tree LumaLink is built from: the same release, store version and LUMA_API."""
    def found(file, pattern):
        hit = re.search(pattern, (nebula / file).read_text(encoding="utf-8"), re.M)
        if not hit:
            fail(f"{nebula / file} does not say it")
        return hit.group(1)
    tree = {
        "release": found("CMakeLists.txt", r"project\(Nebula VERSION (\d+\.\d+\.\d+)"),
        "store_version": int(found("runtime/include/galaxy/store_version.inc", r"^\s*(\d+)u?\s*$")),
        "luma_api": int(found("native/include/luma.h", r"#define LUMA_API (\d+)u")),
    }
    for key, value in tree.items():
        if manifest[key] != value:
            fail(f"the SDK's {key} is {manifest[key]}, and the Nebula tree's is {value}: export the SDK of that release")


def stage_target(sdk: Path, payload: Path):
    with tempfile.TemporaryDirectory() as work:
        if sdk.is_file():
            unpacked = Path(work) / "sdk"
            with zipfile.ZipFile(sdk) as z:
                for entry in z.infolist():
                    # Every entry stays inside the folder it unpacks into.
                    parts = Path(entry.filename).parts
                    if entry.filename.startswith(("/", "\\")) or ".." in parts or (parts and ":" in parts[0]):
                        fail(f"{sdk} names a place outside it: {entry.filename}")
                z.extractall(unpacked)
            inner = [p for p in unpacked.iterdir()]
            sdk = inner[0] if len(inner) == 1 and inner[0].is_dir() and not (unpacked / "target.json").is_file() else unpacked
        manifest = read_manifest(sdk)
        of_the_tree(manifest, NEBULA)
        names = sdk / manifest["names_dir"]
        if not (names / "sdk" / "luma.h").is_file() or not any(names.rglob("*.rows")):
            fail(f"{sdk} has no self-description: {manifest['names_dir']}/ with its function rows and "
                 f"{manifest['names_dir']}/sdk/luma.h")
        place = payload / "targets" / manifest["id"]
        if place.exists():
            shutil.rmtree(place)
        shutil.copytree(sdk, place, symlinks=True)
        print(f"{manifest['name']} ({manifest['id']}, store {manifest['store_version']}, LUMA_API {manifest['luma_api']}): {place}")


def target_file(relative: Path) -> bool:
    """A file a target's self-description folder may hold (targets.rs, is_target_file): rows, JSON descriptions,
    bundled mods, and the SDK headers under sdk/."""
    return relative.parts[:1] == ("sdk",) or relative.name.lower().endswith((".rows", ".json", ".luma"))


def starts(programs: list):
    """Refuses a program that needs a DLL neither Windows 10 brings nor stands beside it. The Nebula tree's own reader of
    a program's imports, load-time and delay-loaded, does the reading."""
    sys.path.insert(0, str(NEBULA / "tools"))
    from check_win7_imports import read_imports
    missing = []
    for program in programs:
        needs = sorted({dll.lower() for dll, _, _ in read_imports(program.read_bytes())})
        if not needs:
            fail(f"{program} names no DLL at all: it was not read")
        lacks = [d for d in needs if d not in WINDOWS_DLLS and not d.startswith("api-ms-win-") and not (program.parent / d).is_file()]
        if lacks:
            missing.append(f"{program.name} needs {', '.join(lacks)}")
    if missing:
        fail("a new Windows 10 PC cannot start it: " + "; ".join(missing))
    print(f"{len(programs)} Windows programs start on a new Windows 10: " + ", ".join(p.name for p in programs))


DETAILS = ("CompanyName", "FileDescription", "FileVersion", "OriginalFilename", "ProductName", "ProductVersion")
AS_INVOKER = re.compile(rb"<requestedExecutionLevel\s[^>]*level\s*=\s*[\"']asInvoker[\"']")
# A drive and a folder, up to a source's name. "://" is an address ("https://docs.rs"), never one, and a program's texts lie
# end to end: behind one that is only a folder ("C:\Windows") can follow a source as build-setup.ps1 names it (cargo\...).
BUILT_AT = re.compile(rb"[A-Za-z]:(?:\\|/(?!/))(?:(?!(?<![\\/.])(?:cargo|rustup|nebula|lumalink)[\\/])[\x20-\x7e]){1,240}?"
                      rb"\.(?:cpp|cxx|cc|c|h|hpp|inc|rs|asm|pdb)(?![A-Za-z0-9])")


def built_here():
    """This machine's own folders a build could leave in a program: the user's, cargo's, rustup's, the target's and this tree."""
    named = [os.environ.get(n) for n in ("USERPROFILE", "HOME", "CARGO_HOME", "RUSTUP_HOME", "CARGO_TARGET_DIR")]
    folders = {str(Path(f)) for f in named if f} | {str(Path.home()), str(Path(__file__).resolve().parent.parent)}
    return sorted({f.lower().replace("/", "\\").rstrip("\\").encode() for f in folders if len(Path(f).parts) > 1})


def described(programs: list):
    """Refuses a program of ours (LLVM's, under toolchain/, are its own) that says too little or too much about itself."""
    for program in programs:
        data = program.read_bytes()
        lacks = [d for d in DETAILS if d.encode("utf-16-le") + b"\0\0" not in data]
        if lacks:
            fail(f"{program.name}: its file details lack {', '.join(lacks)}")
        if program.suffix.lower() == ".exe" and not AS_INVOKER.search(data):
            fail(f"{program.name}: no manifest that runs it as the user who started it (asInvoker)")
        built = BUILT_AT.search(data)
        if built:
            fail(f"{program.name} names a folder of the machine that built it: {built.group().decode('ascii')}")
        plain = data.lower().replace(b"/", b"\\")
        for folder in built_here():
            if folder + b"\\" in plain:
                fail(f"{program.name} names a folder of the machine that built it: {folder.decode()}")


def check(payload: Path):
    targets = sorted(p for p in (payload / "targets").glob("*/target.json")) if (payload / "targets").is_dir() else []
    if not targets:
        fail(f"{payload} has no target: give the target SDK (installer/export-target-sdk.py)")
    for t in targets:
        manifest = read_manifest(t.parent)
        if manifest["id"] != t.parent.name:
            fail(f"{t} names {manifest['id']}, in a folder named {t.parent.name}")
        names = t.parent / manifest["names_dir"]
        stray = sorted(p.relative_to(names) for p in names.rglob("*") if p.is_file() and not target_file(p.relative_to(names)))
        if stray:
            fail(f"{names} holds {len(stray)} files that are no part of a target, such as {stray[0]}: "
                 "export the SDK again (installer/export-target-sdk.py keeps the rows and descriptions only)")
    game = game_files_in(payload)
    if game:
        fail("the payload holds the game: " + ", ".join(str(p.relative_to(payload)) for p in game))
    links = [p for p in payload.rglob("*") if p.is_symlink()]
    if links:
        fail(f"the payload holds a link: {links[0].relative_to(payload)}")
    programs = sorted(p for p in payload.rglob("*") if p.suffix.lower() in (".exe", ".dll"))
    if programs:
        starts(programs)
        described([p for p in programs if p.relative_to(payload).parts[0] != "toolchain"])
    files = sum(1 for p in payload.rglob("*") if p.is_file())
    print(f"payload: {files} files, targets {', '.join(t.parent.name for t in targets)}, none of the game")


def main():
    if len(sys.argv) == 4 and sys.argv[1] == "stage-target":
        stage_target(Path(sys.argv[2]).resolve(), Path(sys.argv[3]).resolve())
    elif len(sys.argv) == 3 and sys.argv[1] == "check":
        check(Path(sys.argv[2]).resolve())
    elif len(sys.argv) >= 3 and sys.argv[1] == "starts":
        programs = [Path(p).resolve() for p in sys.argv[2:]]
        starts(programs)
        described(programs)
    else:
        sys.exit(__doc__.split("\n\n")[1])


if __name__ == "__main__":
    main()
