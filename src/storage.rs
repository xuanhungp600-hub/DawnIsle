//! All app-owned files are opened relative to the executable directory.
//! The application is not a security boundary against a hostile local process.
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::windows::{
        ffi::OsStrExt,
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Component, Path, PathBuf, Prefix},
    sync::atomic::{AtomicU64, Ordering},
};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Storage::FileSystem::*;
type R<T> = Result<T, String>;
const DIRS: [&str; 7] = [
    "Config", "Data", "Assets", "Cache", "Logs", "Temp", "Backup",
];
const LIMIT: u64 = 32 * 1024 * 1024;
static NEXT: AtomicU64 = AtomicU64::new(0);
pub fn root() -> R<PathBuf> {
    let exe = std::env::current_exe().map_err(err)?;
    exe.parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "找不到运行目录".into())
}
fn err(e: std::io::Error) -> String {
    format!("文件操作失败（{}）", e)
}
fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain([0]).collect()
}
fn long_path(p: &Path) -> Vec<u16> {
    if matches!(p.components().next(),Some(Component::Prefix(v)) if matches!(v.kind(),Prefix::VerbatimDisk(_)))
    {
        return wide(p);
    }
    let mut path: Vec<u16> = r"\\?\".encode_utf16().collect();
    path.extend(wide(p));
    path
}
fn safe_name(n: &str) -> bool {
    matches!(
        n,
        "Config/settings.ini"
            | "Data/widgets.txt"
            | "Data/pins.txt"
            | "Data/restore.flag"
            | "Assets/wall.jpg"
            | "Assets/wall.png"
            | "Assets/wall.bmp"
            | "Assets/wall.gif"
    )
}
fn directory_ok(is_dir: bool, attrs: u32) -> bool {
    is_dir && attrs & FILE_ATTRIBUTE_REPARSE_POINT == 0
}
// Check the whole chain, including the selected drive root. Keep directory handles
// without FILE_SHARE_DELETE alive until after replacement to resist path swaps.
fn lock_dirs(path: &Path, make_leaf: bool) -> R<Vec<File>> {
    match path.components().next() {
        Some(Component::Prefix(p))
            if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) && path.has_root() => {
        }
        _ => return Err("只支持本机盘符的绝对路径".into()),
    }
    let drive = path.ancestors().last().ok_or("卷路径无效")?;
    if !matches!(unsafe { GetDriveTypeW(wide(drive).as_ptr()) }, 2 | 3 | 6) {
        return Err("不支持映射网络盘或未知卷".into());
    }
    let mut held = Vec::new();
    for d in path.ancestors().collect::<Vec<_>>().into_iter().rev() {
        if d == path && make_leaf {
            match fs::create_dir(d) {
                Ok(_) => (),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(e) => return Err(err(e)),
            }
        }
        let f = OpenOptions::new()
            .read(true)
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(d)
            .map_err(err)?;
        let meta = f.metadata().map_err(err)?;
        if !directory_ok(meta.is_dir(), meta.file_attributes()) {
            return Err("拒绝重解析点或非目录路径".into());
        }
        held.push(f);
    }
    Ok(held)
}
fn check(f: &File) -> R<()> {
    let mut inf: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(f.as_raw_handle() as HANDLE, &mut inf) } == 0 {
        return Err(err(std::io::Error::last_os_error()));
    }
    if inf.dwFileAttributes
        & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_DEVICE)
        != 0
        || inf.nNumberOfLinks != 1
    {
        return Err("拒绝链接、设备或目录文件".into());
    }
    Ok(())
}
fn open(p: &Path) -> R<Option<File>> {
    match OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(p)
    {
        Ok(f) => {
            check(&f)?;
            Ok(Some(f))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(err(e)),
    }
}
pub fn init() -> R<()> {
    let r = root()?;
    for n in DIRS {
        lock_dirs(&r.join(n), true)?;
    }
    Ok(())
}
fn file_at(r: &Path, n: &str) -> R<(PathBuf, Vec<File>)> {
    if !safe_name(n) {
        return Err("不允许的文件名".into());
    }
    let p = r.join(n.replace('/', "\\"));
    let locks = lock_dirs(p.parent().unwrap(), false)?;
    Ok((p, locks))
}
pub fn asset(n: &str) -> R<Vec<u8>> {
    if !n.starts_with("Assets/") {
        return Err("无效的素材路径".into());
    }
    let (p, _locks) = file_at(&root()?, n)?;
    let f = open(&p)?.ok_or("请先导入一张本地图片")?;
    let mut data = Vec::new();
    f.take(LIMIT + 1).read_to_end(&mut data).map_err(err)?;
    if data.len() as u64 > LIMIT {
        return Err("素材过大".into());
    }
    Ok(data)
}
fn read_from(r: &Path, n: &str) -> R<String> {
    let (p, _locks) = file_at(r, n)?;
    let Some(f) = open(&p)? else {
        return Ok(String::new());
    };
    let mut s = String::new();
    f.take(65537).read_to_string(&mut s).map_err(err)?;
    if s.len() > 65536 {
        return Err("配置文件过大".into());
    }
    Ok(s)
}
pub fn read(n: &str) -> R<String> {
    read_from(&root()?, n)
}
fn commit(r: &Path, n: &str, bytes: &[u8]) -> R<()> {
    let (p, _locks) = file_at(r, n)?;
    open(&p)?;
    let tmp = p.with_file_name(format!(
        ".dawnisle-{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(0)
        .open(&tmp)
        .map_err(err)?;
    let result = f.write_all(bytes).and_then(|_| f.sync_all()).map_err(err);
    drop(f);
    let result = result.and_then(|_| {
        if unsafe {
            MoveFileExW(
                long_path(&tmp).as_ptr(),
                long_path(&p).as_ptr(),
                MOVEFILE_WRITE_THROUGH | MOVEFILE_REPLACE_EXISTING,
            )
        } == 0
        {
            Err(err(std::io::Error::last_os_error()))
        } else {
            Ok(())
        }
    });
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
pub fn write(n: &str, s: &str) -> R<()> {
    if s.len() > 65536 {
        return Err("超出配置限制".into());
    }
    commit(&root()?, n, s.as_bytes())
}
pub fn local(p: &Path) -> R<()> {
    open_local(p).map(drop)
}
fn open_local(p: &Path) -> R<File> {
    let raw = p.to_str().ok_or("路径不是有效文本")?;
    if raw.chars().any(char::is_control)
        || raw.get(2..).is_none_or(|s| s.contains(':'))
        || raw.starts_with(r"\\")
        || raw.contains('/')
        || raw.split('\\').any(|s| s.ends_with(['.', ' ']))
    {
        return Err("只支持普通本机文件路径".into());
    }
    let _held = lock_dirs(p.parent().ok_or("路径无效")?, false)?;
    open(p)?.ok_or_else(|| "找不到指定的本地文件".into())
}
pub fn import(p: &Path) -> R<String> {
    let f = open_local(p)?;
    let n = match p
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "jpg" | "jpeg" => "Assets/wall.jpg",
        "png" => "Assets/wall.png",
        "bmp" => "Assets/wall.bmp",
        "gif" => "Assets/wall.gif",
        _ => return Err("仅支持 JPG、PNG、BMP、GIF".into()),
    };
    let mut data = Vec::new();
    f.take(LIMIT + 1).read_to_end(&mut data).map_err(err)?;
    if data.is_empty() || data.len() as u64 > LIMIT {
        return Err("请选择不超过 32 MiB 的非空文件".into());
    }
    crate::wallpaper::validate(&data)?;
    commit(&root()?, n, &data)?;
    Ok(n.into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_escape() {
        for name in [
            r"C:\config",
            r"\\host\test",
            "../file",
            "Data/../a",
            "Data/widgets.txt:s",
            "Config/CON",
            "Data//pins.txt",
            "Data/pins.txt.",
            "Data/pins.txt\0",
        ] {
            assert!(!safe_name(name))
        }
    }
    #[test]
    fn real_atomic_round_trip() {
        let base = root()
            .unwrap()
            .join(format!("读写 测试-{}", std::process::id()));
        fs::create_dir(&base).unwrap();
        let d = base.join("Data");
        fs::create_dir(&d).unwrap();
        for x in ["第一版", "第二版\n🗓"] {
            commit(&base, "Data/widgets.txt", x.as_bytes()).unwrap();
            assert_eq!(read_from(&base, "Data/widgets.txt").unwrap(), x)
        }
        let orig = d.join("widgets.txt");
        let readonly = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&orig)
            .unwrap();
        assert!(commit(&base, "Data/widgets.txt", b"bad replacement").is_err());
        drop(readonly);
        assert_eq!(read_from(&base, "Data/widgets.txt").unwrap(), "第二版\n🗓");
        assert_eq!(fs::read_dir(&d).unwrap().count(), 1);
        assert!(commit(&base, "Data/../escaped.txt", b"bad").is_err());
        assert!(!base.join("escaped.txt").exists());
        fs::remove_file(orig).unwrap();
        fs::remove_dir(d).unwrap();
        fs::remove_dir(base).unwrap();
    }
    #[test]
    fn rejects_reparse_attributes() {
        assert!(directory_ok(true, FILE_ATTRIBUTE_DIRECTORY));
        assert!(!directory_ok(false, FILE_ATTRIBUTE_NORMAL));
        assert!(!directory_ok(
            true,
            FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT
        ));
    }
    #[test]
    #[ignore = "Requires permission to create NTFS hard links in the test directory"]
    fn refuses_hard_link() {
        let base = root()
            .unwrap()
            .join(format!("link-test-{}", std::process::id()));
        fs::create_dir(&base).unwrap();
        let d = base.join("Data");
        fs::create_dir(&d).unwrap();
        let orig = d.join("widgets.txt");
        fs::write(&orig, "original").unwrap();
        let link = d.join("pins.txt");
        fs::hard_link(&orig, &link).unwrap();
        assert!(commit(&base, "Data/pins.txt", b"invalid").is_err());
        assert_eq!(fs::read_to_string(&orig).unwrap(), "original");
        fs::remove_file(link).unwrap();
        fs::remove_file(orig).unwrap();
        fs::remove_dir(d).unwrap();
        fs::remove_dir(base).unwrap();
    }
}
