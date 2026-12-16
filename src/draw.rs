//! Double buffered GDI surfaces. All dimensions passed to Canvas are logical pixels.
use crate::wide;
use std::mem::zeroed;
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*};
pub const INK: u32 = if super::IS_LITE { 0xf5f5fb } else { 0x172a3b };
pub const MUTED: u32 = if super::IS_LITE { 0xc2c2d2 } else { 0x536778 };
pub const TEAL: u32 = if super::IS_LITE { 0xa1d4ff } else { 0x007b78 };
pub const BAR_GLASS: u32 = 0x152035;
pub const DOCK_GLASS: u32 = 0x233653;
// Only the two surfaces drawn by this process are blended. Never sample the desktop.
fn glass(pixels: &mut [u32], w: usize, h: usize, dock: bool) {
    #[cfg(feature = "lite")]
    {
        super::aqua::finish(pixels, w, h, dock);
    }
    #[cfg(not(feature = "lite"))]
    {
        let r = h as f32 * 0.29;
        for (y, row) in pixels.chunks_exact_mut(w).enumerate() {
            let t = y as f32 / h as f32;
            let dy = (r - y.min(h - 1 - y) as f32 - 0.5).max(0.);
            for (x, p) in row.iter_mut().enumerate() {
                let rgb = *p & 0xffffff;
                let (mut color, mut alpha) = if dock && rgb == DOCK_GLASS {
                    (
                        if t < 0.5 { 0x324464 } else { 0x253856 },
                        (154. - 52. * t) as u32,
                    )
                } else if !dock && rgb == BAR_GLASS {
                    (0x0c152a, (159. - 40. * t) as u32)
                } else {
                    (rgb, 255)
                };
                if dock {
                    let dx = (r - x.min(w - 1 - x) as f32 - 0.5).max(0.);
                    let depth = r - (dx * dx + dy * dy).sqrt();
                    if depth < 1.4 {
                        color = 0xd9edff;
                        alpha = ((depth + 0.45).clamp(0., 1.) * (188. - 69. * t)) as u32;
                    }
                }
                let rb = (((color & 0xff00ff) * alpha + 0x800080) >> 8) & 0xff00ff;
                let g = (((color & 0xff00) * alpha + 0x8000) >> 8) & 0xff00;
                *p = if alpha == 255 {
                    0xff000000 | color
                } else {
                    (alpha << 24) | rb | g
                };
            }
        }
        if !dock {
            sunrise(pixels, w, h);
        }
    }
}
// Draw the same rising sun and two reflections as the executable icon.
// The top bar is already premultiplied. Blend only into our own pixels.
pub(super) fn sunrise(pixels: &mut [u32], width: usize, height: usize) {
    let scale = height as f32 / 30.0;
    for (row, line) in pixels.chunks_exact_mut(width).enumerate() {
        let y = (row as f32 + 0.5) / scale - 15.0;
        for (col, pixel) in line
            .iter_mut()
            .take((36.0 * scale).ceil() as usize)
            .enumerate()
        {
            let x = (col as f32 + 0.5) / scale - 22.0;
            let sun = (x.hypot(y + 0.4) - 7.5).max(y - 0.4);
            let ray = |cy: f32, length: f32| (x.abs() - length).max(0.0).hypot(y - cy) - 0.95;
            let distance = sun.min(ray(3.1, 8.7)).min(ray(6.6, 4.1));
            let alpha = (0.5 - scale * distance).clamp(0.0, 1.0);
            if alpha > 0.0 {
                let blend = |shift: u32| {
                    let c = ((*pixel >> shift) & 255) as f32;
                    ((c + (255.0 - c) * alpha).round() as u32) << shift
                };
                *pixel = blend(24) | blend(16) | blend(8) | blend(0);
            }
        }
    }
}

