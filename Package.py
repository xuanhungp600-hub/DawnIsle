"""Build DawnIsle 1.0 archives from reviewed files in a clean source tree."""
import argparse
import hashlib
import io
import json
import subprocess
import sys
import tomllib
import zipfile
from pathlib import Path, PurePosixPath

ROOT = Path(__file__).resolve().parent
DATA_DIRS = ("Assets", "Backup", "Cache", "Config", "Data", "Logs", "Temp")
EDITIONS = {"Lite": "简洁版", "Full": "完整版"}
ACTIONS = {"一键启动": "", "安全退出": " --quit", "恢复任务栏": " --recover"}


def digest(data):
    return hashlib.sha256(data).hexdigest()


def plain(path):
    path = path.absolute()
    assert path.resolve() == path and not path.is_symlink() and not path.is_junction(), path
    if path.is_file():
        assert path.stat().st_nlink == 1, path
    return path


def read(root, name):
    parts = name.split("/")
    assert all(p not in ("", ".", "..") and not p.endswith((" ", ".")) for p in parts)
    assert ":" not in name and "\\" not in name and not PurePosixPath(name).is_absolute()
    return plain(root / name).read_bytes()


def sources():
    names = read(ROOT, "audit/INPUTS.txt").decode("utf8").splitlines()
    assert names == sorted(set(names))
    assert len(set(n.casefold() for n in names)) == len(names)
    files = {name: read(ROOT, name) for name in names}
    assert all(n in files for n in ["audit/INPUTS.txt", "README.md", "Licenses/NOTICE.md",
                                     "Licenses/MacDock-MIT.txt", "Cargo.lock", "src/main.rs"])
    assert not any(n.endswith((".exe", ".zip", ".pdb", ".dll", ".log")) for n in names)
    assert not any(n.startswith((".git/", ".work/", "dist/", "downloads/")) for n in names)
    assert tomllib.loads(files["Cargo.toml"].decode())["package"]["version"] == "1.0.0"
    return files


def launcher(arg):
    return (
        '@echo off\r\n'
        'setlocal DisableDelayedExpansion\r\n'
        'if not exist "%~dp0DawnIsle.exe" exit /b 2\r\n'
        'start "" /D "%~dp0." "%~dp0DawnIsle.exe"' + arg + '\r\n'
        'exit /b %errorlevel%\r\n'
    ).encode("ascii")


def runtime(src, work, edition):
    subprocess.run([sys.executable, "-I", "-B", "-X", "utf8", "audit/Check-Release.py",
                    edition, "--work", str(work)], check=True)
    exe = read(work, f"build/release/{edition}/DawnIsle.exe")
    report = read(work, f"PE-{edition}.json")
    pe = json.loads(report)
    assert pe["edition"] == edition and pe["sha256"] == digest(exe) and not pe["manualReview"]
    assert pe["sourceChecks"] == {
        n[4:]: digest(b) for n, b in src.items() if n.startswith("src/")
    }
    assert all(digest(src[n]) == value for n, value in pe["inputs"].items())
    files = {"DawnIsle.exe": exe, "docs/PE.json": report}
    for name, data in src.items():
        if name.startswith("Licenses/") or name == "docs/USAGE.md":
            files[name] = data
        elif name.startswith("audit/VM/"):
            files[name.removeprefix("audit/")] = data
    for name, arg in ACTIONS.items():
        files[name + ".cmd"] = launcher(arg)
    files["README.md"] = (
        f"# DawnIsle · 晨屿 version 1.0\n\n"
        f"**{edition} {EDITIONS[edition]} · Windows 11 x64**\n\n"
        "请完整解压至新的本地可写文件夹。双击 **一键启动.cmd** 或 **DawnIsle.exe**。\n"
        "点右上角双开关进入控制中心，选择 **退出并恢复任务栏**。也可以双击 **安全退出.cmd** 并确认。\n"
        "若曾临时隐藏主任务栏且程序异常结束，在原文件夹双击 **恢复任务栏.cmd**。\n\n"
        "[操作说明](docs/USAGE.md) · [虚拟机验收](VM/现场验收.md) · "
        "[许可与第三方声明](Licenses/NOTICE.md) · [文件校验表](SHA256SUMS.txt)\n"
    ).encode("utf8")
    return files


def archive(folder, files, dirs=()):
    files = dict(files)
    files["SHA256SUMS.txt"] = "".join(
        f"{digest(data)}  {name}\n" for name, data in sorted(files.items())
    ).encode("utf8")
    output = io.BytesIO()
    with zipfile.ZipFile(output, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for name, data in [(d + "/", b"") for d in dirs] + sorted(files.items()):
            for enc in ("utf8", "utf-16le"):
                assert str(ROOT).lower().encode(enc) not in data.lower(), name
            # Constant metadata. No local timestamps, owners, comments or extra fields.
            item = zipfile.ZipInfo(f"{folder}/{name}", (1980, 1, 1, 0, 0, 0))
            item.create_system = 0
            item.external_attr = 0x10 if name.endswith("/") else 0x20
            z.writestr(item, data, compress_type=zipfile.ZIP_DEFLATED, compresslevel=9)
    with zipfile.ZipFile(output) as check:
        assert check.testzip() is None
        assert all(check.read(f"{folder}/{n}") == b for n, b in files.items())
    return output.getvalue()


def main():
    if not __debug__:
        raise RuntimeError("Do not use -O")
    assert ROOT == Path.cwd()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work", type=Path, default=Path(".work"))
    parser.add_argument("--out", type=Path, default=Path("dist/1.0"))
    options = parser.parse_args()
    work = plain(options.work)
    out = plain(options.out)
    if out.exists() and any(out.iterdir()):
        raise SystemExit("Refusing to overwrite a non-empty output directory")
    src = sources()
    bundles = {"DawnIsle_Source_1.0.zip": archive("DawnIsle_Source_1.0", src)}
    for edition in EDITIONS:
        files = runtime(src, work, edition)
        bundles[f"DawnIsle_{edition}_1.0_Win11_x64.zip"] = archive(
            "DawnIsle_" + edition, files, DATA_DIRS
        )
    out.mkdir(parents=True, exist_ok=True)
    for name, data in bundles.items():
        line = f"{digest(data)}  {name}\n"
        for file, payload in [(name, data), (name + ".sha256", line.encode("ascii"))]:
            with plain(out / file).open("xb") as stream:
                stream.write(payload)
            assert read(out, file) == payload
        print(line.strip(), len(data), "bytes")


if __name__ == "__main__":
    main()
