//! Compact desktop. All artwork is drawn locally, no screen or window capture.
use super::*;
use crate::dock::{approach, target_scale};

const CLEAR: u32 = 0x010304;
const HEIGHT: i32 = 174;
thread_local! {
    static PLATE:Cell<(i32,i32,i32)>=const{Cell::new((0,0,96))};
}
pub fn bounds(n: i32) -> (i32, i32) {
    (n * 60 + 252, HEIGHT)
}
fn mix(a: u32, b: u32, t: f32) -> u32 {
    let t = (t.clamp(0., 1.) * 256.) as u32;
    let channel = |s: u32| ((((a >> s) & 255) * (256 - t) + ((b >> s) & 255) * t) >> 8) << s;
    channel(16) | channel(8) | channel(0)
}
fn alpha(c: u32, a: u32) -> u32 {
    let rb = (((c & 0xff00ff) * a + 0x800080) >> 8) & 0xff00ff;
    let g = (((c & 0xff00) * a + 0x8000) >> 8) & 0xff00;
    a << 24 | rb | g
}
// Local signed distance field. The only source under the refracting rim is our own
// built-in backdrop. With any other wallpaper the tint is transparent.
pub fn finish(p: &mut [u32], w: usize, h: usize, dock: bool) {
    if !dock {
        for (y, row) in p.chunks_mut(w).enumerate() {
            for col in row {
                let c = *col & 0xffffff;
                *col = if c == BAR_GLASS {
                    alpha(0x101125, 132 - 62 * y as u32 / h as u32)
                } else {
                    0xff000000 | c
                };
            }
        }
        super::draw::sunrise(p, w, h);
        return;
    }
    let (left, right, dpi) = PLATE.with(Cell::get);
    let scale = dpi as f32 / 96.;
    let half = (right - left) as f32 * 0.5;
    let mid = (right + left) as f32 * 0.5;
    let cy = h as f32 / scale - 45.;
    let (sw, sh, offset) = unsafe {
        let mut mi: MONITORINFO = zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        let primary = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        GetMonitorInfoW(primary, &mut mi);
        (
            mi.rcMonitor.right.max(w as i32) as f32,
            mi.rcMonitor.bottom.max(h as i32) as f32,
            (mi.rcMonitor.bottom - mi.rcWork.bottom).max(0) as f32,
        )
    };
    wallpaper::with_ridge(|ridge| {
        for (y, row) in p.chunks_exact_mut(w).enumerate() {
            let v = (y as f32 + 0.5) / scale - cy;
            let qy = v.abs() - 15.;
            let t = (v + 39.) / 78.;
            for (x, px) in row.iter_mut().enumerate() {
                let c = *px & 0xffffff;
                if c != CLEAR && c != DOCK_GLASS {
                    *px = c | 0xff000000;
                    continue;
                }
                let u = (x as f32 + 0.5) / scale - mid;
                let qx = u.abs() - half + 24.;
                if qx > 31. || qy > 31. {
                    *px = 0;
                    continue;
                }
                let norm = (qx.max(0.).powi(2) + qy.max(0.).powi(2)).sqrt();
                let depth = 24. - norm - qx.max(qy).min(0.);
                if depth < -0.5 {
                    *px = alpha(0x05081c, (46. * (1. + depth / 7.).max(0.).powi(2)) as u32);
                    continue;
                }
                let edge = (1. - depth / 13.).clamp(0., 1.);
                let spec =
                    0.62 * (1. - depth / 1.65).max(0.) + 0.12 * edge.powi(5) + 0.04 * (1. - t);
                let mut tint = mix(0xaec6fa, 0x5268a3, t);
                let mut a: f32 = 88. + 28. * edge;
                if let Some(src) = ridge {
                    let warp = 10. * scale * edge * edge / norm.max(1.);
                    let sx =
                        (x as f32 + (sw - w as f32) * 0.5 - qx.max(0.) * u.signum() * warp) / sw;
                    let sy = (sh - (h - y) as f32 - offset - qy.max(0.) * v.signum() * warp) / sh;
                    let sample = |dx: f32| {
                        src[(sy.clamp(0., 0.9999) * 1280.) as usize * 2048
                            + ((sx + dx).clamp(0., 0.9999) * 2048.) as usize]
                    };
                    let base = mix(sample(0.), mix(sample(-0.006), sample(0.006), 0.5), 0.58);
                    tint = mix(base, 0xe2eaff, 0.21 - 0.09 * t);
                    a = 210.;
                }
                *px = alpha(
                    mix(tint, 0xffffff, spec),
                    (a.max(225. * spec) * (depth * scale + 0.5).clamp(0., 1.)) as u32,
                );
            }
        }
    })
}
fn sizes(width: i32, n: usize) -> (f64, f64) {
    let b = ((width - 52) as f64 / (n as f64 * 1.14 + 2.4))
        .floor()
        .clamp(12., 52.);
    (b, (b * 0.14).round())
}
impl App {
    pub fn desktop_bar(&self, c: &Canvas) {
        let w = c.width;
        c.block(-1, -1, w + 2, 32, 0, BAR_GLASS);
        let white = 0xffffff;
        self.hit(TOP, 0, 0, 42, 30, 13);
        let mut x = 42;
        let right = if w >= 500 { w - 172 } else { w - 8 };
        for (title, id) in [
            ("访达", 60),
            ("文件", 61),
            ("编辑", 62),
            ("显示", 63),
            ("前往", 64),
            ("窗口", 6),
            ("帮助", 65),
        ] {
            if x + 50 > right - 122 {
                break;
            }
            if self.bar_hover.get() == id {
                c.block(x + 1, 2, 48, 26, 6, 0x565b7d);
            }
            c.text(x, 0, 50, 30, title, 14, white, id == 60);
            self.hit(TOP, x, 0, 50, 30, id);
            x += 50;
        }
        for (i, (glyph, id)) in [("\u{e767}", 26), ("\u{e71d}", 2), ("\u{e721}", 3)]
            .iter()
            .enumerate()
        {
            let bx = right - 122 + 30 * i as i32;
            if bx >= x {
                c.symbol(bx, 0, 30, 30, glyph, 15, white);
                self.hit(TOP, bx, 0, 30, 30, *id);
            }
        }
        for (y, dx) in [(8, 2), (16, 10)] {
            c.block(right - 24, y, 16, 5, 3, white);
            c.block(right - 24 + dx, y + 1, 3, 3, 2, 0x1e2342);
        }
        self.hit(TOP, right - 32, 0, 32, 30, 1);
        if w >= 500 {
            c.text(right, 0, 159, 30, &self.clock.borrow(), 14, white, false);
            self.hit(TOP, right, 0, 172, 30, 4);
        }
    }
    pub fn desktop_dock(&self, c: &Canvas) {
        let items = self.dock_items();
        let n = items.len();
        let (base, gap) = sizes(c.width, n);
        let cfg = self.cfg.borrow();
        let mag = if self.low() || cfg.mode == Mode::Lite {
            1.
        } else {
            cfg.zoom as f64 / 100.
        };
        let x0 = (c.width as f64 - n as f64 * (base + gap) + gap - 2. * (gap + 1.)) * 0.5;
        let mut scales = self.scales.borrow_mut();
        scales.resize(n, 1.);
        let split = |i: usize| i == 2 || i == n - 3;
        let mut moving = false;
        let mut x = x0;
        for (i, s) in scales.iter_mut().enumerate() {
            if split(i) {
                x += gap + 1.;
            }
            let target = target_scale(self.hover_x.get() as f64, x + base / 2., base, mag);
            *s = if mag == 1. {
                1.
            } else {
                approach(*s, target, 0.34)
            };
            moving |= *s != target;
            x += base + gap;
        }
        let length = base * scales.iter().sum::<f64>() + gap * (n + 1) as f64 + 2.;
        let mut x = (c.width as f64 - length) * 0.5;
        let left = x.round() as i32 - 8;
        let bottom = c.height - 19;
        let top = c.height - 84;
        PLATE.with(|v| v.set((left, c.width - left, c.scale)));
        c.block(-2, -2, c.width + 4, c.height + 4, 0, CLEAR);
        c.block(left, top, c.width - 2 * left, 78, 24, DOCK_GLASS);
        let mut hint = None;
        for (i, (id, num, label)) in items.iter().enumerate() {
            if split(i) {
                c.block((x - gap / 2.).round() as i32, top + 11, 1, 56, 0, 0xa1afd3);
                x += gap + 1.;
            }
            let s = (scales[i] * base).round() as i32;
            let l = x.round() as i32;
            let mid = l + s / 2;
            c.tile(l, bottom - s, s, *num, label);
            if (*id == 4 && widgets::visible() && !self.low()) || (*id == 5 && self.wall.get() != 0)
            {
                c.block(mid - 2, bottom + 6, 4, 4, 2, 0xf5f6ff);
            }
            if self.hover.get() == *id {
                hint = Some((mid, label));
            }
            let y = top.min(bottom - s - 4);
            self.hit(
                DOCK,
                l - gap as i32 / 2,
                y,
                s + gap as i32,
                c.height - y - 6,
                *id,
            );
            x += s as f64 + gap;
        }
        if let Some((mid, title)) = hint {
            let width = (title.chars().count() as i32 * 14 + 28).clamp(58, 220);
            let l = (mid - width / 2).clamp(0, (c.width - width).max(0));
            let y = bottom - (base * scales.iter().copied().fold(1., f64::max)).ceil() as i32 - 39;
            c.block(l - 1, y - 1, width + 2, 30, 10, 0x848699);
            c.block(l, y, width, 28, 9, 0x272730);
            c.text(l + 6, y, width - 12, 28, title, 14, 0xffffff, false);
        }
        unsafe {
            if moving {
                SetTimer(self.dock.get(), 2, 16, None);
            } else {
                KillTimer(self.dock.get(), 2);
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dock_fits_with_magnification() {
        for n in 10..=15 {
            for width in [400, 560, 768, 1080] {
                let (b, g) = sizes(width, n);
                for i in 0..n {
                    let sum: f64 = (0..n)
                        .map(|j| b * target_scale((b + g) * i as f64, (b + g) * j as f64, b, 1.75))
                        .sum();
                    assert!(sum + g * (n + 1) as f64 + 18. <= width as f64);
                }
            }
        }
    }
}
// Rasterise the native icons once at a fixed resolution. GDI scales the
// premultiplied DIB for each hover frame; corners reveal the plate below.
const N: usize = 144;
struct Icon {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
}
impl Drop for Icon {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}
thread_local! {static ICONS:RefCell<std::collections::HashMap<usize,Icon>>=RefCell::new(std::collections::HashMap::new());}
fn pixel(i: usize, x: f32, y: f32) -> u32 {
    let (u, v) = (x - 0.5, y - 0.5);
    let r = u.hypot(v);
    let stroke = |a: f32, b: f32, k: f32| (a - b).abs() < k;
    let white = 0xffffff;
    match i {
        0 => {
            let part = 0.45 + 0.26 * (y - 0.55).powi(2);
            let mut c =
                if (y < 0.55 && x < part) || (y >= 0.55 && x < 0.555 + 0.22 * (y - 0.6).powi(2)) {
                    mix(0x65e7ff, 0x006ffc, y)
                } else {
                    mix(0xffffff, 0xc7e5ff, y)
                };
            if (stroke(x, 0.265, 0.02) || stroke(x, 0.735, 0.02)) && (0.23..0.365).contains(&y)
                || (stroke(y, 0.785 - 1.18 * u * u, 0.019) && u.abs() < 0.335)
                || (stroke(x, part, 0.011) && y < 0.55)
                || (stroke(y, 0.55, 0.011) && (part..0.565).contains(&x))
                || (stroke(x, 0.555 + 0.22 * (y - 0.6).powi(2), 0.011) && y > 0.55)
            {
                c = 0x102947
            }
            c
        }
        41 => {
            let d = (u + 0.074).hypot(v + 0.079);
            if stroke(d, 0.235, 0.036) || (stroke(u, v, 0.047) && (0.105..0.32).contains(&u)) {
                white
            } else if d < 0.21 {
                mix(0x9efaff, 0x267acf, y)
            } else {
                mix(0x4cceff, 0x144bdf, y)
            }
        }
        43 => {
            let teeth = (12. * v.atan2(u)).cos();
            if r > 0.445 {
                mix(0xe4e7ef, 0x979fae, y)
            } else if r < 0.115 {
                0x343946
            } else if r < 0.175
                || stroke(r, 0.285, 0.023)
                || (r < 0.342 + 0.043 * teeth && r > 0.26)
                || (r < 0.28 && (6. * v.atan2(u)).cos() > 0.78)
            {
                mix(white, 0x9198a7, y)
            } else if r > 0.402 {
                mix(0x848997, 0xf0f2fb, y)
            } else {
                mix(0x191e2a, 0x565966, y)
            }
        }
        44 => {
            let mut c = white;
            for j in 0..8 {
                let a = j as f32 * std::f32::consts::FRAC_PI_4;
                let (s, t) = a.sin_cos();
                let b = (u * s - v * t - 0.225) / 0.21;
                let k = (u * t + v * s) / 0.121;
                if b * b + k * k < 1. {
                    c = mix(
                        c,
                        [
                            0xffb319, 0xff7624, 0xff254b, 0xd940b9, 0x7257ed, 0x158cff, 0x1fc58a,
                            0xa2d915,
                        ][j],
                        0.8,
                    );
                }
            }
            c
        }
        2 => {
            if v.abs() > 0.475 || u.abs() > 0.475 {
                return mix(0x92969d, 0x494e56, y);
            }
            if y < 0.27 {
                if stroke((x - 0.768).hypot((y - 0.15) * 0.76), 0.047, 0.012) {
                    return white;
                }
                return mix(0x52575f, 0x41464d, y * 3.);
            }
            let dx = (x - 0.177)
                .rem_euclid(0.215)
                .min((0.177 - x).rem_euclid(0.215));
            let dy = (y - 0.35)
                .rem_euclid(0.179)
                .min((0.35 - y).rem_euclid(0.179));
            if (0.081..0.922).contains(&x) && dx.hypot(dy) < 0.077 {
                if x > 0.717 {
                    return if (dy < 0.011 && dx < 0.045) || (y < 0.416 && dy < 0.045 && dx < 0.011)
                    {
                        white
                    } else {
                        0xff9f09
                    };
                }
                return if y < 0.432 { 0xc5c7ca } else { 0x73757b };
            }
            0x303137
        }
        3 => {
            if u.abs() > 0.445 || v.abs() > 0.44 {
                mix(0xeeeeef, 0x757580, y)
            } else if (stroke((y - 0.47).abs(), 0.42 - x, 0.03) && (0.23..0.42).contains(&x))
                || (stroke(y, 0.65, 0.023) && (0.45..0.74).contains(&x))
            {
                white
            } else {
                mix(0x41414a, 0x07080a, y)
            }
        }
        4 => {
            let h = 0.57 - 0.33 * (1. - (x - 0.5).abs() * 15.).max(0.)
                + 0.16 * (1. - (x - 0.585).abs() * 18.).max(0.)
                - 0.1 * (1. - (x - 0.3).abs() * 13.).max(0.);
            if u.abs() > 0.438 || v.abs() > 0.435 {
                mix(0xebeff3, 0x9097a5, y)
            } else if stroke(
                y,
                h,
                if (0.434..0.514).contains(&x) {
                    0.062
                } else if (0.51..0.64).contains(&x) {
                    0.045
                } else {
                    0.018
                },
            ) {
                0x77ffb3
            } else if (x * 9.).fract() < 0.06 || (y * 9.).fract() < 0.06 {
                0x354459
            } else {
                mix(0x263544, 0x09101d, y)
            }
        }
        40 => {
            let (a, b) = (x * 3.9 - 0.45, y * 3.9 - 0.45);
            if a >= 0.
                && b >= 0.
                && a < 3.
                && b < 3.
                && ((a.fract() - 0.5).abs().powi(4) + (b.fract() - 0.5).abs().powi(4)) < 0.018
            {
                mix(
                    [
                        0xff5b45, 0xffad06, 0x11ce76, 0x12a6ff, 0x695eff, 0xff426e, 0x27bfc3,
                        0x236aff, 0xa658fb,
                    ][b as usize * 3 + a as usize],
                    white,
                    0.22 * (1. - b.fract()),
                )
            } else {
                mix(white, 0xd9dbe4, y)
            }
        }
        1 => {
            if y < 0.25 {
                mix(0xffca30, 0xffb615, y)
            } else if (0.32..0.93).contains(&y) && ((y - 0.3) * 6.8).fract() < 0.07 {
                0xc3cad6
            } else {
                mix(0xfffef6, white, y)
            }
        }
        _ => white,
    }
}
unsafe fn raster(i: usize) -> Option<Icon> {
    let mut info: BITMAPINFO = zeroed();
    let b = &mut info.bmiHeader;
    b.biSize = 40;
    b.biWidth = N as i32;
    b.biHeight = -(N as i32);
    b.biPlanes = 1;
    b.biBitCount = 32;
    let dc = CreateCompatibleDC(null_mut());
    if dc.is_null() {
        return None;
    }
    let mut bits = null_mut();
    let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if bitmap.is_null() {
        DeleteDC(dc);
        return None;
    }
    let old = SelectObject(dc, bitmap);
    for (k, p) in std::slice::from_raw_parts_mut(bits.cast::<u32>(), N * N)
        .iter_mut()
        .enumerate()
    {
        let x = ((k % N) as f32 + 0.5) / N as f32;
        let y = ((k / N) as f32 + 0.5) / N as f32;
        let d = 0.235
            - ((x - 0.5).abs() - 0.265)
                .max(0.)
                .hypot(((y - 0.5).abs() - 0.265).max(0.));
        let c = mix(pixel(i, x, y), 0xffffff, 0.42 * (1. - d * 55.).max(0.));
        *p = alpha(c, (255. * (d * N as f32 + 0.5).clamp(0., 1.)) as u32);
    }
    Some(Icon { dc, bitmap, old })
}
pub fn art(canvas: &Canvas, x: i32, y: i32, s: i32, i: usize) -> bool {
    if !matches!(i, 0..=4 | 40 | 41 | 43 | 44) {
        return false;
    }
    ICONS.with(|pool| {
        let mut pool = pool.borrow_mut();
        let icon = match pool.entry(i) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                if let Some(v) = unsafe { raster(i) } {
                    e.insert(v)
                } else {
                    return false;
                }
            }
        };
        let px = |v: i32| (v * canvas.scale + 48) / 96;
        unsafe {
            GdiAlphaBlend(
                canvas.dc,
                px(x),
                px(y),
                px(s),
                px(s),
                icon.dc,
                0,
                0,
                N as i32,
                N as i32,
                BLENDFUNCTION {
                    BlendOp: 0,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: 1,
                },
            ) != 0
        }
    })
}
