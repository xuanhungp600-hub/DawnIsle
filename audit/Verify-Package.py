"""Verify all three archives, including PE imports, without launching the GUI."""
import argparse
import ast
import binascii
import hashlib
import json
import posixpath
import re
import struct
import tomllib
import zipfile
from collections import defaultdict
from pathlib import Path as P


def digest(data):
    return hashlib.sha256(data).hexdigest()


def check_png(b):
    assert b.startswith(b"\x89PNG\r\n\x1a\n")
    offset = 8
    blocks = []
    while offset < len(b):
        size, name = struct.unpack_from(">I4s", b, offset)
        end = offset + 8 + size
        assert name in (b"IHDR", b"IDAT", b"IEND", b"gAMA", b"sRGB", b"cHRM", b"pHYs")
        assert binascii.crc32(b[offset+4:end]) == struct.unpack_from(">I", b, end)[0]
        blocks.append(name)
        offset = end + 4
    assert offset == len(b) and blocks[0] == b"IHDR" and blocks[-1] == b"IEND"


def inspect(name, data, files, out):
    if name.endswith(".exe"):
        return
    if name.endswith(".png"):
        check_png(data)
        return
    text = data.decode("utf-8-sig")
    assert "\ufffd" not in text and "\0" not in text, name
    if name.endswith(".json"):
        json.loads(text)
    if name.endswith(".py"):
        ast.parse(text)
    if name.endswith(".ps1") and not data.isascii():
        assert data.startswith(b"\xef\xbb\xbf"), name
    if name.endswith(".html"):
        assert not re.search(r"<(?:script|form|iframe|object|embed)\b", text, re.I)
    if name.endswith(".md"):
        for link in re.findall(r"\]\(([^)]+)\)", text):
            if link.startswith(("https://", "#")):
                continue
            filename = link.split("#")[0].split("?")[0]
            target = posixpath.normpath(posixpath.join(posixpath.dirname(name), filename))
            if target.startswith("downloads/"):
                assert target.count("/") == 1 and (out / target[10:]).is_file(), target
            else:
                assert target in files, (name, target)


def contents(path, root):
    data = path.read_bytes()
    assert path.with_suffix(".zip.sha256").read_text("ascii") == f"{digest(data)}  {path.name}\n"
    files, folders, seen = {}, set(), set()
    with zipfile.ZipFile(path) as z:
        assert not z.comment and z.testzip() is None
        for e in z.infolist():
            raw = e.filename
            assert raw.startswith(root + "/") and ":" not in raw and "\\" not in raw
            name = raw[len(root) + 1:].rstrip("/")
            assert name.casefold() not in seen and name
            seen.add(name.casefold())
            assert all(x not in ("", ".", "..") and not x.endswith((".", " ")) for x in name.split("/"))
            assert not e.flag_bits & 1 and not e.comment and not e.extra
            assert ((e.external_attr >> 16) & 0xf000) != 0xa000 and not (e.external_attr & 0x400)
            if e.is_dir():
                assert not e.file_size
                folders.add(name)
            else:
                files[name] = z.read(e)
    manifest = {}
    for line in files["SHA256SUMS.txt"].decode().splitlines():
        h, name = line.split("  ", 1)
        assert name not in manifest
        manifest[name] = h
    assert manifest == {n: digest(b) for n, b in files.items() if n != "SHA256SUMS.txt"}
    for name, b in files.items():
        inspect(name, b, files, path.parent)
    print(path.name, digest(data), len(files), "files", len(folders), "explicit folders")
    return files, folders

def independent_pe(b):
    def u(f,p):return struct.unpack_from('<'+f,b,p)[0]
    p=u('I',60)
    assert b[p:p+4]==b'PE\0\0' and u('H',p+4)==0x8664
    op=p+24
    assert u('H',op)==0x20b and u('H',op+68)==2
    assert 0 < u('I',op+56) < 128*1024*1024
    mapped=bytearray(u('I',op+56))
    for n in range(u('H',p+6)):
        sc=op+u('H',p+20)+40*n
        va,length,offset=struct.unpack_from('<III',b,sc+12)
        assert va+length<=len(mapped) and offset+length<=len(b)
        mapped[va:va+length]=b[offset:offset+length]
    def string(p):return bytes(mapped[p:mapped.index(0,p)]).decode('ascii')
    names=defaultdict(list)
    sections=[]
    start,length=struct.unpack_from('<II',b,op+120)
    for off in range(start,start+length,20):
        row=struct.unpack_from('<5I',mapped,off)
        if not any(row):break
        dll=string(row[3]).lower()
        i=0
        while (v:=struct.unpack_from('<Q',mapped,row[4]+8*i)[0]):
            names[dll].append('#'+str(v&65535) if v>>63 else string(v+2))
            i+=1
        sections.append(dict(dll=dll,count=i))
    else:raise AssertionError("missing null descriptor")
    return dict(names),sections


