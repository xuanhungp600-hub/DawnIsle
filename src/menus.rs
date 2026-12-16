use super::*;
#[cfg(not(feature = "lite"))]
use crate::media::Action;
/// Menu is owned by the GUI thread and destroyed even when dismissed by Esc.
use windows_sys::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_SELECTED, ODT_MENU};
struct Row {
    title: String,
    on: bool,
    enabled: bool,
}
thread_local! {static ROWS:RefCell<Vec<Row>>=const{RefCell::new(vec![])};}
pub(super) unsafe fn render(msg: u32, l: LPARAM) -> bool {
    if l == 0 {
        return false;
    }
    let dpi = GetDpiForSystem().max(96) as i32;
    let px = |v: i32| (v * dpi + 48) / 96;
    ROWS.with(|list| {
        let rows = list.borrow();
        if rows.is_empty() {
            return false;
        }
        if msg == WM_MEASUREITEM {
            let m = &mut *(l as *mut MEASUREITEMSTRUCT);
            if m.CtlType != ODT_MENU {
                return false;
            }
            let Some(row) = rows.get(m.itemData.wrapping_sub(1)) else {
                return false;
            };
            m.itemHeight = px(if row.title.is_empty() { 11 } else { 28 }) as u32;
            m.itemWidth = px(if row.title.chars().count() > 15 {
                305
            } else {
                210
            }) as u32;
        } else {
            let m = &*(l as *const DRAWITEMSTRUCT);
            if m.CtlType != ODT_MENU {
                return false;
            }
            let Some(row) = rows.get(m.itemData.wrapping_sub(1)) else {
                return false;
            };
            let r = m.rcItem;
            let saved = SaveDC(m.hDC);
            if saved == 0 {
                return false;
            }
            SetViewportOrgEx(m.hDC, r.left, r.top, null_mut());
            SetBkMode(m.hDC, TRANSPARENT as i32);
            let w = (r.right - r.left) * 96 / dpi;
            let c = Canvas {
                dc: m.hDC,
                width: w,
                height: 28,
                scale: dpi,
            };
            let selected = m.itemState & ODS_SELECTED != 0 && row.enabled;
            c.block(
                0,
                0,
                w + 1,
                if row.title.is_empty() { 11 } else { 28 },
                0,
                0x29292e,
            );
            if row.title.is_empty() {
                c.block(14, 5, w - 28, 1, 0, 0x49494f);
            } else {
                if selected {
                    c.block(4, 1, w - 8, 25, 6, 0x0a84ff);
                }
                if row.on {
                    c.symbol(5, 0, 21, 28, "\u{e73e}", 12, 0xffffff);
                }
                c.left(
                    28,
                    0,
                    w - 40,
                    28,
                    &row.title,
                    14,
                    if row.enabled { 0xffffff } else { 0xa4a4aa },
                    false,
                );
            }
            RestoreDC(m.hDC, saved);
        }
        true
    })
}
pub(super) unsafe fn widget_options(owner: HWND, corner: usize) -> usize {
    let m = Menu::new();
    m.item(0, "小组件位置");
    for (i, title) in ["左上角", "右上角", "左下角", "右下角"].iter().enumerate() {
        m.flag(i + 1, title, corner == i)
    }
    m.line();
    m.item(6, "回到本月");
    m.item(5, "隐藏小组件");
    m.pick(owner)
}
struct Menu(HMENU);
impl Menu {
    unsafe fn new() -> Self {
        ROWS.with(|r| r.borrow_mut().clear());
        Self(CreatePopupMenu())
    }
    fn item(&self, id: usize, title: &str) {
        self.flag(id, title, false)
    }
    fn flag(&self, id: usize, title: &str, on: bool) {
        unsafe {
            if IS_LITE {
                let index = ROWS.with(|r| {
                    let mut v = r.borrow_mut();
                    v.push(Row {
                        title: title.into(),
                        on,
                        enabled: id != 0,
                    });
                    v.len()
                });
                AppendMenuW(
                    self.0,
                    MF_OWNERDRAW | if id == 0 { MF_GRAYED } else { 0 },
                    id,
                    std::ptr::without_provenance(index),
                );
                return;
            }
            AppendMenuW(
                self.0,
                MF_STRING | if on { MF_CHECKED } else { 0 } | if id == 0 { MF_GRAYED } else { 0 },
                id,
                wide(&title.replace('&', "&&")).as_ptr(),
            );
        }
    }
    fn line(&self) {
        if IS_LITE {
            return self.item(0, "");
        }
        unsafe {
            AppendMenuW(self.0, MF_SEPARATOR, 0, null());
        }
    }
    unsafe fn pick(&self, owner: HWND) -> usize {
        let mut p = zeroed();
        GetCursorPos(&mut p);
        SetForegroundWindow(owner);
        let cmd = TrackPopupMenu(
            self.0,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            p.x,
            p.y,
            0,
            owner,
            null(),
        );
        PostMessageW(owner, WM_NULL, 0, 0);
        cmd as usize
    }
}
impl Drop for Menu {
    fn drop(&mut self) {
        unsafe {
            DestroyMenu(self.0);
            ROWS.with(|r| r.borrow_mut().clear());
        }
    }
}
unsafe extern "system" fn enum_window(h: HWND, data: LPARAM) -> BOOL {
    let v = &mut *(data as *mut Vec<(HWND, String)>);
    let mut pid = 0;
    GetWindowThreadProcessId(h, &mut pid);
    if pid == GetCurrentProcessId()
        || IsWindowVisible(h) == 0
        || h == GetShellWindow()
        || GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0
    {
        return 1;
    }
    let mut buf = [0u16; 96];
    let n = GetWindowTextW(h, buf.as_mut_ptr(), 96);
    if n > 0 {
        v.push((h, String::from_utf16_lossy(&buf[..n as usize])))
    }
    (v.len() < 32) as i32
}
impl App {
    pub(super) unsafe fn context(&self, id: usize) -> Result<(), String> {
        let m = Menu::new();
        let name = self
            .dock_items()
            .into_iter()
            .find(|v| v.0 == id)
            .map(|v| v.2);
        let Some(name) = name else { return Ok(()) };
        m.item(0, &name);
        if id == 4 {
            m.flag(4, "显示小组件", widgets::visible());
        } else {
            m.item(id, "打开");
        }
        if (108..124).contains(&id) {
            m.item(id + 100, "从收藏中移除…");
        }
        m.line();
        m.item(63, "程序坞与显示…");
        m.item(1, "控制中心");
        let action = m.pick(self.top.get());
        drop(m);
        if action != 0 {
            self.command(action)?
        }
        Ok(())
    }
    unsafe fn menu(&self, id: usize) -> Result<(), String> {
        let menu = Menu::new();
        let cfg = self.cfg.borrow().clone();
        let mut windows: Vec<(HWND, String)> = vec![];
        match id {
            60 => {
                menu.item(100, "打开文件管理器");
                menu.item(2, "应用程序");
                menu.line();
                menu.item(1, "桌面设置…");
                menu.item(28, "退出并恢复任务栏");
            }
            61 => {
                menu.item(100, "新建文件管理器窗口");
                menu.item(101, "打开记事本");
                menu.line();
                menu.item(30, "导入壁纸…");
            }
            62 => {
                menu.item(9, "收藏本地程序…");
                menu.item(2, "整理收藏…");
                menu.item(3, "查找应用…");
            }
            63 => {
                menu.flag(4, "显示小组件", widgets::visible());
                menu.item(5, "壁纸…");
                menu.line();
                menu.item(0, "程序坞图标放大");
                for (i, z) in [100, 145, 175].iter().enumerate() {
                    menu.flag(70 + i, &format!("{z}%"), cfg.zoom == *z)
                }
                menu.line();
                menu.item(8, "性能模式…");
            }
            64 => {
                menu.item(2, "应用程序");
                menu.item(3, "搜索…");
                menu.item(100, "文件管理器");
                menu.line();
                menu.item(104, "活动监视器");
            }
            65 => {
                menu.item(27, "关于与隐私");
                menu.item(1, "控制中心");
                menu.item(28, "退出并恢复任务栏");
            }
            1 => {
                menu.item(0, "控制中心");
                menu.line();
                menu.item(2, "启动台与搜索");
                menu.item(9, "收藏本地程序…");
                menu.item(6, "切换窗口…");
                menu.flag(
                    4,
                    if IS_LITE {
                        "日历与资源"
                    } else {
                        "日历、待办与资源"
                    },
                    widgets::visible(),
                );
                if IS_LITE {
                    menu.item(3, "快速搜索")
                } else {
                    menu.item(7, "灵动岛与媒体…");
                }
                menu.item(5, "本地壁纸…");
                menu.line();
                menu.item(8, &format!("性能模式    ·    {}…", cfg.mode.label()));
                menu.flag(24, "全屏时自动降载", cfg.auto);
                menu.item(
                    25,
                    if self.hidden.get().is_some() {
                        "恢复 Windows 主任务栏"
                    } else {
                        "临时隐藏 Windows 主任务栏…"
                    },
                );
                menu.item(26, "系统音量…");
                menu.line();
                menu.item(27, "关于与隐私");
                menu.item(28, "退出并恢复任务栏");
            }
            5 => {
                menu.item(
                    0,
                    if IS_LITE {
                        "本地壁纸"
                    } else {
                        "本地壁纸   ·   本次运行有效"
                    },
                );
                menu.item(30, "导入图片到素材目录…");
                if !cfg.wall.is_empty() {
                    menu.item(0, &format!("当前素材   {}", cfg.wall));
                    menu.flag(31, "显示静态壁纸", self.wall.get() == 1);
                    if !IS_LITE && cfg.wall.ends_with(".gif") {
                        menu.flag(32, "播放动态 GIF", self.wall.get() == 2);
                    }
                }
                menu.flag(
                    35,
                    if IS_LITE {
                        "静态风景   ·   靛蓝流光"
                    } else {
                        "静态风景   ·   晴岚叠影"
                    },
                    self.wall.get() == 4,
                );
                if !IS_LITE {
                    menu.flag(33, "动态风景   ·   暮色水面", self.wall.get() == 3);
                }
                menu.line();
                menu.item(34, "关闭壁纸并释放资源");
            }
            6 => {
                EnumWindows(Some(enum_window), (&mut windows as *mut Vec<_>) as isize);
                if windows.is_empty() {
                    menu.item(0, "没有可切换的窗口")
                }
                for (i, (_, name)) in windows.iter().enumerate() {
                    menu.item(300 + i, name);
                }
            }
            7 if !IS_LITE => {
                menu.item(0, "灵动岛   ·   本地媒体会话");
                menu.item(0, "开启后悬停显示按键，点击岛边缘返回菜单");
                menu.flag(40, "允许读取并控制当前媒体", cfg.media);
                if self.low() || cfg.mode == Mode::Lite {
                    menu.item(0, "请切换到平衡或全功能模式")
                } else if cfg.media {
                    menu.line();
                    menu.item(41, "上一首");
                    menu.item(42, "播放 / 暂停");
                    menu.item(43, "下一首");
                }
            }
            8 => {
                menu.item(0, "性能模式");
                for (i, m) in Mode::ALL.iter().enumerate() {
                    menu.flag(20 + i, m.label(), cfg.mode == *m)
                }
            }
            26 => {
                menu.item(0, "更改 Windows 系统音量");
                menu.item(50, "调低音量");
                menu.item(51, "调高音量");
                menu.item(52, "静音 / 取消静音");
            }
            _ => return Ok(()),
        }
        let action = menu.pick(self.top.get());
        drop(menu);
        if let Some((h, _)) = action.checked_sub(300).and_then(|i| windows.get(i)) {
            if IsWindow(*h) != 0 {
                if IsIconic(*h) != 0 {
                    ShowWindowAsync(*h, SW_RESTORE);
                }
                SetForegroundWindow(*h);
            }
        } else if action != 0 {
            self.command(action)?;
        }
        Ok(())
    }
    fn change(&self, edit: impl FnOnce(&mut Settings)) -> Result<(), String> {
        let mut cfg = self.cfg.borrow().clone();
        edit(&mut cfg);
        cfg.save()?;
        self.cfg.replace(cfg);
        Ok(())
    }
    unsafe fn reload_apps(&self) -> Result<(), String> {
        let list = apps::entries()?;
        self.list.replace(list);
        self.filter();
        self.place();
        Ok(())
    }
    pub(super) unsafe fn control_action(&self, id: usize) -> Result<(), String> {
        if self.page.get() != Page::Controls
            || IsWindowVisible(self.panel.get()) == 0
            || !matches!(id,2..=8|13|20..=28)
        {
            return Ok(());
        }
        // Local toggles keep the panel open. Menus/dialogs get focus only after it closes.
        if !matches!(id, 4 | 20..=24) {
            ShowWindow(self.panel.get(), SW_HIDE);
        }
        let result = self.command(id);
        if !self.exiting.get() {
            redraw(self.panel.get());
        }
        result
    }
    pub(super) unsafe fn command(&self, id: usize) -> Result<(), String> {
        if self.exiting.get() {
            return Ok(());
        }
        match id {
            1 => self.show_panel(Page::Controls),
            13 => return self.menu(1),
            60..=65 if IS_LITE => return self.menu(id),
            70..=72 if IS_LITE => {
                self.change(|cfg| cfg.zoom = [100, 145, 175][id - 70])?;
                redraw(self.dock.get());
            }
            5..=8 | 26 => return self.menu(id),
            2 => self.show_panel(Page::Launcher),
            3 => self.show_panel(Page::Search),
            4 => {
                if self.low() {
                    return Err("游戏模式中已暂时隐藏组件。请先切换性能模式。".into());
                }
                let show = !widgets::visible();
                widgets::show(show);
                self.change(|cfg| cfg.widgets = widgets::visible())?;
            }
            9 => {
                let mut list = self.list.borrow().clone();
                if list.len() >= apps::BUILTIN.len() + 16 {
                    return Err("最多收藏 16 个应用，可右键移除。".into());
                }
                if let Some(path) = apps::pick(self.top.get(), true)? {
                    if list.iter().any(|e| e.path == path) {
                        return Err("应用已在启动台中。".into());
                    }
                    list.push(apps::Entry {
                        label: String::new(),
                        keys: String::new(),
                        path,
                        pin: true,
                    });
                    apps::save(&list)?;
                    self.reload_apps()?;
                }
            }
            10 => {
                ShowWindow(self.panel.get(), SW_HIDE);
            }
            11 | 12 => {
                let start = self.active.get() / 12 * 12;
                let n = self.filtered.borrow().len();
                if id == 11 {
                    self.active.set(start.saturating_sub(12))
                } else if start + 12 < n {
                    self.active.set(start + 12)
                }
                redraw(self.panel.get());
            }
            20..=23 => {
                self.change(|cfg| cfg.mode = Mode::ALL[id - 20])?;
                self.policy();
            }
            24 => {
                self.change(|cfg| cfg.auto = !cfg.auto)?;
                self.policy();
            }
            25 => {
                if let Some(tray) = self.hidden.get() {
                    taskbar::restore_owned(tray)?;
                    self.hidden.set(None);
                } else if confirm(
                    "仅本次临时隐藏 Windows 主任务栏？\n\
                     不会调整工作区。退出时将尝试恢复。\n\
                     异常结束时，请运行目录中的“恢复任务栏.cmd”。",
                ) && !self.exiting.get()
                {
                    taskbar::hide(&self.hidden)?;
                }
            }
            27 => info(&format!(
                "DawnIsle · 晨屿 version 1.0\n{EDITION} · Windows 11 x64\n\n\
                 本地配置，无账号、遥测、自动更新或登录启动。\n\
                 收藏路径与组件内容以明文保存在当前目录。\n\
                 仅打开窗口菜单时临时列出可见窗口标题。\n\
                 本程序不限制第三方应用及 Windows 自身的活动。\n\n\
                 点击右上角双开关打开控制中心。若任务栏异常，请运行“恢复任务栏.cmd”。"
            )),
            28 => self.shutdown(),
            30 => {
                if let Some(p) = apps::pick(self.top.get(), false)? {
                    let n = storage::import(&p)?;
                    self.change(|c| c.wall = n)?;
                    info(if IS_LITE {
                        "已导入。请在壁纸菜单中选择“显示静态壁纸”。"
                    } else {
                        "已导入。请在壁纸菜单中选择静态显示或动态播放。"
                    })
                }
            }
            31..=33 => {
                if id != 31 && IS_LITE {
                    return Err("简洁版仅支持静态壁纸。".into());
                }
                if id != 31 && (self.low() || self.cfg.borrow().mode == Mode::Lite) {
                    return Err("动态壁纸需要平衡或全功能模式。".into());
                }
                let data = if id == 33 {
                    None
                } else {
                    Some(storage::asset(&self.cfg.borrow().wall)?)
                };
                self.wall.set(0);
                wallpaper::stop();
                wallpaper::start(data.as_deref(), id != 31)?;
                self.wall.set((id - 30) as u8);
            }
            34 => {
                wallpaper::stop();
                self.wall.set(0);
            }
            35 => {
                self.wall.set(0);
                wallpaper::stop();
                wallpaper::start(None, false)?;
                self.wall.set(4);
            }
            #[cfg(not(feature = "lite"))]
            40 => {
                self.change(|cfg| cfg.media = !cfg.media)?;
                self.policy();
            }
            #[cfg(not(feature = "lite"))]
            41..=43 => {
                if let Some(m) = self.media.borrow().as_ref() {
                    m.send([Action::Prev, Action::Toggle, Action::Next][id - 41]);
                }
            }
            50..=52 => {
                let code = [9, 10, 8][id - 50];
                DefWindowProcW(
                    self.top.get(),
                    WM_APPCOMMAND,
                    self.top.get() as usize,
                    code << 16,
                );
            }
            100..=123 => {
                let e = self.list.borrow().get(id - 100).cloned();
                if let Some(e) = e {
                    ShowWindow(self.panel.get(), SW_HIDE);
                    if !e.pin
                        || confirm(&format!(
                            "是否启动此收藏程序？\n{}\n请确认文件来源可信。",
                            e.path.display()
                        ))
                    {
                        apps::run(&e)?;
                    }
                }
            }
            208..=223 => {
                let mut list = self.list.borrow().clone();
                let i = id - 200;
                if i < list.len()
                    && list[i].pin
                    && confirm(&format!("从启动台移除“{}”？原文件将保留。", list[i].label))
                {
                    list.remove(i);
                    apps::save(&list)?;
                    self.reload_apps()?;
                }
            }
            _ => {}
        }
        if IS_LITE && matches!(id, 31 | 34 | 35) {
            self.change(|cfg| cfg.backdrop = id == 35)?;
        }
        if matches!(id, 4 | 31..=35) {
            redraw(self.dock.get());
        }
        Ok(())
    }
}
