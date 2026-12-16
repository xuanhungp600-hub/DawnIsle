#![cfg_attr(not(test), windows_subsystem = "windows")]
#![allow(clippy::too_many_arguments)]
mod apps;
#[cfg(feature = "lite")]
mod aqua;
mod dock;
mod draw;
#[cfg(not(feature = "lite"))]
mod media;
const IS_LITE: bool = cfg!(feature = "lite");
const EDITION: &str = if IS_LITE {
    "Lite 简洁版"
} else {
    "Full 完整版"
};
mod menus;
mod model;
mod storage;
mod taskbar;
mod wallpaper;
mod widgets;
use draw::*;
use model::{Mode, Settings};
use std::{
    cell::{Cell, RefCell},
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
    rc::Rc,
};
use windows_sys::{
    w,
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{
            Com::*,
            LibraryLoader::GetModuleHandleW,
            SystemInformation::GetLocalTime,
            Threading::{CreateMutexW, GetCurrentProcessId},
        },
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn info(msg: &str) {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(msg).as_ptr(),
            w!("桌面设置"),
            MB_OK | MB_ICONINFORMATION | MB_TOPMOST,
        );
    }
}
fn confirm(msg: &str) -> bool {
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(msg).as_ptr(),
            w!("请确认"),
            MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION | MB_TOPMOST,
        ) == IDYES
    }
}

