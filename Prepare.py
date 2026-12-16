"""Extract only SHA-256-pinned GNU components. No network, installers or rustup."""
import argparse,hashlib,json,shutil,tarfile,urllib.request
from pathlib import Path,PurePosixPath
if not __debug__:raise RuntimeError("Run without -O")
root=Path.cwd()
assert Path(__file__).resolve().parent==root==root.resolve()
parser=argparse.ArgumentParser(description=__doc__)
parser.add_argument('--fetch',action='store_true',help='Download any missing pinned Rust components from the official server.')
parser.add_argument('--work',type=Path,default=root/'.work',help='Private work directory')
args=parser.parse_args()
work=args.work.absolute()
assert work.resolve()==work and not work.is_junction() and not work.is_symlink()
work.mkdir(exist_ok=True)
dest=work/'rust-gnu'
specs=json.loads(Path('Licenses/Toolchain.json').read_text(encoding='utf8'))
archives=[]
for spec in specs.values():
    name=spec['url'].split('/')[-1]
    p=work/'gnu-fetch'/name
    assert p.resolve()==p and spec['url'].startswith('https://static.rust-lang.org/dist/')
    if args.fetch and not p.exists():
        print('Fetching',name,flush=True)
        with urllib.request.urlopen(spec['url'],timeout=120) as r:
            data=r.read(175*1024*1024)
        if hashlib.sha256(data).hexdigest()!=spec['sha256']:raise ValueError('SHA-256 mismatch: '+name)
        p.parent.mkdir(exist_ok=True)
        with p.open('xb') as target:target.write(data)
    assert p.is_file() and p.resolve()==p and hashlib.sha256(p.read_bytes()).hexdigest()==spec['sha256'],name
    archives.append(p)
if dest.exists():raise SystemExit('Toolchain directory already exists. Use a clean source copy.')
dest.mkdir()
for p in archives:
    print('Unpacking',p.name,flush=True)
    with tarfile.open(p,'r|xz') as tar:
        for entry in tar:
            if entry.isdir():continue
            assert entry.isfile() and ':' not in entry.name and '\\' not in entry.name
            items=PurePosixPath(entry.name).parts
            if len(items)<4 or items[2] not in ('bin','lib','libexec','share','etc'):continue
            assert '..' not in items
            file=dest.joinpath(*items[2:])
            assert file.resolve()==file and file.is_relative_to(dest)
            file.parent.mkdir(parents=True,exist_ok=True)
            with tar.extractfile(entry) as source:
                if file.exists():
                    assert file.read_bytes()==source.read()
                else:
                    with file.open('xb') as target:shutil.copyfileobj(source,target)
print('Ready',dest)
