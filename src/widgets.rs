//! On-demand desktop panel. All UI calls run on the application's message thread.
use crate::storage;
use std::{
    cell::RefCell,
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{LibraryLoader::GetModuleHandleW, SystemInformation::*, Threading::GetSystemTimes},
    UI::{
        HiDpi::GetDpiForWindow,
        Input::KeyboardAndMouse::*,
        Shell::{DefSubclassProc, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

const FILE: &str = "Data/widgets.txt";
const MAX_TASKS: usize = 120;
const PER_PAGE: usize = 5;
const WIDTH: i32 = if crate::IS_LITE { 342 } else { 340 };
const HEIGHT: i32 = if crate::IS_LITE { 342 } else { 484 };
const KEY_ACTION: u32 = WM_APP + 64;
const TIMER: usize = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Day(i32, i32, i32);
impl Day {
    fn today() -> Self {
        unsafe {
            let mut st = zeroed();
            GetLocalTime(&mut st);
            Day(st.wYear.into(), st.wMonth.into(), st.wDay.into())
        }
    }
    fn parse(input: &str) -> Option<Self> {
        let fields: Vec<_> = input.trim().split('-').collect();
        if fields.len() != 3
            || fields[0].len() != 4
            || fields
                .iter()
                .any(|f| !f.bytes().all(|c| c.is_ascii_digit()))
            || fields[1].len() > 2
            || fields[2].len() > 2
        {
            return None;
        }
        let day = Day(
            fields[0].parse().ok()?,
            fields[1].parse().ok()?,
            fields[2].parse().ok()?,
        );
        ((1601..=9999).contains(&day.0) && (1..=day.month_days()).contains(&day.2)).then_some(day)
    }
    fn month_days(self) -> i32 {
        match self.1 {
            2 if self.0 % 400 == 0 || (self.0 % 4 == 0 && self.0 % 100 != 0) => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            _ => 0,
        }
    }
    /// Zero is Monday 0001-01-01 in the proleptic Gregorian calendar.
    fn ordinal(self) -> i32 {
        let n = self.0 - 1;
        n * 365 + n / 4 - n / 100
            + n / 400
            + (1..self.1)
                .map(|m| Day(self.0, m, 1).month_days())
                .sum::<i32>()
            + self.2
            - 1
    }
    fn month(self, offset: i32) -> Self {
        let n = (self.0 * 12 + self.1 - 1 + offset).clamp(1601 * 12, 9999 * 12 + 11);
        Day(n / 12, n % 12 + 1, 1)
    }
    fn iso(self) -> String {
        format!("{:04}-{:02}-{:02}", self.0, self.1, self.2)
    }
    fn distance(self, today: Day) -> String {
        match self.ordinal() - today.ordinal() {
            0 => "就是今天".into(),
            d if d < 0 => format!("已过 {} 天", -d),
            d => format!("还有 {d} 天"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Entries {
    tasks: Vec<(bool, String)>,
    deadline: Option<(Day, String)>,
}
fn valid(value: &str) -> bool {
    !value.trim().is_empty()
        && value.encode_utf16().count() <= 80
        && !value.chars().any(char::is_control)
}
impl Entries {
    fn parse(value: &str) -> Option<Self> {
        let mut data = Entries::default();
        if value.is_empty() {
            return Some(data);
        }
        let mut rows = value.lines();
        if rows.next() != Some("DawnIsleWidgets1") {
            return None;
        }
        for line in rows {
            let mut parts = line.splitn(3, '\t');
            let (kind, field, name) = (parts.next()?, parts.next()?, parts.next()?);
            if !valid(name) {
                return None;
            }
            match kind {
                "D" if data.deadline.is_none() => {
                    data.deadline = Some((Day::parse(field)?, name.into()))
                }
                "T" if data.tasks.len() < MAX_TASKS && matches!(field, "0" | "1") => {
                    data.tasks.push((field == "1", name.into()))
                }
                _ => return None,
            }
        }
        Some(data)
    }
    fn serialize(&self) -> String {
        let mut out = "DawnIsleWidgets1\n".to_owned();
        if let Some((d, name)) = &self.deadline {
            out.push_str(&format!("D\t{}\t{name}\n", d.iso()));
        }
        for (done, name) in &self.tasks {
            out.push_str(&format!("T\t{}\t{name}\n", *done as u8));
        }
        out
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Edit {
    Task(usize),
    Deadline,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Calendar,
    Tasks,
    Countdown,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Hide,
    Tab(Tab),
    Month(i32),
    Flip(i32),
    Toggle(usize),
    Edit(Edit),
    Save,
    Cancel,
    Delete,
}
struct Panel {
    hwnd: HWND,
    scale: f32,
    corner: usize,
    active: bool,
    over_system: bool,
    pressed: Option<Action>,
    game: bool,
    tab: Tab,
    calendar: Option<Day>,
    entries: Entries,
    read_error: bool,
    page: usize,
    note: &'static str,
    editing: Option<Edit>,
    inputs: [HWND; 2],
    font: HFONT,
    hits: Vec<(RECT, Action)>,
    cpu: Option<u32>,
    previous: Option<(u64, u64)>,
    ram: Option<u32>,
}
impl Default for Panel {
    fn default() -> Self {
        Self {
            hwnd: null_mut(),
            scale: 1.,
            corner: 1,
            active: false,
            over_system: false,
            pressed: None,
            game: false,
            tab: Tab::Calendar,
            calendar: None,
            entries: Entries::default(),
            read_error: false,
            page: 0,
            note: "",
            editing: None,
            inputs: [null_mut(); 2],
            font: null_mut(),
            hits: vec![],
            cpu: None,
            previous: None,
            ram: None,
        }
    }
}
thread_local! { static STATE:RefCell<Panel> = RefCell::new(Panel::default()); }
fn state<T>(f: impl FnOnce(&mut Panel) -> T) -> T {
    STATE.with(|s| f(&mut s.borrow_mut()))
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
fn px(s: f32, v: i32) -> i32 {
    (s * v as f32).round() as i32
}

impl Panel {
    fn action_at(&self, lp: LPARAM) -> Option<Action> {
        let (x, y) = (lp as i16 as i32, (lp >> 16) as i16 as i32);
        self.hits.iter().find_map(|(r, a)| {
            (x >= r.left && x < r.right && y >= r.top && y < r.bottom).then_some(*a)
        })
    }
    fn sample(&mut self) {
        unsafe {
            let mut mem: MEMORYSTATUSEX = zeroed();
            mem.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            self.ram = (GlobalMemoryStatusEx(&mut mem) != 0).then_some(mem.dwMemoryLoad);
            let (mut idle, mut kernel, mut user) = (zeroed(), zeroed(), zeroed());
            self.cpu = None;
            if GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0 {
                let ticks =
                    |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) + u64::from(t.dwLowDateTime);
                let (idle, total) = (ticks(idle), ticks(kernel) + ticks(user));
                if let Some((i, t)) = self.previous {
                    let Some(dt) = total.checked_sub(t) else {
                        self.previous = None;
                        return;
                    };
                    if dt > 0 && idle >= i {
                        self.cpu = Some(
                            ((dt.saturating_sub(idle - i) as f64 * 100.) / dt as f64).round()
                                as u32,
                        );
                    }
                }
                self.previous = Some((idle, total));
            } else {
                self.previous = None;
            }
        }
    }
    /// Commit to storage before reflecting changes on screen.
    fn commit(&mut self, data: Entries) -> bool {
        if self.read_error {
            self.note = "数据无法读取，已禁止覆盖";
            return false;
        }
        if crate::IS_LITE || storage::write(FILE, &data.serialize()).is_err() {
            self.note = "写入失败，请检查目录及写入权限";
            return false;
        }
        self.entries = data;
        self.page = self
            .page
            .min(self.entries.tasks.len().saturating_sub(1) / PER_PAGE);
        true
    }
}

// Colors are written as RGB literals and translated to Win32 COLORREF here.
fn rgb(hex: u32) -> COLORREF {
    hex.swap_bytes() >> 8
}
const INK: u32 = 0xf2f6ff;
const MUTED: u32 = 0xbfcee6;
const TEAL: u32 = 0x82e7d7;
const PALE: u32 = 0x244458;
const SOFT: u32 = 0x2b3d5b;
const SURFACE: u32 = 0x17243a;
const RED: u32 = 0xffafae;
fn font(scale: f32, size: i32, weight: i32) -> HFONT {
    unsafe {
        CreateFontW(
            -px(scale, size),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET as _,
            0,
            0,
            if crate::IS_LITE {
                ANTIALIASED_QUALITY
            } else {
                CLEARTYPE_QUALITY
            } as _,
            0,
            wide("Microsoft YaHei UI").as_ptr(),
        )
    }
}
struct Canvas {
    dc: HDC,
    s: f32,
    hits: Vec<(RECT, Action)>,
    fonts: Vec<(i32, i32, HFONT)>,
}
impl Drop for Canvas {
    fn drop(&mut self) {
        for (_, _, h) in &self.fonts {
            unsafe {
                DeleteObject(*h);
            }
        }
    }
}
impl Canvas {
    fn rect(&self, x: i32, y: i32, w: i32, h: i32) -> RECT {
        RECT {
            left: px(self.s, x),
            top: px(self.s, y),
            right: px(self.s, x + w),
            bottom: px(self.s, y + h),
        }
    }
    fn fill(&self, x: i32, y: i32, w: i32, h: i32, r: i32, color: u32) {
        if w <= 0 || h <= 0 {
            return;
        }
        let rect = self.rect(x, y, w, h);
        unsafe {
            let b = CreateSolidBrush(rgb(color));
            if r == 0 {
                FillRect(self.dc, &rect, b);
                DeleteObject(b);
                return;
            }
            let old = SelectObject(self.dc, b);
            let pen = SelectObject(self.dc, GetStockObject(NULL_PEN));
            RoundRect(
                self.dc,
                rect.left,
                rect.top,
                rect.right + 1,
                rect.bottom + 1,
                px(self.s, r * 2),
                px(self.s, r * 2),
            );
            SelectObject(self.dc, pen);
            SelectObject(self.dc, old);
            DeleteObject(b);
        }
    }
    fn text(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        label: &str,
        size: i32,
        weight: i32,
        color: u32,
        align: u32,
    ) {
        let mut rect = self.rect(x, y, w, h);
        let hf = if let Some((_, _, hf)) = self
            .fonts
            .iter()
            .find(|(a, b, _)| *a == size && *b == weight)
        {
            *hf
        } else {
            let hf = font(self.s, size, weight);
            self.fonts.push((size, weight, hf));
            hf
        };
        unsafe {
            let old = SelectObject(self.dc, hf);
            SetTextColor(self.dc, rgb(color));
            let mut value = wide(label);
            DrawTextW(
                self.dc,
                value.as_mut_ptr(),
                -1,
                &mut rect,
                align | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            SelectObject(self.dc, old);
        }
    }
    fn hit(&mut self, x: i32, y: i32, w: i32, h: i32, action: Action) {
        self.hits.push((self.rect(x, y, w, h), action));
    }
    fn button(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        label: &str,
        bg: u32,
        fg: u32,
        action: Action,
    ) {
        self.fill(x, y, w, h, 9, bg);
        self.text(x, y, w, h, label, 14, 600, fg, DT_CENTER);
        self.hit(x, y, w, h, action);
    }
    fn header(&mut self, p: &Panel, today: Day, hour: u16, minute: u16) {
        self.text(
            19,
            6,
            121,
            55,
            &format!("{hour:02}:{minute:02}"),
            38,
            600,
            INK,
            DT_LEFT,
        );
        let weekday = ["一", "二", "三", "四", "五", "六", "日"][(today.ordinal() % 7) as usize];
        self.text(
            141,
            13,
            148,
            21,
            &format!("{}月{}日", today.1, today.2),
            15,
            600,
            INK,
            DT_LEFT,
        );
        self.text(
            141,
            35,
            148,
            18,
            &format!("星期{weekday}"),
            13,
            400,
            MUTED,
            DT_LEFT,
        );
        self.button(291, 17, 32, 30, "×", SOFT, MUTED, Action::Hide);
        for (x, label, value, color) in
            [(18, "处理器", p.cpu, TEAL), (176, "内存", p.ram, 0x80aeff)]
        {
            self.fill(x, 67, 146, 51, 11, 0x213451);
            self.text(x + 11, 72, 74, 23, label, 13, 400, MUTED, DT_LEFT);
            self.text(
                x + 80,
                72,
                54,
                23,
                &value.map(|v| format!("{v}%")).unwrap_or_else(|| "—".into()),
                14,
                600,
                INK,
                DT_RIGHT,
            );
            self.fill(x + 11, 101, 124, 5, 3, 0x42536a);
            if let Some(v) = value {
                self.fill(x + 11, 101, (v.min(100) * 124 / 100) as i32, 5, 3, color);
            }
        }
        self.fill(18, 130, 304, 37, 11, SOFT);
        if crate::IS_LITE {
            self.text(18, 130, 304, 37, "月历", 15, 600, INK, DT_CENTER);
            return;
        }
        if p.editing.is_some() {
            self.text(
                18,
                130,
                304,
                37,
                "正在编辑 · 保存或取消后可切换",
                14,
                600,
                MUTED,
                DT_CENTER,
            );
            return;
        }
        for (x, label, tab) in [
            (21, "日历", Tab::Calendar),
            (121, "待办", Tab::Tasks),
            (221, "倒数日", Tab::Countdown),
        ] {
            let on = tab == p.tab;
            if on {
                self.fill(x, 133, 98, 31, 9, SURFACE);
            }
            self.text(
                x,
                133,
                98,
                31,
                label,
                14,
                600,
                if on { TEAL } else { MUTED },
                DT_CENTER,
            );
            self.hit(x, 130, 98, 37, Action::Tab(tab));
        }
    }
    fn calendar(&mut self, p: &Panel, today: Day) {
        let day = p.calendar.unwrap_or(today).month(0);
        self.text(
            23,
            176,
            158,
            32,
            &format!("{} 年 {} 月", day.0, day.1),
            17,
            600,
            INK,
            DT_LEFT,
        );
        self.button(182, 177, 34, 29, "‹", SOFT, INK, Action::Month(-1));
        self.button(221, 177, 58, 29, "本月", PALE, TEAL, Action::Month(0));
        self.button(284, 177, 34, 29, "›", SOFT, INK, Action::Month(1));
        for (i, label) in ["一", "二", "三", "四", "五", "六", "日"]
            .iter()
            .enumerate()
        {
            self.text(
                23 + i as i32 * 42,
                211,
                42,
                24,
                label,
                13,
                400,
                MUTED,
                DT_CENTER,
            );
        }
        let start = day.ordinal() % 7;
        for num in 1..=day.month_days() {
            let i = start + num - 1;
            let (x, y) = (23 + i % 7 * 42, 237 + i / 7 * 29);
            let is_today = Day(day.0, day.1, num) == today;
            if is_today {
                self.fill(x + 7, y, 28, 28, 14, TEAL);
            }
            self.text(
                x,
                y,
                42,
                28,
                &num.to_string(),
                14,
                if is_today { 600 } else { 400 },
                if is_today {
                    SURFACE
                } else if i % 7 >= 5 {
                    TEAL
                } else {
                    INK
                },
                DT_CENTER,
            );
        }
        self.fill(18, 422, 304, 45, 11, PALE);
        if crate::IS_LITE {
            self.button(18, 422, 304, 45, "回到今天", PALE, TEAL, Action::Month(0));
            return;
        }
        if let Some((d, name)) = &p.entries.deadline {
            self.text(30, 422, 154, 45, name, 14, 600, TEAL, DT_LEFT);
            self.text(
                185,
                422,
                125,
                45,
                &d.distance(today),
                14,
                600,
                TEAL,
                DT_RIGHT,
            );
        } else {
            self.text(18, 422, 304, 45, "＋  设置倒数日", 14, 600, TEAL, DT_CENTER);
        }
        self.hit(18, 422, 304, 45, Action::Tab(Tab::Countdown));
    }
    fn tasks(&mut self, p: &Panel) {
        let tasks = &p.entries.tasks;
        let left = tasks.iter().filter(|t| !t.0).count();
        self.text(
            20,
            179,
            163,
            32,
            &format!("{left} 项待完成"),
            16,
            600,
            INK,
            DT_LEFT,
        );
        if tasks.len() < MAX_TASKS {
            self.button(
                211,
                179,
                110,
                32,
                "＋ 新增待办",
                TEAL,
                SURFACE,
                Action::Edit(Edit::Task(tasks.len())),
            );
        }
        if tasks.is_empty() {
            self.text(
                18,
                275,
                304,
                37,
                "今天有些什么安排？",
                17,
                600,
                INK,
                DT_CENTER,
            );
            self.text(
                18,
                315,
                304,
                30,
                "新增一条待办，完成后勾选",
                14,
                400,
                MUTED,
                DT_CENTER,
            );
            return;
        }
        for (i, (done, name)) in tasks
            .iter()
            .enumerate()
            .skip(p.page * PER_PAGE)
            .take(PER_PAGE)
        {
            let y = 218 + (i % PER_PAGE) as i32 * 37;
            self.fill(25, y + 8, 21, 21, 6, if *done { TEAL } else { 0x9bafb7 });
            if *done {
                self.text(25, y + 8, 21, 21, "✓", 14, 600, SURFACE, DT_CENTER);
            } else {
                self.fill(27, y + 10, 17, 17, 4, SURFACE);
            }
            self.hit(18, y, 36, 37, Action::Toggle(i));
            self.text(
                56,
                y,
                262,
                37,
                name,
                15,
                400,
                if *done { MUTED } else { INK },
                DT_LEFT,
            );
            self.hit(54, y, 268, 37, Action::Edit(Edit::Task(i)));
            self.fill(55, y + 36, 265, 1, 0, SOFT);
        }
        if p.page > 0 {
            self.button(20, 412, 70, 29, "上一页", SOFT, INK, Action::Flip(-1));
        }
        if (p.page + 1) * PER_PAGE < tasks.len() {
            self.button(250, 412, 70, 29, "下一页", SOFT, INK, Action::Flip(1));
        }
        self.text(
            92,
            412,
            156,
            29,
            &format!("{} / {}", p.page + 1, tasks.len().div_ceil(PER_PAGE)),
            14,
            400,
            MUTED,
            DT_CENTER,
        );
        self.text(
            18,
            446,
            304,
            24,
            "点击事项文字可编辑或删除",
            13,
            400,
            MUTED,
            DT_CENTER,
        );
    }
    fn countdown(&mut self, p: &Panel, today: Day) {
        self.fill(18, 185, 304, 207, 15, PALE);
        let exists = if let Some((d, name)) = &p.entries.deadline {
            self.text(30, 214, 280, 39, name, 18, 600, INK, DT_CENTER);
            self.text(
                28,
                256,
                284,
                64,
                &d.distance(today),
                31,
                600,
                TEAL,
                DT_CENTER,
            );
            self.text(30, 317, 280, 36, &d.iso(), 16, 400, MUTED, DT_CENTER);
            true
        } else {
            self.text(28, 247, 284, 40, "记下重要的日子", 20, 600, INK, DT_CENTER);
            self.text(
                28,
                290,
                284,
                30,
                "在月历下方查看剩余天数",
                14,
                400,
                MUTED,
                DT_CENTER,
            );
            false
        };
        self.button(
            18,
            408,
            304,
            42,
            if exists {
                "编辑倒数日"
            } else {
                "设置倒数日"
            },
            TEAL,
            SURFACE,
            Action::Edit(Edit::Deadline),
        );
    }
    fn editor(&mut self, p: &Panel, editing: Edit) {
        let (label, exists) = match editing {
            Edit::Task(i) => ("待办内容", i < p.entries.tasks.len()),
            Edit::Deadline => ("倒数日名称", p.entries.deadline.is_some()),
        };
        self.text(22, 186, 290, 27, label, 15, 600, INK, DT_LEFT);
        if editing == Edit::Deadline {
            self.text(
                22,
                270,
                290,
                27,
                "目标日期（年-月-日）",
                15,
                600,
                INK,
                DT_LEFT,
            );
        } else {
            self.text(
                22,
                270,
                290,
                27,
                "仅保存在本地，最多 80 个字符",
                14,
                400,
                MUTED,
                DT_LEFT,
            );
        }
        if exists {
            self.button(20, 397, 70, 38, "删除", 0x543649, RED, Action::Delete);
        }
        self.button(125, 397, 90, 38, "取消", SOFT, INK, Action::Cancel);
        self.button(226, 397, 94, 38, "保存", TEAL, SURFACE, Action::Save);
    }

    fn cards(&mut self, p: &Panel, today: Day, st: &SYSTEMTIME) {
        let white = 0xffffff;
        let soft = 0xd6e4ff;
        for (x, y) in [(0, 0), (178, 0), (0, 178), (178, 178)] {
            self.fill(x, y, 164, 164, 26, 0x9eafe2);
            self.fill(x + 1, y + 1, 162, 162, 25, 0x465790);
            self.fill(x + 2, y + 2, 160, 160, 24, 0x243469);
            self.fill(x + 3, y + 3, 158, 158, 23, 0x1f2e62);
        }
        self.fill(12, 12, 140, 140, 70, 0xfafaff);
        let point = |angle: f32, r: f32| {
            let a = std::f32::consts::TAU * angle;
            (
                (82. + a.sin() * r).round() as i32,
                (82. - a.cos() * r).round() as i32,
            )
        };
        for i in 1..=60 {
            let (x, y) = point(i as f32 / 60., 65.);
            if i % 5 == 0 {
                let (tx, ty) = point(i as f32 / 60., 52.);
                self.text(
                    tx - 12,
                    ty - 10,
                    24,
                    20,
                    &(i / 5).to_string(),
                    14,
                    600,
                    0x17171e,
                    DT_CENTER,
                );
                self.fill(x - 1, y - 1, 2, 2, 1, 0x20232b);
            } else {
                self.fill(x, y, 1, 1, 0, 0xa3a5b1)
            }
        }
        let minute = st.wMinute as f32 / 60.;
        for (a, r, sz) in [((st.wHour as f32 + minute) / 12., 35., 5), (minute, 55., 3)] {
            let (x, y) = point(a, r);
            unsafe {
                let pen = CreatePen(PS_SOLID, px(self.s, sz), rgb(0x181921));
                let old = SelectObject(self.dc, pen);
                MoveToEx(self.dc, px(self.s, 82), px(self.s, 82), null_mut());
                LineTo(self.dc, px(self.s, x), px(self.s, y));
                SelectObject(self.dc, old);
                DeleteObject(pen);
            }
        }
        self.fill(78, 78, 8, 8, 4, 0xf69212);
        let day = [
            "星期日",
            "星期一",
            "星期二",
            "星期三",
            "星期四",
            "星期五",
            "星期六",
        ][st.wDayOfWeek as usize];
        self.text(195, 12, 121, 23, day, 14, 600, 0xff7166, DT_LEFT);
        self.text(
            190,
            30,
            138,
            83,
            &today.2.to_string(),
            68,
            400,
            white,
            DT_LEFT,
        );
        self.text(
            195,
            120,
            135,
            27,
            &format!("{}年{}月", today.0, today.1),
            15,
            500,
            soft,
            DT_LEFT,
        );
        self.hit(178, 0, 164, 164, Action::Month(0));
        let m = p.calendar.unwrap_or(today).month(0);
        self.text(
            28,
            187,
            108,
            23,
            &format!("{}年{}月", m.0, m.1),
            12,
            600,
            white,
            DT_CENTER,
        );
        for (x, s, a) in [(4, "‹", -1), (134, "›", 1)] {
            self.text(x, 184, 26, 28, s, 20, 500, soft, DT_CENTER);
            self.hit(x, 180, 26, 34, Action::Month(a));
        }
        self.hit(30, 180, 104, 34, Action::Month(0));
        for (i, label) in ["一", "二", "三", "四", "五", "六", "日"]
            .iter()
            .enumerate()
        {
            self.text(
                12 + i as i32 * 20,
                211,
                20,
                17,
                label,
                10,
                500,
                soft,
                DT_CENTER,
            );
        }
        for d in 1..=m.month_days() {
            let k = m.ordinal() % 7 + d - 1;
            let (x, y) = (12 + (k % 7) * 20, 228 + k / 7 * 17);
            let now = Day(m.0, m.1, d) == today;
            if now {
                self.fill(x + 2, y, 16, 16, 8, 0xff534e);
            }
            self.text(
                x,
                y,
                20,
                17,
                &d.to_string(),
                11,
                if now { 700 } else { 400 },
                if k % 7 >= 5 && !now { soft } else { white },
                DT_CENTER,
            );
        }
        self.text(195, 190, 116, 26, "系统", 15, 600, white, DT_LEFT);
        if p.over_system {
            self.fill(308, 192, 20, 20, 10, 0x54648a);
            self.text(305, 189, 26, 24, "×", 15, 400, white, DT_CENTER);
            self.hit(302, 187, 34, 32, Action::Hide);
        }
        for (y, label, value, color) in [
            (222, "处理器", p.cpu, 0x409eff),
            (274, "内存", p.ram, 0xbd82ff),
        ] {
            self.text(195, y, 66, 22, label, 13, 400, white, DT_LEFT);
            self.text(
                265,
                y,
                59,
                22,
                &value.map(|v| format!("{v}%")).unwrap_or("—".into()),
                13,
                600,
                white,
                DT_RIGHT,
            );
            self.fill(195, y + 26, 129, 7, 4, 0x455684);
            if let Some(v) = value {
                self.fill(195, y + 26, 129 * v.min(100) as i32 / 100, 7, 4, color);
            }
        }
    }

    fn draw(&mut self, p: &mut Panel) {
        let mut st: SYSTEMTIME = unsafe { zeroed() };
        unsafe {
            GetLocalTime(&mut st);
            SetBkMode(self.dc, TRANSPARENT as _);
        }
        let today = Day(st.wYear.into(), st.wMonth.into(), st.wDay.into());
        if crate::IS_LITE {
            self.cards(p, today, &st);
            p.hits = std::mem::take(&mut self.hits);
            return;
        }
        self.fill(0, 0, WIDTH, HEIGHT, 0, SURFACE);
        self.header(p, today, st.wHour, st.wMinute);
        if let Some(edit) = p.editing {
            self.editor(p, edit)
        } else {
            match p.tab {
                Tab::Calendar => self.calendar(p, today),
                Tab::Tasks => self.tasks(p),
                Tab::Countdown => self.countdown(p, today),
            }
        }
        if p.read_error || !p.note.is_empty() {
            self.fill(18, 439, 304, 35, 8, 0x493143);
            self.text(
                18,
                439,
                304,
                35,
                if p.read_error {
                    "组件数据损坏或读取失败，已禁止覆盖"
                } else {
                    p.note
                },
                13,
                600,
                RED,
                DT_CENTER,
            );
        }
        p.hits = std::mem::take(&mut self.hits);
    }
}

unsafe fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let target = BeginPaint(hwnd, &mut ps);
    if target.is_null() {
        return;
    }
    let mut rect = zeroed();
    GetClientRect(hwnd, &mut rect);
    let (w, h) = (rect.right, rect.bottom);
    let dc = CreateCompatibleDC(target);
    let bmp = CreateCompatibleBitmap(target, w, h);
    let buffered = !dc.is_null() && !bmp.is_null();
    let old = if buffered {
        SelectObject(dc, bmp)
    } else {
        null_mut()
    };
    state(|p| {
        let mut canvas = Canvas {
            dc: if buffered { dc } else { target },
            s: p.scale,
            hits: vec![],
            fonts: vec![],
        };
        canvas.draw(p);
    });
    if buffered {
        BitBlt(target, 0, 0, w, h, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old);
    }
    if !bmp.is_null() {
        DeleteObject(bmp);
    }
    if !dc.is_null() {
        DeleteDC(dc);
    }
    EndPaint(hwnd, &ps);
}

unsafe extern "system" fn input_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    parent: usize,
) -> LRESULT {
    if matches!(wp as u16, VK_ESCAPE | VK_RETURN | VK_TAB) {
        if msg == WM_KEYDOWN {
            PostMessageW(parent as HWND, KEY_ACTION, wp, 0);
            return 0;
        }
        if msg == WM_CHAR {
            return 0;
        }
    }
    DefSubclassProc(hwnd, msg, wp, lp)
}

unsafe fn place_inputs() {
    let (s, inputs, old) = state(|p| (p.scale, p.inputs, p.font));
    if inputs[0].is_null() {
        return;
    }
    let hf = font(s, 16, 400);
    for (i, h) in inputs.into_iter().enumerate() {
        if h.is_null() {
            continue;
        }
        SendMessageW(h, WM_SETFONT, hf as usize, 1);
        MoveWindow(
            h,
            px(s, 20),
            px(s, 218 + 84 * i as i32),
            px(s, 300),
            px(s, 36),
            1,
        );
    }
    state(|p| p.font = hf);
    if !old.is_null() {
        DeleteObject(old);
    }
}
unsafe fn end_edit() {
    let (inputs, hf) = state(|p| {
        p.editing = None;
        let fields = (p.inputs, p.font);
        p.inputs = [null_mut(); 2];
        p.font = null_mut();
        fields
    });
    for h in inputs {
        if !h.is_null() {
            DestroyWindow(h);
        }
    }
    if !hf.is_null() {
        DeleteObject(hf);
    }
}
unsafe fn begin_edit(hwnd: HWND, edit: Edit) {
    let mut fields = state(|p| match edit {
        Edit::Task(i) => vec![p
            .entries
            .tasks
            .get(i)
            .map(|t| t.1.clone())
            .unwrap_or_default()],
        Edit::Deadline => {
            let (date, title) = p
                .entries
                .deadline
                .clone()
                .unwrap_or_else(|| (Day::today(), String::new()));
            vec![title, date.iso()]
        }
    });
    state(|p| p.editing = Some(edit));
    for (i, value) in fields.drain(..).enumerate() {
        let h = CreateWindowExW(
            WS_EX_CLIENTEDGE,
            wide("EDIT").as_ptr(),
            wide(&value).as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_AUTOHSCROLL as u32,
            0,
            0,
            0,
            0,
            hwnd,
            (20 + i) as HMENU,
            GetModuleHandleW(null()),
            null(),
        );
        if h.is_null() {
            end_edit();
            state(|p| p.note = "无法创建输入框");
            return;
        }
        state(|p| p.inputs[i] = h);
        SendMessageW(h, 0x00c5, if i == 0 { 80 } else { 10 }, 0); // EM_SETLIMITTEXT
        SetWindowSubclass(h, Some(input_proc), 1, hwnd as usize);
    }
    place_inputs();
    let first = state(|p| p.inputs[0]);
    SetFocus(first);
    SendMessageW(first, 0x00b1, 0, -1); // EM_SETSEL
}
unsafe fn read_field(h: HWND) -> String {
    let mut buf = [0u16; 82];
    let n = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
    String::from_utf16_lossy(&buf[..n as usize])
        .trim()
        .to_owned()
}
unsafe fn update_entry(hwnd: HWND, delete: bool) {
    let (editing, fields, mut entries) = state(|p| (p.editing, p.inputs, p.entries.clone()));
    let Some(edit) = editing else { return };
    let mut page = None;
    if delete {
        if MessageBoxW(
            hwnd,
            wide("确定删除这一项吗？").as_ptr(),
            wide("小组件").as_ptr(),
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
        ) != IDYES
        {
            return;
        }
        match edit {
            Edit::Deadline => entries.deadline = None,
            Edit::Task(i) if i < entries.tasks.len() => {
                entries.tasks.remove(i);
            }
            _ => return,
        }
    } else {
        let name = read_field(fields[0]);
        if !valid(&name) {
            state(|p| p.note = "请填写名称，不能含制表符或换行");
            return;
        }
        match edit {
            Edit::Deadline => {
                let Some(date) = Day::parse(&read_field(fields[1])) else {
                    state(|p| p.note = "请输入有效日期，如 2030-01-15");
                    return;
                };
                entries.deadline = Some((date, name));
            }
            Edit::Task(i) if i < entries.tasks.len() => entries.tasks[i].1 = name,
            Edit::Task(i) if i == entries.tasks.len() && i < MAX_TASKS => {
                entries.tasks.push((false, name));
                page = Some(i / PER_PAGE);
            }
            _ => return,
        }
    }
    if state(|p| p.commit(entries)) {
        if let Some(n) = page {
            state(|p| p.page = n);
        }
        end_edit();
    }
}
unsafe fn act(hwnd: HWND, action: Action) {
    state(|p| {
        p.note = "";
        p.hits.clear();
    });
    match action {
        Action::Hide => {
            show(false);
            return;
        }
        Action::Edit(e) => begin_edit(hwnd, e),
        Action::Save => update_entry(hwnd, false),
        Action::Delete => update_entry(hwnd, true),
        Action::Cancel => end_edit(),
        Action::Tab(t) => state(|p| p.tab = t),
        Action::Month(n) => state(|p| {
            p.calendar = if n == 0 {
                None
            } else {
                Some(p.calendar.unwrap_or_else(Day::today).month(n))
            }
        }),
        Action::Flip(n) => state(|p| p.page = (p.page as i32 + n).max(0) as usize),
        Action::Toggle(i) => state(|p| {
            let mut data = p.entries.clone();
            if let Some((done, _)) = data.tasks.get_mut(i) {
                *done = !*done;
                p.commit(data);
            }
        }),
    }
    InvalidateRect(hwnd, null(), 0);
}

unsafe fn position(hwnd: HWND, suggested: Option<RECT>, dpi: u32) {
    let monitor = if let Some(rect) = suggested {
        MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST)
    } else {
        MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST)
    };
    let mut info: MONITORINFO = zeroed();
    info.cbSize = size_of::<MONITORINFO>() as u32;
    if GetMonitorInfoW(monitor, &mut info) == 0 {
        return;
    }
    let area = info.rcWork;
    let d = if dpi == 0 { 1. } else { dpi as f32 / 96. };
    let top = area.top + px(d, 58);
    let bottom = (area.bottom - px(d, 104)).max(top + 1);
    let left = area.left + px(d, 12);
    let right = (area.right - px(d, 16)).max(left + 1);
    let s = d
        .min((bottom - top) as f32 / HEIGHT as f32)
        .min((right - left) as f32 / WIDTH as f32)
        .max(0.5);
    state(|p| p.scale = s);
    let (w, h) = (px(s, WIDTH), px(s, HEIGHT));
    let (x, y) = if let Some(rect) = suggested {
        (
            rect.left.clamp(left, (right - w).max(left)),
            rect.top.clamp(top, (bottom - h).max(top)),
        )
    } else {
        let i = state(|p| p.corner);
        (
            if i.is_multiple_of(2) { left } else { right - w },
            if i >= 2 { bottom - h } else { top },
        )
    };
    SetWindowPos(hwnd, null_mut(), x, y, w, h, SWP_NOACTIVATE | SWP_NOZORDER);
    let region = if crate::IS_LITE {
        let group = CreateRectRgn(0, 0, 0, 0);
        if !group.is_null() {
            for (x, y) in [(0, 0), (178, 0), (0, 178), (178, 178)] {
                let card = CreateRoundRectRgn(
                    px(s, x),
                    px(s, y),
                    px(s, x + 164) + 1,
                    px(s, y + 164) + 1,
                    px(s, 52),
                    px(s, 52),
                );
                if !card.is_null() {
                    CombineRgn(group, group, card, RGN_OR);
                    DeleteObject(card);
                }
            }
        }
        group
    } else {
        CreateRoundRectRgn(0, 0, w + 1, h + 1, px(s, 36), px(s, 36))
    };
    if !region.is_null() && SetWindowRgn(hwnd, region, 1) == 0 {
        DeleteObject(region);
    }
    place_inputs();
}
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_DRAWITEM | WM_MEASUREITEM if crate::IS_LITE && crate::menus::render(msg, lp) => {
            return 1
        }
        WM_NCRBUTTONUP | WM_RBUTTONUP if crate::IS_LITE => {
            let corner = state(|p| p.corner);
            match crate::menus::widget_options(hwnd, corner) {
                n @ 1..=4 => {
                    state(|p| p.corner = n - 1);
                    position(hwnd, None, GetDpiForWindow(hwnd));
                }
                5 => show(false),
                6 => act(hwnd, Action::Month(0)),
                _ => {}
            }
        }
        WM_ERASEBKGND => return 1,
        WM_PAINT => paint(hwnd),
        WM_NCHITTEST => {
            let mut pt = POINT {
                x: lp as i16 as i32,
                y: (lp >> 16) as i16 as i32,
            };
            ScreenToClient(hwnd, &mut pt);
            if state(|p| {
                if crate::IS_LITE {
                    pt.y < px(p.scale, 164) && pt.x < px(p.scale, 164)
                } else {
                    pt.y < px(p.scale, 64) && pt.x < px(p.scale, 286)
                }
            }) {
                return HTCAPTION as LRESULT;
            }
            return HTCLIENT as LRESULT;
        }
        WM_MOUSEMOVE | 0x02a3 if crate::IS_LITE => {
            let over = msg == WM_MOUSEMOVE
                && state(|p| {
                    let (x, y) = (lp as i16 as i32, (lp >> 16) as i16 as i32);
                    (px(p.scale, 178)..px(p.scale, 342)).contains(&x)
                        && (px(p.scale, 178)..px(p.scale, 342)).contains(&y)
                });
            if state(|p| p.over_system) != over {
                if over {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut track);
                }
                state(|p| p.over_system = over);
                InvalidateRect(hwnd, null(), 0);
            }
        }
        WM_LBUTTONDOWN => {
            let hit = state(|p| p.action_at(lp));
            state(|p| p.pressed = hit);
            if hit.is_some() {
                SetCapture(hwnd);
            }
        }
        WM_CAPTURECHANGED | WM_CANCELMODE => {
            state(|p| p.pressed = None);
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        WM_LBUTTONUP => {
            let accepted = state(|p| p.pressed.take().filter(|a| Some(*a) == p.action_at(lp)));
            if GetCapture() == hwnd {
                ReleaseCapture();
                if let Some(a) = accepted {
                    act(hwnd, a);
                }
            }
        }
        WM_TIMER if wp == TIMER => {
            if state(|p| p.active && !p.game) {
                state(Panel::sample);
                InvalidateRect(hwnd, null(), 0);
            }
        }
        WM_DISPLAYCHANGE => position(hwnd, None, GetDpiForWindow(hwnd)),
        WM_DPICHANGED if lp != 0 => position(hwnd, Some(*(lp as *const RECT)), wp as u16 as u32),
        KEY_ACTION | WM_KEYDOWN => {
            let (editing, inputs) = state(|p| (p.editing, p.inputs));
            match wp as u16 {
                VK_ESCAPE => act(
                    hwnd,
                    if editing.is_some() {
                        Action::Cancel
                    } else {
                        Action::Hide
                    },
                ),
                VK_RETURN if editing.is_some() => act(hwnd, Action::Save),
                VK_TAB if !inputs[1].is_null() => {
                    let target = if GetFocus() == inputs[0] {
                        inputs[1]
                    } else {
                        inputs[0]
                    };
                    SetFocus(target);
                }
                _ => return DefWindowProcW(hwnd, msg, wp, lp),
            }
        }
        WM_CLOSE => show(false),
        WM_DESTROY => {
            KillTimer(hwnd, TIMER);
            end_edit();
            state(|p| {
                let game = p.game;
                *p = Panel {
                    game,
                    ..Panel::default()
                };
            });
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    0
}

unsafe fn create() -> HWND {
    let class = wide("DawnIsle.WidgetPanel.1");
    let module = GetModuleHandleW(null());
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wndproc),
        hInstance: module,
        lpszClassName: class.as_ptr(),
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        ..zeroed()
    };
    RegisterClassW(&wc);
    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW | if crate::IS_LITE { WS_EX_LAYERED } else { 0 },
        class.as_ptr(),
        wide("桌面小组件").as_ptr(),
        WS_POPUP | WS_CLIPCHILDREN,
        0,
        0,
        WIDTH,
        HEIGHT,
        null_mut(),
        null_mut(),
        module,
        null(),
    );
    if hwnd.is_null() {
        return hwnd;
    }
    if crate::IS_LITE {
        SetLayeredWindowAttributes(hwnd, 0, 224, LWA_ALPHA);
    }
    let entries = if crate::IS_LITE {
        Some(Entries::default())
    } else {
        storage::read(FILE).ok().and_then(|s| Entries::parse(&s))
    };
    state(|p| {
        p.hwnd = hwnd;
        p.read_error = entries.is_none();
        p.entries = entries.unwrap_or_default();
    });
    position(hwnd, None, GetDpiForWindow(hwnd));
    hwnd
}
unsafe fn refresh(hwnd: HWND) {
    KillTimer(hwnd, TIMER);
    state(|p| {
        p.over_system = false;
        p.pressed = None;
        p.previous = None;
        p.cpu = None;
    });
    if state(|p| p.active && !p.game) {
        state(Panel::sample);
        SetTimer(hwnd, TIMER, 2500, None);
        InvalidateRect(hwnd, null(), 0);
        SetWindowPos(
            hwnd,
            HWND_TOP,
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
        );
    } else {
        ShowWindow(hwnd, SW_HIDE);
    }
}

pub fn show(visible: bool) {
    unsafe {
        let mut hwnd = state(|p| p.hwnd);
        if hwnd.is_null() {
            if !visible {
                return;
            }
            hwnd = create();
            if hwnd.is_null() {
                MessageBoxW(
                    null_mut(),
                    wide("无法创建桌面组件窗口。").as_ptr(),
                    wide("桌面小组件").as_ptr(),
                    MB_ICONERROR,
                );
                return;
            }
        }
        state(|p| p.active = visible);
        refresh(hwnd);
    }
}
/// The user preference is unchanged when a game temporarily hides the panel.
pub fn visible() -> bool {
    state(|p| p.active)
}
pub fn throttle(game: bool) {
    let hwnd = state(|p| {
        if game == p.game {
            return null_mut();
        }
        p.game = game;
        p.hwnd
    });
    if !hwnd.is_null() {
        unsafe {
            refresh(hwnd);
        }
    }
}
pub fn close() {
    let hwnd = state(|p| p.hwnd);
    if !hwnd.is_null() {
        unsafe {
            DestroyWindow(hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gregorian_calendar_and_day_intervals() {
        assert_eq!(Day(2026, 12, 15).ordinal() % 7, 1);
        assert_eq!(Day(2000, 2, 1).month_days(), 29);
        assert_eq!(Day(1900, 2, 1).month_days(), 28);
        assert_eq!(Day(2000, 3, 1).ordinal() - Day(2000, 2, 28).ordinal(), 2);
        assert_eq!(Day(2031, 1, 1).distance(Day(2030, 12, 31)), "还有 1 天");
        assert_eq!(Day(2026, 1, 31).month(-1), Day(2025, 12, 1));
        assert_eq!(Day(9999, 12, 31).month(1), Day(9999, 12, 1));
        assert_eq!(Day(1601, 1, 1).month(-1), Day(1601, 1, 1));
    }
    #[test]
    fn deadline_validation() {
        assert_eq!(Day::parse("2028-2-29"), Some(Day(2028, 2, 29)));
        for input in [
            "2027-02-29",
            "9999-13-01",
            "0000-01-01",
            "2026-1-0",
            "2026-1-1x",
            "2026-01-01-01",
            "🌱-01-01",
        ] {
            assert_eq!(Day::parse(input), None);
        }
    }
    #[test]
    fn unicode_round_trip_and_invalid_records() {
        let data = Entries {
            tasks: vec![(true, "买花 & 茶 ☀".into()), (false, "看展".into())],
            deadline: Some((Day(2030, 1, 2), "假期".into())),
        };
        assert_eq!(Entries::parse(&data.serialize()).unwrap(), data);
        assert!(Entries::parse("DawnIsleWidgets1\nT\t3\t错误状态").is_none());
        assert!(Entries::parse("DawnIsleWidgets1\nT\t0\t制表\t符").is_none());
        assert!(Entries::parse(&format!(
            "DawnIsleWidgets1\n{}",
            "T\t0\t任务\n".repeat(MAX_TASKS + 1)
        ))
        .is_none());
        assert!(Entries::parse("DawnIsleWidgets2\n").is_none());
    }
}