pub const BACK: u32 = 0xf6f9fb;
fn bgr(c: u32) -> u32 {
    (c & 255) << 16 | (c & 0xff00) | (c >> 16)
}
pub struct Canvas {
    pub(crate) dc: HDC,
    pub(crate) scale: i32,
    pub width: i32,
    pub height: i32,
}
impl Canvas {
    fn px(&self, i: i32) -> i32 {
        (i * self.scale + 48) / 96
    }
    pub unsafe fn paint(h: HWND, dpi: i32, kind: usize, draw: impl FnOnce(&Self)) {
        let mut ps = zeroed();
        let dc = BeginPaint(h, &mut ps);
        let mut r = zeroed();
        GetClientRect(h, &mut r);
        let mem = CreateCompatibleDC(dc);
        let layered = GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_LAYERED != 0;
        let mut bits = std::ptr::null_mut();
        let bmp = if layered {
            let mut bi: BITMAPINFO = zeroed();
            let hdr = &mut bi.bmiHeader;
            hdr.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            hdr.biWidth = r.right;
            hdr.biHeight = -r.bottom;
            hdr.biPlanes = 1;
            hdr.biBitCount = 32;
            CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0)
        } else {
            CreateCompatibleBitmap(dc, r.right, r.bottom)
        };
        if !bmp.is_null() && !mem.is_null() {
            let old = SelectObject(mem, bmp);
            SetBkMode(mem, TRANSPARENT as i32);
            let c = Canvas {
                dc: mem,
                scale: dpi,
                width: (r.right * 96 + dpi / 2) / dpi,
                height: (r.bottom * 96 + dpi / 2) / dpi,
            };
            c.block(-2, -2, c.width + 4, c.height + 4, 0, BACK);
            draw(&c);
            if layered && !bits.is_null() && r.right > 0 && r.bottom > 0 {
                GdiFlush();
                glass(
                    std::slice::from_raw_parts_mut(
                        bits.cast::<u32>(),
                        r.right as usize * r.bottom as usize,
                    ),
                    r.right as usize,
                    r.bottom as usize,
                    kind == super::DOCK,
                );
                let size = SIZE {
                    cx: r.right,
                    cy: r.bottom,
                };
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                if UpdateLayeredWindow(
                    h,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    &size,
                    mem,
                    &POINT { x: 0, y: 0 },
                    0,
                    &blend,
                    ULW_ALPHA,
                ) == 0
                {
                    let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
                    SetWindowLongW(h, GWL_EXSTYLE, (ex & !WS_EX_LAYERED) as i32);
                    redraw(h);
                }
            } else {
                BitBlt(dc, 0, 0, r.right, r.bottom, mem, 0, 0, SRCCOPY);
            }
            SelectObject(mem, old);
        }
        DeleteObject(bmp);
        DeleteDC(mem);
        EndPaint(h, &ps);
    }
    pub fn block(&self, x: i32, y: i32, w: i32, h: i32, radius: i32, color: u32) {
        unsafe {
            let brush = CreateSolidBrush(bgr(color));
            let old = SelectObject(self.dc, brush);
            let pen = SelectObject(self.dc, GetStockObject(NULL_PEN));
            let rad = self.px(radius * 2);
            RoundRect(
                self.dc,
                self.px(x),
                self.px(y),
                self.px(x + w) + 1,
                self.px(y + h) + 1,
                rad,
                rad,
            );
            SelectObject(self.dc, pen);
            SelectObject(self.dc, old);
            DeleteObject(brush);
        }
    }
    pub fn text(&self, x: i32, y: i32, w: i32, h: i32, s: &str, sz: i32, color: u32, bold: bool) {
        self.label(x, y, w, h, s, sz, color, bold, false, false)
    }
    fn label(
        &self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        s: &str,
        sz: i32,
        color: u32,
        bold: bool,
        icon: bool,
        left: bool,
    ) {
        unsafe {
            let name = wide(if icon {
                "Segoe Fluent Icons"
            } else {
                "Microsoft YaHei UI"
            });
            let font = CreateFontW(
                -self.px(sz),
                0,
                0,
                0,
                if bold { 600 } else { 400 },
                0,
                0,
                0,
                DEFAULT_CHARSET.into(),
                0,
                0,
                if super::IS_LITE { 4 } else { 5 },
                0,
                name.as_ptr(),
            );
            let old = SelectObject(self.dc, font);
            SetTextColor(self.dc, bgr(color));
            let mut rc = RECT {
                left: self.px(x),
                top: self.px(y),
                right: self.px(x + w),
                bottom: self.px(y + h),
            };
            let mut txt = wide(s);
            DrawTextW(
                self.dc,
                txt.as_mut_ptr(),
                -1,
                &mut rc,
                (if left { DT_LEFT } else { DT_CENTER })
                    | DT_VCENTER
                    | DT_SINGLELINE
                    | DT_END_ELLIPSIS
                    | DT_NOPREFIX,
            );
            SelectObject(self.dc, old);
            DeleteObject(font);
        }
    }
    pub fn symbol(&self, x: i32, y: i32, w: i32, h: i32, s: &str, sz: i32, color: u32) {
        self.label(x, y, w, h, s, sz, color, false, true, false)
    }
    pub fn left(&self, x: i32, y: i32, w: i32, h: i32, s: &str, sz: i32, color: u32, bold: bool) {
        self.label(x, y, w, h, s, sz, color, bold, false, true)
    }
    pub fn tile(&self, x: i32, y: i32, size: i32, number: usize, name: &str) {
        #[cfg(feature = "lite")]
        if super::aqua::art(self, x, y, size, number) {
            return;
        }
        let (color, icon) = match number {
            0 => (0xe38b13, "\u{e8b7}"),
            1 => (0x2d91be, "\u{e70b}"),
            2 => (0x505ee3, "\u{e8ef}"),
            3 => (0x1d3046, "\u{e756}"),
            4 => (0x147b69, "\u{e9d9}"),
            5 => (0xb55070, "\u{e790}"),
            6 => (0x705897, "\u{e8d2}"),
            7 => (0x376bd3, "\u{e8a3}"),
            40 => (0x008c85, "\u{e71d}"),
            41 => (0x3368b0, "\u{e721}"),
            42 => (0xcf544d, "\u{e787}"),
            43 => (0x475f88, "\u{e713}"),
            44 => (0x7642ca, "\u{eb9f}"),
            45 => (0x9761c3, "\u{e8d6}"),
            46 => (0x137d8e, "\u{e740}"),
            47 => (0x3871bb, "\u{e8a7}"),
            48 => (0x526a9b, "\u{e7f4}"),
            49 => (0x3476b9, "\u{e767}"),
            _ => ([0x457598, 0x6761aa, 0x166b5b, 0x884867][number % 4], ""),
        };
        let blend = |towards: u32, f: u32| {
            let ch = |n: u32| {
                ((((color >> n) & 255u32) * (100 - f) + ((towards >> n) & 255u32) * f) / 100) << n
            };
            ch(16) | ch(8) | ch(0)
        };
        let r = size / 4;
        self.block(x, y + 1, size, size, r, blend(0x101c39, 28));
        self.block(x, y, size, size - 1, r, blend(0xffffff, 26));
        self.block(x, y + 1, size, size - 2, r, color);
        self.block(
            x + 2,
            y + 2,
            size - 4,
            size / 2 - 2,
            r - 1,
            blend(0xffffff, 10),
        );
        let unit = |v: i32| (v * size + 20) / 40;
        let rect = |a, b, w, h, r, col| {
            self.block(
                x + unit(a),
                y + unit(b),
                unit(w).max(1),
                unit(h).max(1),
                unit(r),
                col,
            )
        };
        if number == 40 {
            rect(0, 0, 40, 40, 10, 0xeff5ff);
            for (i, col) in [
                0xff5b59, 0xffb230, 0x40c27e, 0x4eb5ff, 0x7358eb, 0xff6aa0, 0x19beba, 0x2778f9,
                0x8065b0,
            ]
            .iter()
            .enumerate()
            {
                rect(
                    6 + (i as i32 % 3) * 10,
                    6 + (i as i32 / 3) * 10,
                    7,
                    7,
                    2,
                    *col,
                );
            }
        } else if number == 0 {
            rect(0, 0, 40, 40, 10, 0xe9f8ff);
            rect(4, 8, 15, 9, 3, 0x3099e8);
            rect(4, 11, 32, 21, 4, 0x1989de);
            rect(6, 13, 28, 13, 2, 0xffffff);
            rect(4, 16, 32, 17, 4, 0x53c6fa);
            rect(5, 17, 30, 3, 1, 0x89ddff);
        } else if number == 1 {
            rect(0, 0, 40, 40, 10, 0xffcf46);
            rect(0, 11, 40, 29, 8, 0xfffdfa);
            rect(0, 11, 40, 10, 0, 0xfffdfa);
            for i in [17, 24, 31] {
                rect(5, i, 29, 1, 0, 0xc1c9d4);
            }
        } else if number == 2 {
            rect(0, 0, 40, 40, 10, 0x293344);
            rect(6, 5, 28, 7, 3, 0x788599);
            for j in 0..3 {
                for i in 0..4 {
                    rect(
                        5 + i * 8,
                        15 + j * 7,
                        5,
                        5,
                        3,
                        if i == 3 { 0xffa51a } else { 0xe2e8f3 },
                    );
                }
            }
        } else if number == 42 {
            rect(0, 0, 40, 40, 10, 0xfdfdfd);
            if !super::IS_LITE {
                rect(0, 0, 40, 12, 6, 0xe94350);
                rect(0, 7, 40, 5, 0, 0xe94350);
            }
            unsafe {
                let mut time = zeroed();
                windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut time);
                if super::IS_LITE {
                    let day = ["周日", "周一", "周二", "周三", "周四", "周五", "周六"]
                        [time.wDayOfWeek as usize];
                    self.text(x, y + unit(1), size, unit(13), day, unit(9), 0xe63832, true);
                }
                self.text(
                    x,
                    y + unit(11),
                    size,
                    unit(27),
                    &time.wDay.to_string(),
                    unit(21),
                    0x1a2339,
                    !super::IS_LITE,
                );
            }
        } else if icon.is_empty() {
            self.text(
                x,
                y,
                size,
                size,
                &name.chars().take(1).collect::<String>(),
                size / 2,
                0xffffff,
                true,
            )
        } else {
            self.label(
                x,
                y,
                size,
                size,
                icon,
                size * 53 / 100,
                0xffffff,
                false,
                true,
                false,
            )
        }
    }
}
pub unsafe fn redraw(h: HWND) {
    if !h.is_null() {
        InvalidateRect(h, std::ptr::null(), 0);
    }
}
