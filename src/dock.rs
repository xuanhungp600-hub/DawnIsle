//! Resting-layout magnification and approach adapted from MacDock v0.8.0,
//! src/dock.rs, Copyright (c) 2026 Jayson Christopher Lim. See Licenses/MacDock-MIT.txt.
//! DawnIsle uses fixed hit cells, bounded animation and a separate GDI renderer.
use super::*;
pub(super) fn target_scale(mx: f64, center: f64, b: f64, mag: f64) -> f64 {
    let r = b * 2.9;
    let mut target = 1.0;
    let d = (mx - center).abs();
    if d < r {
        target = 1.0 + (mag - 1.0) * ((std::f64::consts::PI * d / r).cos() + 1.0) / 2.0;
    }
    target
}
pub(super) fn approach(v: f64, target: f64, k: f64) -> f64 {
    let v = v + (target - v) * k;
    if (target - v).abs() < 0.002 {
        target
    } else {
        v
    }
}
impl App {
    pub(super) fn dock_items(&self) -> Vec<(usize, usize, String)> {
        let mut items = vec![(2, 40, "启动台".into()), (3, 41, "搜索".into())];
        for (i, e) in self
            .list
            .borrow()
            .iter()
            .enumerate()
            .filter(|(i, e)| *i < 3 || e.pin)
            .take(8)
        {
            items.push((100 + i, i, e.label.clone()))
        }
        if IS_LITE {
            items.retain(|v| v.0 != 100);
            items.insert(0, (100, 0, "访达".into()));
            items.insert(2, (4, 42, "日历".into()));
            items.push((103, 3, "终端".into()));
            items.push((104, 4, "活动监视器".into()));
            items.extend([(5, 44, "壁纸".into()), (1, 43, "控制中心".into())]);
            return items;
        }
        items.extend([
            (4, 42, "组件".into()),
            (5, 44, "壁纸".into()),
            (1, 43, "控制".into()),
        ]);
        items
    }
    pub(super) fn paint(&self, c: &Canvas, k: usize) {
        #[cfg(feature = "lite")]
        match k {
            TOP => return self.desktop_bar(c),
            DOCK => return self.desktop_dock(c),
            _ => {}
        }
        if IS_LITE && k == PANEL && self.page.get() != Page::Controls {
            c.block(-1, -1, c.width + 2, c.height + 2, 0, 0x242430);
            c.block(18, 49, c.width - 36, 37, 13, 0x404350);
            c.symbol(22, 49, 30, 37, "\u{e721}", 15, 0xf5f5ff);
        }
        match k {
            TOP => self.bar(c),
            DOCK => self.dock_draw(c),
            PANEL => match self.page.get() {
                Page::Controls => self.control_draw(c),
                Page::Search => self.search_draw(c),
                Page::Launcher => self.panel_draw(c),
            },
            _ => (),
        }
    }
    fn bar(&self, c: &Canvas) {
        let w = c.width;
        let cfg = self.cfg.borrow();
        c.block(-2, -2, w + 4, c.height + 4, 0, BAR_GLASS);
        let white = 0xffffff;
        c.text(36, 0, 66, 30, "桌面", 14, white, true);
        self.hit(TOP, 0, 0, 106, 30, 1);
        let live = self.media_active();
        let expanded = self.expanded.get() && live;
        let island = if IS_LITE || w < 600 {
            0
        } else if live {
            if w >= 960 {
                if expanded {
                    286
                } else {
                    256
                }
            } else {
                180
            }
        } else if self.low() {
            130
        } else {
            102
        };
        let x = (w - island) / 2;
        for (i, (label, id)) in [
            ("启动台", 2),
            ("窗口", 6),
            ("壁纸", 5),
            ("组件", 4),
            #[cfg(not(feature = "lite"))]
            ("媒体", 7),
        ]
        .iter()
        .enumerate()
        {
            let start = 112 + i as i32 * 50;
            if start + 49 < x - 8 {
                c.text(start, 0, 49, 30, label, 13, white, false);
                self.hit(TOP, start, 0, 49, 30, *id);
            }
        }
        if island > 0 {
            c.block(x, 1, island, 27, 14, 0x060810);
            self.hit(TOP, x, 0, island, 30, 7);
            if expanded {
                let step = (island - 18) / 3;
                for (i, glyph) in ["\u{e892}", "\u{e768}", "\u{e893}"].iter().enumerate() {
                    let bx = x + 9 + step * i as i32;
                    if i == 1 {
                        c.block(bx, 4, step, 21, 10, 0x33425c);
                        c.text(bx, 3, step, 23, "播放/暂停", 11, white, false);
                    } else {
                        c.symbol(bx, 2, step, 25, glyph, 14, white);
                    }
                    self.hit(TOP, bx, 2, step, 25, 41 + i);
                }
            } else if let Some(title) = self.media_title() {
                c.symbol(x + 5, 1, 24, 27, "\u{e8d6}", 13, 0x82f7d5);
                c.text(x + 30, 0, island - 40, 30, &title, 12, white, false);
            } else {
                let color = if cfg.media { 0x82f7d5 } else { 0xe9edff };
                c.symbol(x + island / 2 - 15, 0, 30, 28, "\u{e8d6}", 14, color);
            }
        }
        let right = if w >= 520 { w - 161 } else { w - 42 };
        if right - 98 > x + island {
            for (i, (s, id)) in [("\u{e767}", 26), ("\u{e721}", 3)].iter().enumerate() {
                let bx = right - 96 + 32 * i as i32;
                c.symbol(bx, 0, 32, 30, s, 15, white);
                self.hit(TOP, bx, 0, 32, 30, *id);
            }
        }
        for (y, offset) in [(8, 2), (16, 9)] {
            c.block(right - 25, y, 17, 6, 3, white);
            c.block(right - 25 + offset, y + 1, 4, 4, 2, 0x172336);
        }
        self.hit(TOP, right - 32, 0, 32, 30, 1);
        if w >= 520 {
            c.text(w - 161, 0, 155, 30, &self.clock.borrow(), 13, white, true);
            self.hit(TOP, w - 161, 0, 161, 30, 4);
        }
    }
    fn dock_draw(&self, c: &Canvas) {
        let items = self.dock_items();
        let step = (c.width - 20) as f64 / items.len() as f64;
        let base = 43.0f64.min(step * 0.73);
        c.block(-2, -2, c.width + 4, c.height + 4, 0, DOCK_GLASS);
        for at in [2, items.len() - 3] {
            let x = (10. + step * at as f64).round() as i32;
            c.block(x, 20, 1, 31, 0, 0x96a9c3);
        }
        let mode = self.cfg.borrow().mode;
        let mag = if mode == Mode::Full { 1.26 } else { 1.17 };
        let mut moving = false;
        let mut scales = self.scales.borrow_mut();
        scales.resize(items.len(), 1.0);
        for (i, (id, num, label)) in items.iter().enumerate() {
            let center = 10.0 + step * (i as f64 + 0.5);
            let target = target_scale(self.hover_x.get() as f64, center, base, mag);
            scales[i] = if self.low() || mode == Mode::Lite {
                1.0
            } else {
                approach(scales[i], target, 0.55)
            };
            moving |= (target - scales[i]).abs() > 0.002;
            let size = (base * scales[i]).round() as i32;
            let x = (center - step / 2.0).round() as i32;
            let hover = self.hover.get() == *id;
            let bottom = if hover { 55 } else { 56 };
            c.tile(
                center.round() as i32 - size / 2,
                bottom - size,
                size,
                *num,
                label,
            );
            if hover {
                let width = (c.width - 12).min(136);
                let lx = (center.round() as i32 - width / 2).clamp(6, c.width - width - 6);
                c.text(lx, 56, width, 16, label, 11, 0xb4f9e9, true);
            } else if self.hover.get() == EMPTY
                && ((*id == 4 && widgets::visible() && !self.low())
                    || (*id == 5 && self.wall.get() != 0))
            {
                c.block(center.round() as i32 - 2, 62, 4, 4, 2, 0x83f5d6);
            }
            self.hit(DOCK, x, 0, step.ceil() as i32, c.height, *id);
        }
        unsafe {
            if moving && !self.low() && mode != Mode::Lite {
                SetTimer(self.dock.get(), 2, 20, None);
            } else {
                KillTimer(self.dock.get(), 2);
            }
        }
    }
    fn search_draw(&self, c: &Canvas) {
        let entries = self.list.borrow();
        let results = self.filtered.borrow();
        let index = self.active.get();
        let w = c.width;
        c.left(22, 7, w - 110, 38, "快速搜索", 19, INK, true);
        c.text(w - 98, 8, 78, 36, "Esc  关闭", 13, MUTED, false);
        self.hit(PANEL, w - 104, 4, 96, 42, 10);
        let rows = ((c.height - 122) / 46).clamp(1, 5) as usize;
        let start = index / rows * rows;
        for (row, &idx) in results.iter().skip(start).take(rows).enumerate() {
            let y = 95 + row as i32 * 46;
            let active = start + row == index;
            let item = &entries[idx];
            c.block(
                16,
                y,
                w - 32,
                43,
                10,
                if IS_LITE {
                    if active {
                        0x0a84ff
                    } else {
                        0x30303c
                    }
                } else if active {
                    0xd8efed
                } else {
                    0xffffff
                },
            );
            c.tile(26, y + 7, 28, idx, &item.label);
            c.left(66, y, w - 190, 43, &item.label, 14, INK, active);
            c.text(
                w - 128,
                y,
                108,
                43,
                if active {
                    "回车打开"
                } else if item.pin {
                    "收藏"
                } else {
                    "系统应用"
                },
                12,
                if active { TEAL } else { MUTED },
                active,
            );
            self.hit(PANEL, 16, y, w - 32, 43, 100 + idx);
        }
        if results.is_empty() {
            c.text(0, 104, w, 90, "没有匹配的本地应用", 15, MUTED, false);
        }
        c.text(
            0,
            c.height - 30,
            w,
            27,
            &format!(
                "{} 项   ·   ↑ ↓ 选择   ·   仅搜索内置应用和收藏",
                results.len()
            ),
            12,
            MUTED,
            false,
        );
    }
    fn control_draw(&self, c: &Canvas) {
        let cfg = self.cfg.borrow();
        let w = c.width;
        let h = c.height;
        let fg = 0xf4f8ff;
        let dim = 0xb8c7de;
        let mint = if IS_LITE { 0x309aff } else { 0x88ead4 };
        c.block(
            -2,
            -2,
            w + 4,
            h + 4,
            0,
            if IS_LITE { 0x202024 } else { 0x152136 },
        );
        c.left(20, 5, 100, 45, "控制中心", 19, fg, true);
        c.text(w - 130, 9, 70, 36, "更多", 13, mint, true);
        self.hit(PANEL, w - 130, 7, 70, 38, 413);
        c.text(w - 53, 7, 43, 38, "×", 21, dim, false);
        self.hit(PANEL, w - 53, 7, 43, 38, 10);
        let bw = (w - 32) / 4;
        c.block(
            16,
            54,
            w - 32,
            40,
            12,
            if IS_LITE { 0x151518 } else { 0x0c1729 },
        );
        for (i, m) in Mode::ALL.iter().enumerate() {
            let x = 16 + i as i32 * bw;
            let active = cfg.mode == *m;
            if active {
                c.block(x + 2, 56, bw - 4, 36, 10, mint);
            }
            c.text(
                x,
                54,
                bw,
                40,
                m.label(),
                13,
                if active {
                    if IS_LITE {
                        0xffffff
                    } else {
                        INK
                    }
                } else {
                    dim
                },
                active,
            );
            self.hit(PANEL, x, 54, bw, 40, 420 + i);
        }
        let cw = (w - 40) / 2;
        let ch = (h - 162) / 4;
        let enabled = |v| if v { "已开启" } else { "已关闭" };
        let cards = [
            (
                4,
                42,
                "桌面组件",
                if self.low() {
                    "游戏中暂停"
                } else {
                    enabled(widgets::visible())
                },
            ),
            (
                5,
                44,
                "本地壁纸",
                match self.wall.get() {
                    0 => "选择壁纸",
                    1 => "静态显示",
                    4 if IS_LITE => "靛蓝流光",
                    4 => "晴岚叠影",
                    _ if self.low() || cfg.mode == Mode::Lite => "动态已暂停",
                    _ => "动态播放中",
                },
            ),
            #[cfg(feature = "lite")]
            (3, 41, "快速搜索", "本地应用"),
            #[cfg(not(feature = "lite"))]
            (
                7,
                45,
                "灵动岛",
                if !cfg.media {
                    "媒体未授权"
                } else if self.media_active() {
                    "媒体控制"
                } else {
                    "媒体已暂停"
                },
            ),
            (24, 46, "全屏降载", enabled(cfg.auto)),
            (2, 40, "启动台", "应用与收藏"),
            (6, 47, "切换窗口", "选择窗口"),
            (
                25,
                48,
                "主任务栏",
                if self.hidden.get().is_some() {
                    "点击恢复"
                } else {
                    "临时隐藏…"
                },
            ),
            (26, 49, "系统音量", "调节音量…"),
        ];
        for (i, (id, num, label, state)) in cards.iter().enumerate() {
            let x = 16 + i as i32 % 2 * (cw + 8);
            let y = 106 + i as i32 / 2 * ch;
            let mid = y + (ch - 7) / 2;
            c.block(
                x,
                y,
                cw,
                ch - 7,
                12,
                if IS_LITE { 0x333337 } else { 0x24344e },
            );
            c.tile(x + 11, mid - 16, 32, *num, label);
            c.left(x + 54, mid - 20, cw - 57, 22, label, 14, fg, true);
            c.left(
                x + 54,
                mid + 1,
                cw - 57,
                20,
                state,
                12,
                if *state == "已开启" { mint } else { dim },
                false,
            );
            self.hit(PANEL, x, y, cw, ch - 7, 400 + id);
        }
        c.text(12, h - 48, 110, 38, "关于与隐私", 13, dim, false);
        self.hit(PANEL, 12, h - 48, 110, 38, 427);
        c.block(
            w - 178,
            h - 48,
            162,
            36,
            11,
            if IS_LITE { 0x424249 } else { 0x34445d },
        );
        c.text(w - 178, h - 48, 162, 36, "退出并恢复任务栏", 13, fg, true);
        self.hit(PANEL, w - 178, h - 48, 162, 36, 428);
    }
    fn panel_draw(&self, c: &Canvas) {
        let item = self.list.borrow();
        let results = self.filtered.borrow();
        let i = self.active.get();
        c.text(
            16,
            8,
            94,
            38,
            if self.query.borrow().is_empty() {
                "启动台"
            } else {
                "搜索结果"
            },
            20,
            INK,
            true,
        );
        c.text(
            113,
            8,
            c.width - 260,
            38,
            "按应用名称搜索",
            13,
            MUTED,
            false,
        );
        c.text(c.width - 144, 8, 90, 38, "＋ 收藏应用", 13, TEAL, true);
        self.hit(PANEL, c.width - 144, 8, 90, 38, 9);
        c.text(c.width - 50, 8, 42, 38, "×", 20, MUTED, false);
        self.hit(PANEL, c.width - 50, 8, 42, 38, 10);
        if results.is_empty() {
            c.text(
                0,
                120,
                c.width,
                120,
                "未找到应用。仅搜索内置和已收藏的本地应用。",
                15,
                MUTED,
                false,
            );
            return;
        }
        let step = (c.width - 36) / 4;
        let height = (c.height - 142) / 3;
        let start = i / 12 * 12;
        for (j, &idx) in results.iter().enumerate().skip(start).take(12) {
            let x = 18 + (j % 4) as i32 * step;
            let y = 96 + ((j % 12) / 4) as i32 * height;
            let size = (if IS_LITE { 52 } else { 38 }).min((height - 30).max(15));
            let t = &item[idx];
            c.block(
                x + 4,
                y + 3,
                step - 8,
                height - 6,
                12,
                if IS_LITE {
                    if i == j {
                        0x355487
                    } else {
                        0x242430
                    }
                } else if i == j {
                    0xd6efed
                } else {
                    0xffffff
                },
            );
            c.tile(x + (step - size) / 2, y + 9, size, idx, &t.label);
            c.text(x + 4, y + size + 8, step - 8, 22, &t.label, 13, INK, false);
            self.hit(PANEL, x, y, step, height, 100 + idx);
        }
        c.text(16, c.height - 42, 75, 32, "上一页", 13, TEAL, false);
        self.hit(PANEL, 16, c.height - 42, 75, 32, 11);
        c.text(
            90,
            c.height - 42,
            c.width - 180,
            32,
            &format!(
                "{} / {} 页    ↑ ↓ 选择     右键移除收藏",
                start / 12 + 1,
                results.len().div_ceil(12)
            ),
            12,
            MUTED,
            false,
        );
        c.text(
            c.width - 91,
            c.height - 42,
            75,
            32,
            "下一页",
            13,
            TEAL,
            false,
        );
        self.hit(PANEL, c.width - 91, c.height - 42, 75, 32, 12);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn magnify_rest_and_center() {
        assert_eq!(target_scale(-500., 40., 40., 1.25), 1.);
        assert_eq!(target_scale(40., 40., 40., 1.25), 1.25);
        let mut x = 1.25;
        for _ in 0..10 {
            x = approach(x, 1., 0.55)
        }
        assert_eq!(x, 1.);
    }
}
