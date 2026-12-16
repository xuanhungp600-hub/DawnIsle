"""Static checks only. Does not start or load the desktop executable."""
from pathlib import Path
from struct import unpack_from
import argparse, hashlib, json, re, tomllib

def pe(b,edition,version):
    def u16(i):return unpack_from('<H',b,i)[0]
    def u32(i):return unpack_from('<I',b,i)[0]
    assert b[:2]==b'MZ'
    n=u32(60)
    assert b[n:n+4]==b'PE\0\0' and u16(n+4)==0x8664
    opt=n+24
    assert u16(opt)==0x20b and u16(opt+68)==2 and u32(opt+16)!=0
    sec=opt+u16(n+20)
    sections=[]
    for i in range(u16(n+6)):
        p=sec+40*i
        sections.append((u32(p+12),u32(p+16),u32(p+20)))
    def pos(rva):
        for start,size,offset in sections:
            if start<=rva<start+size:return offset+rva-start
        raise ValueError(rva)
    def string(rva):
        p=pos(rva)
        return b[p:b.index(b'\0',p)].decode('ascii')
    assert u32(n+8)==0, 'Unexpected COFF timestamp'
    assert not u32(opt+112+4*8), 'Signed binary requires a separate review'
    assert not u32(opt+112+6*8), 'Debug directory present'
    dlls={}
    descriptors=[]
    off=pos(u32(opt+120))
    assert u32(opt+112+13*8)==0,'review delay imports'
    while u32(off+12):
        dll=string(u32(off+12)).lower()
        ptr=pos(u32(off) or u32(off+16))
        names=[]
        while True:
            thunk=unpack_from('<Q',b,ptr)[0]
            if not thunk:break
            names.append('#'+str(thunk&65535) if thunk>>63 else string(thunk+2))
            ptr+=8
        # GNU may use multiple import descriptors for a single DLL.
        descriptors.append(dict(dll=dll,count=len(names)))
        dlls.setdefault(dll,[]).extend(names)
        off+=20
    print('PE32+ AMD64 GUI', sorted(dlls),flush=True)
    assert {'user32.dll','gdi32.dll'}.issubset(dlls)
    import os
    system=Path(os.environ['SystemRoot'])/'System32'
    unexpected=[d for d in dlls if not d.startswith(('api-ms-win-','ext-ms-')) and not (system/d).is_file()]
    assert not unexpected,unexpected
    banned=re.compile(r'^(?:Reg(?:Set|Create|Delete)|WinHttp|InternetOpen|WSAStartup|CreateService|SetWindowsHookEx|URLDownloadToFile|ShellExecute|SetEnvironmentVariable|SystemParametersInfo)')
    review=[f for values in dlls.values() for f in values if banned.match(f)]
    root=pos(u32(opt+128))
    def node(offset):
        at=root+offset
        return {u32(i):u32(i+4) for i in range(at+16,at+16+8*(u16(at+12)+u16(at+14)),8)}
    entries=node(0)
    sizes={}
    for k in [3,14,16]:
        lang=node(node(entries[k]&0x7fffffff)[1]&0x7fffffff)[0x804]
        hdr=root+lang
        ptr=pos(u32(hdr))
        size=u32(hdr+4)
        blob=b[ptr:ptr+size]
        assert size==len(blob)>0
        if k==3:assert blob[:4]==b'\x28\0\0\0'
        if k==14:assert blob[:6]==b'\0\0\1\0\1\0'
        if k==16:
            utf=lambda value: (value+'\0').encode('utf-16le')
            for label in ['DawnIsle · 晨屿','DawnIsle.exe',version,
                          'DawnIsle Lite · 晨屿简洁版' if edition=='Lite' else 'DawnIsle Full · 晨屿完整版']:
                assert utf(label) in blob,label
            fixed=blob.index(b'\xbd\x04\xef\xfe')
            major,minor,patch=map(int,version.split('.'))
            assert unpack_from('<4I',blob,fixed+8)==((major<<16)|minor,patch<<16)*2
        sizes[k]=size
    total=sum(map(len,dlls.values()))
    assert total==sum(i['count'] for i in descriptors)
    return dict(descriptors=descriptors,importCount=total,architecture='AMD64',subsystem='Windows GUI',resources=sizes,imports=dlls,manualReview=review)
def main():
    if not __debug__:raise RuntimeError('Run without -O')
    assert Path.cwd()==Path(__file__).resolve().parents[1]
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('edition',choices=['Lite','Full'])
    parser.add_argument('--work',type=Path,default=Path('.work'))
    args=parser.parse_args()
    work=args.work.absolute()
    assert work.resolve()==work and not work.is_junction()
    edition=args.edition
    exe=work/'build'/'release'/edition/'DawnIsle.exe'
    assert exe.resolve()==exe and not exe.is_symlink()
    version=tomllib.loads(Path('Cargo.toml').read_text('utf8'))['package']['version']
    b=exe.read_bytes()
    report=pe(b,edition,version)
    report.update(bytes=len(b),sha256=hashlib.sha256(b).hexdigest())
    print('resource bytes',report['resources'],'review',report['manualReview'])
    # Check the complete source, including code after inline test modules.
    disallow=r'(?i)(?:\bstd::net\b|WinHttp|InternetOpen|RegSetValue|RegCreateKey|SetWindowsHookEx|SHAppBarMessage|SystemParametersInfo|CreateService|SetEnvironmentVariable|\bset_var\b|\.env(?:s|_clear)?\(|AppData|https?://|\.ssh\\|\.codex\\|OAuth)'
    units={}
    for path in sorted(Path('src').glob('*.rs')):
        s=path.read_text(encoding='utf8')
        if path.name=='apps.rs':
            # This literal is the negative local-search test, not a URL endpoint.
            s=s.replace('assert!(filter(&list, "https://").is_empty());','',1)
        found=re.findall(disallow,s)
        assert not found,(path,found)
        if path.name!='storage.rs':
            assert not re.search(r'\b(?:fs::|OpenOptions\b|File::|CreateFileW|MoveFileExW|WriteFile\b)',s),(path,'review filesystem')
        if path.name!='apps.rs':assert 'Command::new(' not in s
        units[path.name]=hashlib.sha256(path.read_bytes()).hexdigest()
    report.update(sourceChecks=units)
    print('checked',len(units),'Rust units',report['sha256'])
    report.update(edition=edition,version=version,
                  inputs={n:hashlib.sha256(Path(n).read_bytes()).hexdigest()
                          for n in ('Cargo.toml','Cargo.lock','build.rs','win_resource.rs','Build.ps1')})
    assert not report['manualReview'],report['manualReview']
    assert ('Lite 简洁版' if edition=='Lite' else 'Full 完整版').encode() in b
    for label in ('GlobalSystemMediaTransportControlsSessionManager', '动态风景'):
        present=any(label.encode(enc) in b for enc in ('utf8','utf-16le'))
        assert present==(edition=='Full'), label
    for needle in (str(Path.cwd()),str(work),'\\Users\\','/Users/','.pdb'):
        for enc in ('utf8','utf-16le'):
            assert needle.encode(enc).lower() not in b.lower(), 'unexpected local path'
    path=work/('PE-'+edition+'.json')
    assert path.resolve()==path and not path.is_symlink() and (not path.exists() or path.stat().st_nlink==1)
    path.write_text(json.dumps(report,indent=2)+'\n',encoding='utf8',newline='\n')

if __name__=='__main__':main()
