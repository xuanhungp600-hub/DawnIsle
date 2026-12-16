use crate::{storage, wide};
use std::{
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    process::Command,
};
use windows_sys::Win32::{
    Foundation::HWND, System::SystemInformation::GetWindowsDirectoryW, UI::Controls::Dialogs::*,
};

pub const BUILTIN: [(&str, &str, &str); 8] = [
    ("文件管理器", "explorer 文件 资源管理器", "explorer.exe"),
    ("记事本", "notepad 文本", "System32\\notepad.exe"),
    ("计算器", "calc 计算", "System32\\calc.exe"),
    ("命令提示符", "cmd terminal 终端", "System32\\cmd.exe"),
    ("任务管理器", "taskmgr 进程", "System32\\Taskmgr.exe"),
    ("画图", "paint mspaint", "System32\\mspaint.exe"),
    ("字符映射表", "charmap 字符", "System32\\charmap.exe"),
    ("放大镜", "magnify 辅助", "System32\\Magnify.exe"),
];
#[derive(Clone)]
pub struct Entry {
    pub label: String,
    pub keys: String,
    pub path: PathBuf,
    pub pin: bool,
}
fn system() -> Result<PathBuf, String> {
    let mut buf = [0u16; 512];
    let n = unsafe { GetWindowsDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return Err("无法定位 Windows 目录".into());
    }
    Ok(PathBuf::from(OsString::from_wide(&buf[..n])))
}
fn selected(root: &Path, p: &Path) -> Result<String, String> {
    if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe")) {
        return Err("只能收藏本地 EXE 文件".into());
    }
    let raw = if let Ok(sub) = p.strip_prefix(root) {
        format!("@\\{}", sub.display())
    } else {
        p.to_str().ok_or("无效文件名")?.to_string()
    };
    if raw.contains('/')
        || raw.starts_with(r"\\")
        || raw.get(2..).is_none_or(|tail| tail.contains(':'))
        || raw.chars().any(|c| {
            c.is_control()
                || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{200e}'|'\u{200f}')
        })
        || raw
            .split('\\')
            .any(|x| x.is_empty() || x.ends_with(['.', ' ']))
    {
        return Err("不支持此路径".into());
    }
    Ok(raw)
}
pub fn entries() -> Result<Vec<Entry>, String> {
    let sys = system()?;
    let root = storage::root()?;
    let mut v: Vec<_> = BUILTIN
        .iter()
        .map(|(n, k, p)| Entry {
            label: n.to_string(),
            keys: k.to_string(),
            path: sys.join(p),
            pin: false,
        })
        .collect();
    for raw in storage::read("Data/pins.txt")?.lines().take(16) {
        let p = if let Some(rel) = raw.strip_prefix("@\\") {
            root.join(rel)
        } else {
            PathBuf::from(raw)
        };
        if !p.is_absolute() || selected(&root, &p).as_deref() != Ok(raw) {
            return Err("收藏文件路径格式不正确".into());
        }
        let Some(name) = p.file_stem() else { continue };
        let label = name
            .to_string_lossy()
            .chars()
            .filter(|c| !c.is_control() && !(('\u{202a}'..='\u{202e}').contains(c)))
            .take(26)
            .collect::<String>();
        v.push(Entry {
            label,
            keys: "收藏".into(),
            path: p,
            pin: true,
        })
    }
    Ok(v)
}
pub fn save(list: &[Entry]) -> Result<(), String> {
    let root = storage::root()?;
    let lines: Result<Vec<_>, _> = list
        .iter()
        .filter(|e| e.pin)
        .map(|e| selected(&root, &e.path))
        .collect();
    storage::write("Data/pins.txt", &lines?.join("\n"))
}
pub fn filter(list: &[Entry], s: &str) -> Vec<usize> {
    let s = s.trim().to_lowercase();
    list.iter()
        .enumerate()
        .filter(|(_, e)| {
            format!(
                "{} {} {}",
                e.label,
                e.keys,
                e.path.file_name().unwrap_or_default().to_string_lossy()
            )
            .to_lowercase()
            .contains(&s)
        })
        .map(|(i, _)| i)
        .collect()
}
fn command(p: &Path) -> Command {
    let mut c = Command::new(p);
    if let Some(d) = p.parent() {
        c.current_dir(d);
    }
    c
}
pub fn run(e: &Entry) -> Result<(), String> {
    if e.pin {
        storage::local(&e.path)?;
    }
    command(&e.path)
        .spawn()
        .map(|_| ())
        .map_err(|x| format!("无法启动 {}，请检查该应用是否已安装。\n{x}", e.label))
}
pub fn pick(owner: HWND, app: bool) -> Result<Option<PathBuf>, String> {
    unsafe {
        let mut buf = [0u16; 4096];
        let filter = wide(if app {
            "应用程序 (*.exe)\0*.exe\0"
        } else {
            "本地图片 (*.png;*.jpg;*.jpeg;*.bmp;*.gif)\0*.png;*.jpg;*.jpeg;*.bmp;*.gif\0"
        });
        let title = wide(if app {
            "选择要收藏的可信程序"
        } else {
            "导入壁纸 · 同类素材将被替换"
        });
        let dir = wide(&storage::root()?.to_string_lossy());
        let mut f: OPENFILENAMEW = std::mem::zeroed();
        f.lStructSize = std::mem::size_of_val(&f) as u32;
        f.hwndOwner = owner;
        f.lpstrFilter = filter.as_ptr();
        f.lpstrTitle = title.as_ptr();
        f.lpstrInitialDir = dir.as_ptr();
        f.lpstrFile = buf.as_mut_ptr();
        f.nMaxFile = buf.len() as u32;
        f.Flags = OFN_DONTADDTORECENT
            | OFN_NOCHANGEDIR
            | OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_NODEREFERENCELINKS
            | OFN_HIDEREADONLY
            | OFN_EXPLORER;
        if GetOpenFileNameW(&mut f) == 0 {
            let e = CommDlgExtendedError();
            return if e == 0 {
                Ok(None)
            } else {
                Err(format!("文件选择器错误 {e}"))
            };
        }
        let len = buf.iter().position(|x| *x == 0).unwrap_or(0);
        let p = PathBuf::from(OsString::from_wide(&buf[..len]));
        storage::local(&p)?;
        if app {
            selected(&storage::root()?, &p)?;
        }
        Ok(Some(p))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn child_builder_does_not_override_environment_or_add_shell_args() {
        let cmd = command(Path::new(r"C:\Programs with space\word.exe"));
        assert_eq!(cmd.get_envs().count(), 0);
        assert_eq!(cmd.get_args().count(), 0);
        assert_eq!(
            cmd.get_current_dir().unwrap(),
            Path::new(r"C:\Programs with space")
        );
    }
    #[test]
    fn portable_pin() {
        assert_eq!(
            selected(Path::new("E:\\Demo"), Path::new("E:\\Demo\\Tools\\app.exe")).unwrap(),
            "@\\Tools\\app.exe"
        );
        assert!(selected(Path::new("E:\\Demo"), Path::new("E:\\Demo\\..\\evil.exe")).is_err());
        for p in [
            r"\\server\apps\a.exe",
            r"D:\\x.exe:other.exe",
            r"D:\\abc. \app.exe",
            "D:\\abc\\\u{202e}x.exe",
        ] {
            assert!(selected(Path::new(r"E:\\Demo"), Path::new(p)).is_err());
        }
    }
    #[test]
    fn cmd_is_local_only() {
        let list = [Entry {
            label: "命令提示符".into(),
            keys: "cmd".into(),
            path: "C:\\Windows\\System32\\cmd.exe".into(),
            pin: false,
        }];
        assert_eq!(filter(&list, " CMD "), vec![0]);
        assert!(filter(&list, "https://").is_empty());
    }
}