const DISPATCH: u32 = WM_APP + 1;
const TOP: usize = 1;
const DOCK: usize = 2;
const PANEL: usize = 3;
const CLASS: *const u16 = w!("DawnIsle.Native.v1");
const EMPTY: usize = usize::MAX;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Launcher,
    Search,
    Controls,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Press {
    surface: usize,
    item: usize,
    right: bool,
}
impl Press {
    fn release(self, prior: Option<Self>) -> Option<usize> {
        if prior != Some(self) {
            return None;
        }
        if self.right {
            Some(if IS_LITE && self.surface == DOCK && self.item != EMPTY {
                500 + self.item
            } else if (108..124).contains(&self.item) {
                self.item + 100
            } else {
                13
            })
        } else {
            (self.item != EMPTY).then_some(self.item)
        }
    }
}
struct App {
    press: Cell<Option<Press>>,
    page: Cell<Page>,
    scales: RefCell<Vec<f64>>,
    cfg: RefCell<Settings>,
    list: RefCell<Vec<apps::Entry>>,
    #[cfg(not(feature = "lite"))]
    media: RefCell<Option<media::Media>>,
    top: Cell<HWND>,
    dock: Cell<HWND>,
    panel: Cell<HWND>,
    edit: Cell<HWND>,
    font: Cell<HFONT>,
    hits: RefCell<Vec<(usize, RECT, usize)>>,
    bar_hover: Cell<usize>,
    hover: Cell<usize>,
    hover_x: Cell<i32>,
    expanded: Cell<bool>,
    filtered: RefCell<Vec<usize>>,
    active: Cell<usize>,
    query: RefCell<String>,
    dpi: Cell<i32>,
    full: Cell<bool>,
    clock: RefCell<String>,
    tick: Cell<u32>,
    hidden: Cell<Option<taskbar::Tray>>,
    yielded: Cell<bool>,
    exiting: Cell<bool>,
    wall: Cell<u8>,
    busy: Cell<bool>,
}
thread_local! {static APP:RefCell<Option<Rc<App>>>=const{RefCell::new(None)};}
impl App {
    fn media_active(&self) -> bool {
        #[cfg(not(feature = "lite"))]
        {
            self.media.borrow().is_some()
        }
        #[cfg(feature = "lite")]
        {
            false
        }
    }
    fn media_title(&self) -> Option<String> {
        #[cfg(not(feature = "lite"))]
        {
            self.media.borrow().as_ref().map(|m| m.title())
        }
        #[cfg(feature = "lite")]
        {
            None
        }
    }
    fn new(cfg: Settings, list: Vec<apps::Entry>) -> Self {
        Self {
            press: None.into(),
            page: Page::Launcher.into(),
            scales: vec![].into(),
            cfg: cfg.into(),
            list: list.into(),
            #[cfg(not(feature = "lite"))]
            media: None.into(),
            top: Cell::new(null_mut()),
            dock: Cell::new(null_mut()),
            panel: Cell::new(null_mut()),
            edit: Cell::new(null_mut()),
            font: Cell::new(null_mut()),
            hits: vec![].into(),
            bar_hover: EMPTY.into(),
            hover: EMPTY.into(),
            hover_x: (-500).into(),
            expanded: false.into(),
            filtered: vec![].into(),
            active: 0.into(),
            query: String::new().into(),
            dpi: 96.into(),
            full: false.into(),
            clock: String::new().into(),
            tick: 0.into(),
            hidden: None.into(),
            yielded: false.into(),
            exiting: false.into(),
            wall: 0.into(),
            busy: false.into(),
        }
    }
    fn low(&self) -> bool {
        self.cfg.borrow().mode.low(self.full.get())
    }
    fn px(&self, v: i32) -> i32 {
        v * self.dpi.get() / 96
    }
    fn dp(&self, v: i32) -> i32 {
        v * 96 / self.dpi.get()
    }
    fn hit(&self, kind: usize, x: i32, y: i32, width: i32, height: i32, id: usize) {
        self.hits.borrow_mut().push((
            kind,
            RECT {
                left: x,
                top: y,
                right: x + width,
                bottom: y + height,
            },
            id,
        ))
    }
    fn at(&self, kind: usize, l: LPARAM) -> (usize, i32) {
        let x = self.dp(l as u16 as i16 as i32);
        let y = self.dp((l >> 16) as i16 as i32);
        (
            self.hits
                .borrow()
                .iter()
                .rev()
                .find(|(k, r, _)| {
                    *k == kind && x >= r.left && x < r.right && y >= r.top && y < r.bottom
                })
                .map(|(_, _, id)| *id)
                .unwrap_or(EMPTY),
            x,
        )
    }
    unsafe fn place(&self) {
        let mut area: RECT = zeroed();
        let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(mon, &mut mi) != 0 {
            area = mi.rcWork
        } else {
            area.right = GetSystemMetrics(SM_CXSCREEN);
            area.bottom = GetSystemMetrics(SM_CYSCREEN);
        }
        let sw = area.right - area.left;
        let sh = area.bottom - area.top;
        #[cfg(not(feature = "lite"))]
        let width = self
            .px((self.dock_items().len() as i32) * 56 + 30)
            .min(sw - 12);
        #[cfg(not(feature = "lite"))]
        let dh = 74;
        #[cfg(feature = "lite")]
        let (width, dh) = {
            let (ww, hh) = aqua::bounds(self.dock_items().len() as i32);
            (self.px(ww).min(sw - 12), hh)
        };
        let (pw, ph) = match self.page.get() {
            Page::Launcher => (620, 430),
            Page::Search => (500, 354),
            Page::Controls => (416, 414),
        };
        let pw = self.px(pw).min(sw - 16);
        let ph = self.px(ph).min(sh - 24);
        let (panel_x, panel_y) = if self.page.get() == Page::Controls {
            (
                sw - pw - self.px(16).min((sw - pw) / 2),
                self.px(46).min((sh - ph) / 2),
            )
        } else {
            ((sw - pw) / 2, (sh - ph) / 2)
        };
        for (h, x, y, cx, cy) in [
            (self.top.get(), 0, 0, sw, self.px(30)),
            (
                self.dock.get(),
                (sw - width) / 2,
                sh - self.px(dh + if IS_LITE { 0 } else { 11 }),
                width,
                self.px(dh),
            ),
            (self.panel.get(), panel_x, panel_y, pw, ph),
        ] {
            SetWindowPos(
                h,
                HWND_TOPMOST,
                area.left + x,
                area.top + y,
                cx,
                cy,
                SWP_NOACTIVATE,
            );
            let corner = if h == self.panel.get() { 2i32 } else { 1i32 };
            DwmSetWindowAttribute(
                h,
                DWMWA_WINDOW_CORNER_PREFERENCE as u32,
                (&corner as *const i32).cast(),
                4,
            );
            redraw(h);
        }
        self.adjust_layer();
        MoveWindow(
            self.edit.get(),
            self.px(if IS_LITE { 52 } else { 24 }),
            self.px(if IS_LITE { 56 } else { 52 }),
            pw - self.px(if IS_LITE { 87 } else { 48 }),
            self.px(if IS_LITE { 25 } else { 32 }),
            1,
        );
    }
    unsafe fn create(&self) -> Result<(), String> {
        let module = GetModuleHandleW(null());
        let mut cls: WNDCLASSW = zeroed();
        cls.style = CS_HREDRAW | CS_VREDRAW;
        cls.hInstance = module;
        cls.lpfnWndProc = Some(wnd_proc);
        cls.lpszClassName = CLASS;
        cls.hCursor = LoadCursorW(null_mut(), if IS_LITE { IDC_ARROW } else { IDC_HAND });
        cls.hIcon = LoadIconW(module, std::ptr::without_provenance::<u16>(1));
        if RegisterClassW(&cls) == 0 {
            return Err("无法注册窗口".into());
        }
        self.dpi.set((GetDpiForSystem() as i32).max(96));
        for (kind, slot, title) in [
            (TOP, &self.top, "菜单栏"),
            (DOCK, &self.dock, "程序坞"),
            (PANEL, &self.panel, "应用"),
        ] {
            let ex = WS_EX_TOPMOST
                | WS_EX_TOOLWINDOW
                | match kind {
                    PANEL => 0,
                    _ => WS_EX_NOACTIVATE | WS_EX_LAYERED,
                };
            let h = CreateWindowExW(
                ex,
                CLASS,
                wide(title).as_ptr(),
                WS_POPUP | WS_CLIPCHILDREN,
                0,
                0,
                100,
                40,
                null_mut(),
                null_mut(),
                module,
                null(),
            );
            if h.is_null() {
                return Err("窗口创建失败".into());
            }
            SetWindowLongPtrW(h, GWLP_USERDATA, kind as isize);
            slot.set(h);
        }
        let edit = CreateWindowExW(
            if IS_LITE { 0 } else { WS_EX_CLIENTEDGE },
            w!("EDIT"),
            null(),
            WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32,
            0,
            0,
            100,
            30,
            self.panel.get(),
            7usize as HMENU,
            module,
            null(),
        );
        if edit.is_null() {
            return Err("搜索框创建失败".into());
        }
        self.edit.set(edit);
        let font = CreateFontW(
            -self.px(17),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            w!("Microsoft YaHei UI"),
        );
        self.font.set(font);
        SendMessageW(edit, WM_SETFONT, font as usize, 1);
        SendMessageW(edit, 0x00C5, 120, 0);
        if IS_LITE && self.cfg.borrow().backdrop && wallpaper::start(None, false).is_ok() {
            self.wall.set(4);
        }
        self.place();
        if SetTimer(self.top.get(), 1, 2000, None) == 0 {
            return Err("无法启动状态计时器".into());
        }
        ShowWindow(self.top.get(), SW_SHOWNOACTIVATE);
        ShowWindow(self.dock.get(), SW_SHOWNOACTIVATE);
        self.full.set(self.cfg.borrow().auto && fullscreen());
        widgets::throttle(self.low());
        if self.cfg.borrow().widgets {
            widgets::show(true);
        }
        self.policy();
        self.timer();
        Ok(())
    }
    unsafe fn adjust_layer(&self) {
        for h in [self.top.get(), self.dock.get()] {
            if self.yielded.get() {
                SetWindowPos(
                    h,
                    HWND_NOTOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOMOVE,
                );
                SetWindowPos(
                    h,
                    GetForegroundWindow(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOMOVE,
                );
            } else {
                SetWindowPos(
                    h,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOMOVE,
                );
            }
        }
    }
    unsafe fn policy(&self) {
        self.expanded.set(false);
        let low = self.low();
        let cfg = self.cfg.borrow().clone();
        let limited = low || cfg.mode == Mode::Lite;
        wallpaper::pause(limited);
        widgets::throttle(low);
        #[cfg(not(feature = "lite"))]
        if !limited && cfg.media {
            if self.media.borrow().is_none() {
                match media::Media::new() {
                    Ok(m) => self.media.replace(Some(m)),
                    Err(s) => {
                        info(&s);
                        None
                    }
                };
            }
        } else {
            self.media.replace(None);
        }
        if self.full.get() {
            for h in [self.top.get(), self.dock.get(), self.panel.get()] {
                ShowWindow(h, SW_HIDE);
            }
        } else {
            for h in [self.top.get(), self.dock.get()] {
                ShowWindow(h, SW_SHOWNOACTIVATE);
                redraw(h);
            }
        }
        self.adjust_layer();
        self.bar_hover.set(EMPTY);
        self.hover.set(EMPTY);
        self.hover_x.set(-500);
        redraw(self.dock.get());
        SetTimer(
            self.top.get(),
            1,
            if low {
                3500
            } else if cfg.mode == Mode::Lite {
                3000
            } else {
                1500
            },
            None,
        );
    }
    unsafe fn timer(&self) {
        if self.busy.get() || self.exiting.get() {
            return;
        }
        let full = self.cfg.borrow().auto && fullscreen();
        if self.full.replace(full) != full {
            self.policy();
        }
        if full {
            return;
        }
        let fg = GetForegroundWindow();
        let mut pid = 0;
        GetWindowThreadProcessId(fg, &mut pid);
        if pid != GetCurrentProcessId() {
            let yield_space = IsZoomed(fg) != 0 && fg != GetShellWindow();
            if self.yielded.replace(yield_space) != yield_space {
                self.adjust_layer();
            }
        }
        let current = widgets::visible();
        if current != self.cfg.borrow().widgets {
            self.cfg.borrow_mut().widgets = current;
            redraw(self.dock.get());
            let saved = self.cfg.borrow().save();
            if let Err(e) = saved {
                info(&e)
            }
        }
        let tick = self.tick.get().wrapping_add(1);
        self.tick.set(tick);
        if tick.is_multiple_of(40) {
            let mut now = zeroed();
            GetLocalTime(&mut now);
            if now.wHour == 0 && now.wMinute <= 1 {
                redraw(self.dock.get());
            }
        }
        #[cfg(not(feature = "lite"))]
        if let Some(m) = self.media.borrow().as_ref() {
            if tick.is_multiple_of(if self.cfg.borrow().mode == Mode::Full {
                2
            } else {
                4
            }) {
                m.send(media::Action::Refresh);
            }
            if m.changed() {
                redraw(self.top.get());
            }
        }
        let mut t = zeroed();
        GetLocalTime(&mut t);
        let now = format!(
            "{}月{}日  周{}  {:02}:{:02}",
            t.wMonth,
            t.wDay,
            ["日", "一", "二", "三", "四", "五", "六"][t.wDayOfWeek as usize],
            t.wHour,
            t.wMinute
        );
        if *self.clock.borrow() != now {
            self.clock.replace(now);
            redraw(self.top.get());
        }
    }
    unsafe fn show_panel(&self, page: Page) {
        let h = self.panel.get();
        self.page.set(page);
        self.hits.borrow_mut().retain(|v| v.0 != PANEL);
        ShowWindow(
            self.edit.get(),
            if page == Page::Controls {
                SW_HIDE
            } else {
                SW_SHOWNOACTIVATE
            },
        );
        SetWindowTextW(self.edit.get(), w!(""));
        self.filter();
        self.place();
        ShowWindow(h, SW_SHOW);
        SetForegroundWindow(h);
        SetFocus(if page == Page::Controls {
            h
        } else {
            self.edit.get()
        });
        redraw(h);
    }
    unsafe fn filter(&self) {
        let mut buf = [0; 128];
        let n = GetWindowTextW(self.edit.get(), buf.as_mut_ptr(), 128);
        let q = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        self.filtered.replace(apps::filter(&self.list.borrow(), &q));
        self.query.replace(q);
        self.active.set(0);
        redraw(self.panel.get());
    }
    unsafe fn key(&self, key: u16) -> bool {
        if self.page.get() == Page::Controls {
            if key == VK_ESCAPE {
                ShowWindow(self.panel.get(), SW_HIDE);
                return true;
            }
            return false;
        }
        let n = self.filtered.borrow().len();
        let i = self.active.get();
        match key {
            VK_ESCAPE => {
                ShowWindow(self.panel.get(), SW_HIDE);
            }
            VK_RETURN => {
                if let Some(index) = self.filtered.borrow().get(i) {
                    PostMessageW(self.top.get(), DISPATCH, 100 + *index, 0);
                }
            }
            VK_DOWN | VK_UP | VK_TAB if n > 0 => {
                self.active.set(if key == VK_UP {
                    (i + n - 1) % n
                } else {
                    (i + 1) % n
                });
                redraw(self.panel.get());
            }
            _ => return false,
        }
        true
    }
    unsafe fn shutdown(&self) {
        if self.exiting.replace(true) {
            return;
        }
        if let Some(tray) = self.hidden.take() {
            // A removed or read-only data directory must not prevent showing
            // the taskbar we took responsibility for in this process.
            if let Err(e) = taskbar::restore_owned(tray) {
                info(&format!("{e}\n请退出后使用恢复脚本。"))
            }
        }
        KillTimer(self.top.get(), 1);
        wallpaper::stop();
        widgets::close();
        #[cfg(not(feature = "lite"))]
        self.media.replace(None);
        for w in [self.panel.get(), self.dock.get(), self.top.get()] {
            if !w.is_null() {
                DestroyWindow(w);
            }
        }
        if !self.font.get().is_null() {
            DeleteObject(self.font.get());
        }
        PostQuitMessage(0);
    }
}
unsafe fn fullscreen() -> bool {
    let h = GetForegroundWindow();
    if h.is_null() || IsIconic(h) != 0 {
        return false;
    }
    let mut pid = 0;
    GetWindowThreadProcessId(h, &mut pid);
    if pid == GetCurrentProcessId() {
        return false;
    }
    let mut cls = [0; 96];
    let n = GetClassNameW(h, cls.as_mut_ptr(), 96);
    if matches!(
        String::from_utf16_lossy(&cls[..n.max(0) as usize]).as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    ) {
        return false;
    }
    let mut mi: MONITORINFO = zeroed();
    mi.cbSize = size_of::<MONITORINFO>() as u32;
    let mut r = zeroed();
    if GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi) == 0
        || GetWindowRect(h, &mut r) == 0
    {
        return false;
    }
    let m = mi.rcMonitor;
    r.left <= m.left
        && r.top <= m.top
        && r.right >= m.right
        && r.bottom >= m.bottom
        && (GetWindowLongW(h, GWL_STYLE) as u32 & WS_CAPTION) != WS_CAPTION
}
unsafe extern "system" fn wnd_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let kind = GetWindowLongPtrW(h, GWLP_USERDATA) as usize;
    if kind == 0 {
        return DefWindowProcW(h, msg, w, l);
    }
    let Some(a) = APP.with(|v| v.borrow().clone()) else {
        return DefWindowProcW(h, msg, w, l);
    };
    match msg {
        WM_DRAWITEM | WM_MEASUREITEM if IS_LITE && kind == TOP && menus::render(msg, l) => {
            return 1
        }
        WM_CTLCOLOREDIT if IS_LITE && kind == PANEL => {
            let dc = w as HDC;
            SetTextColor(dc, 0xffffff);
            SetBkColor(dc, 0x504340);
            SetDCBrushColor(dc, 0x504340);
            return GetStockObject(DC_BRUSH) as isize;
        }
        WM_ERASEBKGND => return 1,
        WM_PAINT => {
            a.hits.borrow_mut().retain(|v| v.0 != kind);
            Canvas::paint(h, a.dpi.get(), kind, |c| a.paint(c, kind));
        }
        WM_TIMER if kind == DOCK => {
            KillTimer(h, 2);
            redraw(h);
        }
        WM_TIMER if kind == TOP => a.timer(),
        WM_DPICHANGED | WM_DISPLAYCHANGE | WM_SETTINGCHANGE if kind == TOP => {
            if msg == WM_DPICHANGED {
                a.dpi.set((w as u16 as i32).max(96));
            }
            a.place();
        }
        WM_ACTIVATE if kind == PANEL && w as u16 == WA_INACTIVE as u16 => {
            ShowWindow(h, SW_HIDE);
        }
        WM_COMMAND if kind == PANEL && w & 0xffff == 7 && (w >> 16) as u32 == EN_CHANGE => {
            a.filter()
        }
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
            let (item, _) = a.at(kind, l);
            a.press.set(Some(Press {
                surface: kind,
                item,
                right: msg == WM_RBUTTONDOWN,
            }));
            SetCapture(h);
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            a.press.set(None);
            return DefWindowProcW(h, msg, w, l);
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            let (item, _) = a.at(kind, l);
            let prior = a.press.take();
            if GetCapture() == h {
                ReleaseCapture();
                let key = Press {
                    surface: kind,
                    item,
                    right: msg == WM_RBUTTONUP,
                };
                if let Some(id) = key.release(prior) {
                    PostMessageW(a.top.get(), DISPATCH, id, 0);
                }
            }
        }
        WM_MOUSEMOVE if kind == TOP => {
            let (id, _) = a.at(kind, l);
            let expand = matches!(id, 7 | 41..=43) && a.media_active();
            let button = if IS_LITE && matches!(id, 6 | 60..=65) {
                id
            } else {
                EMPTY
            };
            let changed = a.bar_hover.replace(button) != button;
            if a.expanded.replace(expand) != expand || changed {
                if expand || button != EMPTY {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: h,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut track);
                }
                redraw(h);
            }
        }
        0x02a3 if kind == TOP => {
            let highlighted = a.bar_hover.replace(EMPTY) != EMPTY;
            if a.expanded.replace(false) || highlighted {
                redraw(h);
            }
        }
        WM_MOUSEMOVE if kind == DOCK => {
            let (id, x) = a.at(kind, l);
            if a.hover.replace(id) != id
                || (!a.low()
                    && a.cfg.borrow().mode != Mode::Lite
                    && (x - a.hover_x.get()).abs() > 2)
            {
                a.hover_x.set(x);
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: h,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut track);
                redraw(h);
            }
        }
        0x02a3 if kind == DOCK => {
            a.hover.set(EMPTY);
            a.hover_x.set(-500);
            redraw(h);
        }
        DISPATCH => {
            if matches!(w,1..=13|26|41..=43|60..=65|100..=123|208..=223|400..=429|501..=505|600..=623)
                && !a.busy.replace(true)
            {
                let result = if IS_LITE && (501..=623).contains(&w) {
                    a.context(w - 500)
                } else if (400..=429).contains(&w) {
                    a.control_action(w - 400)
                } else {
                    a.command(w)
                };
                if let Err(e) = result {
                    info(&e)
                }
                a.busy.set(false);
            }
        }
        WM_KEYDOWN if kind == PANEL && w as u16 == VK_ESCAPE => {
            ShowWindow(h, SW_HIDE);
        }
        WM_CLOSE if kind == PANEL => {
            ShowWindow(h, SW_HIDE);
        }
        WM_CLOSE => a.shutdown(),
        WM_QUERYENDSESSION => return 1,
        WM_ENDSESSION if w != 0 => a.shutdown(),
        _ => return DefWindowProcW(h, msg, w, l),
    }
    0
}
unsafe fn run() -> Result<(), String> {
    taskbar::restore_pending()?;
    let cfg = Settings::load()?;
    let a = Rc::new(App::new(cfg, apps::entries()?));
    APP.with(|v| v.replace(Some(a.clone())));
    if let Err(error) = a.create() {
        a.shutdown();
        APP.with(|v| v.replace(None));
        return Err(error);
    }
    let mut msg: MSG = zeroed();
    loop {
        let status = GetMessageW(&mut msg, null_mut(), 0, 0);
        if status <= 0 {
            a.shutdown();
            break;
        }
        if msg.hwnd == a.edit.get() && msg.message == WM_KEYDOWN && a.key(msg.wParam as u16) {
            continue;
        }
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    APP.with(|v| v.replace(None));
    Ok(())
}
fn main() -> std::process::ExitCode {
    use std::process::ExitCode;
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let arg = std::env::args_os().nth(1);
        if arg.as_deref() == Some(std::ffi::OsStr::new("--recover")) {
            if let Err(e) = taskbar::recover() {
                info(&e);
                return ExitCode::FAILURE;
            }
            info("已确认 Windows 主任务栏可见。");
            return ExitCode::SUCCESS;
        }
        if arg.as_deref() == Some(std::ffi::OsStr::new("--quit")) {
            let h = FindWindowW(CLASS, w!("菜单栏"));
            if h.is_null() {
                info("未找到正在运行的桌面程序。若任务栏异常，请用恢复入口。");
                return ExitCode::FAILURE;
            }
            if confirm(
                "退出本会话中的桌面程序并尝试恢复由它隐藏的主任务栏？\n组件中未保存的输入将丢失。",
            ) && (FindWindowW(CLASS, w!("菜单栏")) != h || PostMessageW(h, WM_CLOSE, 0, 0) == 0)
            {
                info("退出请求未送达。请从控制中心退出。");
                return ExitCode::FAILURE;
            }
            return ExitCode::SUCCESS;
        }
        if arg.is_some() {
            info("不支持此参数。请直接启动，或使用 --quit / --recover。");
            return ExitCode::FAILURE;
        }
        let m = CreateMutexW(null(), 0, w!("Local\\DawnIsle.Native.v1"));
        if m.is_null() || GetLastError() == ERROR_ALREADY_EXISTS {
            if !m.is_null() {
                CloseHandle(m);
            }
            info("桌面程序正在运行或无法取得单实例锁。请从菜单栏正常退出后再试。");
            return ExitCode::FAILURE;
        }
        let com = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) >= 0;
        let result = storage::init().and_then(|_| run());
        if com {
            CoUninitialize();
        }
        CloseHandle(m);
        if let Err(s) = result {
            info(&s);
            ExitCode::FAILURE
        } else {
            ExitCode::SUCCESS
        }
    }
}

#[cfg(test)]
mod press_tests {
    use super::*;
    #[test]
    fn only_dispatch_after_matching_press() {
        let widget = Press {
            surface: DOCK,
            item: 4,
            right: false,
        };
        assert_eq!(widget.release(None), None);
        assert_eq!(widget.release(Some(widget)), Some(4));
        for other in [
            Press {
                surface: TOP,
                ..widget
            },
            Press { item: 2, ..widget },
            Press {
                right: true,
                ..widget
            },
        ] {
            assert_eq!(widget.release(Some(other)), None);
        }
        let pin = Press {
            surface: PANEL,
            item: 108,
            right: true,
        };
        assert_eq!(pin.release(Some(pin)), Some(208));
    }
}