def main():
    if not __debug__:
        raise RuntimeError("Do not use -O")
    assert P.cwd() == P(__file__).resolve().parents[1]
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--work", type=P, default=P(".work"))
    parser.add_argument("--out", type=P, default=P("dist/1.0"))
    args = parser.parse_args()
    out, work = args.out.absolute(), args.work.absolute()
    assert work == work.resolve() and out == out.resolve()
    source, dirs = contents(out / "DawnIsle_Source_1.0.zip", "DawnIsle_Source_1.0")
    assert not dirs
    names = P("audit/INPUTS.txt").read_text("utf8").splitlines()
    assert set(source) == set(names) | {"SHA256SUMS.txt"}
    for name in names:
        assert P(name).resolve() == P.cwd() / name and source[name] == P(name).read_bytes(), name
    app = tomllib.loads(source["Cargo.toml"].decode())["package"]
    assert (app["name"], app["version"]) == ("dawnisle", "1.0.0")
    packages = tomllib.loads(source["Cargo.lock"].decode())["package"]
    lock = {(p["name"], p["version"]): p.get("checksum") for p in packages}
    ledger = json.loads(source["Licenses/crates.json"])
    assert len(ledger) == 13
    for dep in ledger:
        name, version = dep["name"], dep["version"]
        assert lock[name, version] == dep["sha256"]
        assert any(n.startswith(f"Licenses/crates/{name}-{version}/") for n in source)
    shared = {n.removeprefix("audit/"): b for n, b in source.items()
              if n.startswith(("Licenses/", "audit/VM/")) or n == "docs/USAGE.md"}
    actions = {"一键启动.cmd": "", "安全退出.cmd": " --quit", "恢复任务栏.cmd": " --recover"}
    hashes = set()
    for role in ("Lite", "Full"):
        root = "DawnIsle_" + role
        files, dirs = contents(out / f"{root}_1.0_Win11_x64.zip", root)
        assert dirs == set("Config Data Cache Logs Temp Assets Backup".split())
        assert set(files) == (set(shared) | set(actions) |
                              {"docs/PE.json", "README.md", "DawnIsle.exe", "SHA256SUMS.txt"})
        assert all(files[n] == b for n, b in shared.items())
        assert role in files["README.md"].decode()
        for name, flag in actions.items():
            assert files[name].decode("ascii").split("\r\n") == [
                "@echo off", "setlocal DisableDelayedExpansion",
                'if not exist "%~dp0DawnIsle.exe" exit /b 2',
                'start "" /D "%~dp0." "%~dp0DawnIsle.exe"' + flag, "exit /b %errorlevel%", ""]
        exe = files["DawnIsle.exe"]
        hashes.add(digest(exe))
        assert exe == (work / "build/release" / role / "DawnIsle.exe").read_bytes()
        assert files["docs/PE.json"] == (work / f"PE-{role}.json").read_bytes()
        report = json.loads(files["docs/PE.json"])
        assert report["edition"] == role and report["version"] == app["version"]
        assert report["sha256"] == digest(exe) and not report["manualReview"]
        imports, descriptors = independent_pe(exe)
        assert imports == report["imports"] and descriptors == report["descriptors"]
        assert sum(map(len, imports.values())) == report["importCount"]
        assert report["sourceChecks"] == {n[4:]: digest(b) for n, b in source.items() if n.startswith("src/")}
        assert all(digest(source[n]) == h for n, h in report["inputs"].items())
        print(role, len(descriptors), "descriptors", len(imports), "DLLs / API sets",
              report["importCount"], "direct imports")
    assert len(hashes) == 2
    print("All archives checked against local inputs.")


if __name__ == "__main__":
    main()
