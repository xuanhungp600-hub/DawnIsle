//! Optional desktop child. All entry points run on the application's UI thread.
//! The shell owns both the desktop and icon windows. We only move our own child.

use std::{
    cell::RefCell,
    mem::{size_of, zeroed},
    ptr::{null, null_mut},
};
use windows::core::{IUnknown, Interface};
use windows_sys::{
    w,
    Win32::{
        Foundation::*,
        Graphics::{Gdi::*, GdiPlus as gp},
        System::LibraryLoader::GetModuleHandleW,
        UI::{Shell::SHCreateMemStream, WindowsAndMessaging::*},
    },
};

const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_FRAMES: usize = 240;
const CLASS: *const u16 = w!("DawnIsle.Wallpaper.v1");
const TICK: usize = 1;

thread_local! {
    static ACTIVE: RefCell<Option<Layer>> = const { RefCell::new(None) };
}

enum Content {
    Image(Photo),
    Twilight(Twilight),
    Ridge(Vec<u32>),
}

struct Layer {
    window: HWND,
    paused: bool,
    content: Content,
}

impl Layer {
    unsafe fn arm(&self) -> bool {
        if self.paused {
            return true;
        }
        let ms = match &self.content {
            Content::Image(photo) if photo.delays.len() > 1 => photo.delays[photo.frame],
            Content::Image(_) | Content::Ridge(_) => return true,
            Content::Twilight(_) => 180,
        };
        SetTimer(self.window, TICK, ms, None) != 0
    }

    unsafe fn advance(&mut self) {
        if self.paused {
            return;
        }
        match &mut self.content {
            Content::Image(photo) if photo.delays.len() > 1 => {
                if !photo.next() || !self.arm() {
                    KillTimer(self.window, TICK);
                    return;
                }
            }
            Content::Image(_) | Content::Ridge(_) => return,
            Content::Twilight(scene) => scene.next(),
        }
        InvalidateRect(self.window, null(), 0);
    }
}

unsafe fn size_of_window(hwnd: HWND) -> Option<(i32, i32)> {
    let mut rect: RECT = zeroed();
    if GetClientRect(hwnd, &mut rect) == 0
        || !(1..=32768).contains(&rect.right)
        || !(1..=32768).contains(&rect.bottom)
    {
        None
    } else {
        Some((rect.right, rect.bottom))
    }
}

unsafe fn owner(hwnd: HWND) -> u32 {
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    pid
}

/// Accept only the current shell's desktop hierarchy. Some builds host icons
/// in Progman, some in a separate WorkerW. Never force creation of a WorkerW.
unsafe fn desktop() -> Option<(HWND, HWND)> {
    let shell = GetShellWindow();
    if shell.is_null() {
        return None;
    }
    let pid = owner(shell);
    if pid == 0 {
        return None;
    }
    let mut host = FindWindowW(w!("Progman"), null());
    let mut worker = null_mut();
    for _ in 0..64 {
        if !host.is_null() && owner(host) == pid && IsWindowVisible(host) != 0 {
            let icons = FindWindowExW(host, null_mut(), w!("SHELLDLL_DefView"), null());
            if !icons.is_null() && owner(icons) == pid {
                let (width, height) = size_of_window(host)?;
                // Prefer an existing, equally sized wallpaper-only surface below the icons.
                let inner = FindWindowExW(host, icons, w!("WorkerW"), null());
                let lower = FindWindowExW(null_mut(), host, w!("WorkerW"), null());
                for candidate in [inner, lower] {
                    if !candidate.is_null()
                        && owner(candidate) == pid
                        && IsWindowVisible(candidate) != 0
                        && size_of_window(candidate) == Some((width, height))
                        && FindWindowExW(candidate, null_mut(), w!("SHELLDLL_DefView"), null())
                            .is_null()
                        && GetWindow(candidate, GW_CHILD).is_null()
                    {
                        return Some((candidate, HWND_TOP));
                    }
                }
                // Keep the existing icon view above us. No change to shell styles or settings.
                return Some((host, icons));
            }
        }
        worker = FindWindowExW(null_mut(), worker, w!("WorkerW"), null());
        if worker.is_null() {
            break;
        }
        host = worker;
    }
    None
}

/// Check the input in memory before replacing any existing imported asset.
pub fn validate(bytes: &[u8]) -> Result<(), String> {
    Photo::load(bytes, true).map(drop)
}

pub fn start(bytes: Option<&[u8]>, animated: bool) -> Result<(), String> {
    if crate::IS_LITE && animated {
        return Err("简洁版仅支持静态壁纸".into());
    }
    let content = match bytes {
        Some(data) => Content::Image(Photo::load(data, animated)?),
        None if animated => Content::Twilight(Twilight::new()),
        None => Content::Ridge(ridge()),
    };
    unsafe {
        let instance = GetModuleHandleW(null());
        let class = WNDCLASSW {
            hInstance: instance,
            lpfnWndProc: Some(wall_proc),
            lpszClassName: CLASS,
            ..zeroed()
        };
        if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
            return Err("无法创建壁纸窗口类。".into());
        }
        stop();
        let (parent, below) =
            desktop().ok_or("找不到兼容的资源管理器桌面层。原系统壁纸保持不变。")?;
        if IsHungAppWindow(parent) != 0 || IsHungAppWindow(GetShellWindow()) != 0 {
            return Err("资源管理器未响应，暂不能显示壁纸。".into());
        }
        let (width, height) = size_of_window(parent).ok_or("桌面尺寸不可用。")?;
        let window = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_NOPARENTNOTIFY,
            CLASS,
            w!("壁纸"),
            WS_CHILD | WS_CLIPSIBLINGS,
            0,
            0,
            width,
            height,
            parent,
            null_mut(),
            instance,
            null(),
        );
        if window.is_null() {
            return Err("无法挂载桌面图层，请检查虚拟机中的桌面布局和缩放。".into());
        }
        let layer = Layer {
            window,
            content,
            paused: false,
        };
        if !layer.arm() {
            DestroyWindow(window);
            return Err("动态壁纸定时器启动失败。".into());
        }
        ACTIVE.with(|slot| *slot.borrow_mut() = Some(layer));
        if SetWindowPos(
            window,
            below,
            0,
            0,
            width,
            height,
            SWP_NOACTIVATE | SWP_SHOWWINDOW,
        ) == 0
            || IsWindowVisible(window) == 0
        {
            stop();
            return Err("桌面图层不可用，请先关闭其他桌面组件。".into());
        }
        InvalidateRect(window, null(), 0);
    }
    Ok(())
}

pub fn pause(paused: bool) {
    ACTIVE.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            return;
        };
        if let Some(layer) = slot.as_mut() {
            if layer.paused == paused {
                return;
            }
            layer.paused = paused;
            unsafe {
                if paused {
                    KillTimer(layer.window, TICK);
                } else {
                    layer.arm();
                }
            }
        }
    });
}

pub fn stop() {
    let old = ACTIVE.with(|slot| slot.borrow_mut().take());
    if let Some(layer) = old {
        unsafe {
            KillTimer(layer.window, TICK);
            DestroyWindow(layer.window);
        }
    }
}

unsafe extern "system" fn wall_proc(window: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_ERASEBKGND => 1,
        WM_TIMER if wp == TICK => {
            ACTIVE.with(|slot| {
                if let Ok(mut state) = slot.try_borrow_mut() {
                    if let Some(layer) = state.as_mut().filter(|x| x.window == window) {
                        layer.advance();
                    }
                }
            });
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = zeroed();
            let dc = BeginPaint(window, &mut ps);
            if !dc.is_null() {
                ACTIVE.with(|slot| {
                    let Ok(state) = slot.try_borrow() else { return };
                    let Some(layer) = state.as_ref().filter(|x| x.window == window) else {
                        return;
                    };
                    let Some((w, h)) = size_of_window(window) else {
                        return;
                    };
                    match &layer.content {
                        Content::Image(photo) => photo.draw(dc, w, h),
                        Content::Twilight(scene) => scene.draw(dc, w, h),
                        Content::Ridge(pixels) => paint_ridge(dc, w, h, pixels),
                    }
                });
                EndPaint(window, &ps);
            }
            0
        }
        WM_NCDESTROY => {
            ACTIVE.with(|slot| {
                if let Ok(mut state) = slot.try_borrow_mut() {
                    if state.as_ref().is_some_and(|x| x.window == window) {
                        state.take();
                    }
                }
            });
            DefWindowProcW(window, msg, wp, lp)
        }
        _ => DefWindowProcW(window, msg, wp, lp),
    }
}

// Check dimensions *before* calling the system decoder. Never accept metafiles,
// embedded colour-profile paths or inputs outside the advertised raster types.
fn valid_size(width: u32, height: u32) -> bool {
    (1..=16384).contains(&width)
        && (1..=16384).contains(&height)
        && u64::from(width) * u64::from(height) <= 36_000_000
}

fn word(data: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(i..i + 2)?.try_into().ok()?))
}

fn header(bytes: &[u8]) -> Option<(u32, u32, Vec<u32>)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR") {
        let width = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
        let height = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
        return valid_size(width, height).then_some((width, height, vec![]));
    }
    if bytes.starts_with(b"BM") {
        // Only accept Windows BITMAPINFOHEADER, V4 or V5. Reject linked profiles.
        let dib = u32::from_le_bytes(bytes.get(14..18)?.try_into().ok()?);
        if !matches!(dib, 40 | 108 | 124)
            || (dib >= 108 && matches!(bytes.get(70..74)?, b"KNIL" | b"LINK"))
        {
            return None;
        }
        let width = u32::from_le_bytes(bytes.get(18..22)?.try_into().ok()?);
        let height = i32::from_le_bytes(bytes.get(22..26)?.try_into().ok()?).unsigned_abs();
        return valid_size(width, height).then_some((width, height, vec![]));
    }
    if bytes.starts_with(&[0xff, 0xd8]) {
        // Baseline, extended and progressive JPEG.
        let be = |at: usize| -> Option<u16> { Some(word(bytes, at)?.swap_bytes()) };
        let mut i = 2;
        while bytes.get(i)? == &0xff {
            while bytes.get(i)? == &0xff {
                i += 1;
            }
            let marker = *bytes.get(i)?;
            i += 1;
            let len = be(i)? as usize;
            if len < 2 || len > bytes.len() - i {
                return None;
            }
            if matches!(marker, 0xc0..=0xc2) && len >= 8 {
                let (w, h) = (u32::from(be(i + 5)?), u32::from(be(i + 3)?));
                return valid_size(w, h).then_some((w, h, vec![]));
            }
            if matches!(marker, 0xd9 | 0xda) {
                return None;
            }
            i += len;
        }
    }
    if !bytes.starts_with(b"GIF89a") && !bytes.starts_with(b"GIF87a") {
        return None;
    }
    let (w, h) = (u32::from(word(bytes, 6)?), u32::from(word(bytes, 8)?));
    if !valid_size(w, h) {
        return None;
    }
    let table_size = |flags: u8| -> usize {
        if flags & 0x80 == 0 {
            0
        } else {
            6 << (flags & 7)
        }
    };
    let mut i = 13 + table_size(*bytes.get(10)?);
    let mut delays = Vec::new();
    let mut delay = 100;
    loop {
        match *bytes.get(i)? {
            0x3b if !delays.is_empty() => return Some((w, h, delays)),
            0x21 => {
                i += 2;
                if *bytes.get(i - 1)? == 0xf9 && *bytes.get(i)? == 4 {
                    delay = (u32::from(word(bytes, i + 2)?) * 10).max(100);
                }
            }
            0x2c => {
                let x = u32::from(word(bytes, i + 1)?);
                let y = u32::from(word(bytes, i + 3)?);
                let fw = u32::from(word(bytes, i + 5)?);
                let fh = u32::from(word(bytes, i + 7)?);
                if fw == 0
                    || fh == 0
                    || x + fw > w
                    || y + fh > h
                    || delays.len() >= MAX_FRAMES
                    || (delays.len() as u64 + 1) * u64::from(w * h) > 96_000_000
                {
                    return None;
                }
                delays.push(delay);
                delay = 100;
                i += 11 + table_size(*bytes.get(i + 9)?);
            }
            _ => return None,
        }
        // Skip variable-length extension or image sub-blocks.
        loop {
            let count = *bytes.get(i)? as usize;
            i += 1 + count;
            if count == 0 {
                break;
            }
        }
    }
}

struct Photo {
    token: usize,
    image: *mut gp::GpImage,
    _stream: IUnknown,
    width: u32,
    height: u32,
    delays: Vec<u32>,
    frame: usize,
}

impl Drop for Photo {
    fn drop(&mut self) {
        unsafe {
            if !self.image.is_null() {
                gp::GdipDisposeImage(self.image);
            }
            gp::GdiplusShutdown(self.token);
            // _stream outlives the image and is released automatically.
        }
    }
}

impl Photo {
    fn load(bytes: &[u8], animated: bool) -> Result<Self, String> {
        if bytes.len() > MAX_BYTES {
            return Err("壁纸文件超过 32 MiB。".into());
        }
        let (width, height, mut delays) =
            header(bytes).ok_or("图片格式、尺寸或动画帧数不符合要求，请参阅壁纸说明。")?;
        if !animated {
            delays.clear();
        }
        unsafe {
            let raw = SHCreateMemStream(bytes.as_ptr(), bytes.len() as u32);
            if raw.is_null() {
                return Err("无法为壁纸分配内存。".into());
            }
            let stream = IUnknown::from_raw(raw);
            let mut token = 0;
            let input = gp::GdiplusStartupInput {
                GdiplusVersion: 1,
                SuppressExternalCodecs: 1,
                ..zeroed()
            };
            if gp::GdiplusStartup(&mut token, &input, null_mut()) != 0 {
                return Err("Windows 图片组件启动失败。".into());
            }
            let mut photo = Self {
                token,
                image: null_mut(),
                _stream: stream,
                width,
                height,
                delays,
                frame: 0,
            };
            let (mut w, mut h, mut frames) = (0, 0, 0);
            if gp::GdipLoadImageFromStream(raw, &mut photo.image) != 0
                || photo.image.is_null()
                || gp::GdipGetImageWidth(photo.image, &mut w) != 0
                || gp::GdipGetImageHeight(photo.image, &mut h) != 0
                || (w, h) != (width, height)
            {
                return Err("Windows 无法解码此图片，请检查文件。".into());
            }
            if photo.delays.len() > 1
                && (gp::GdipImageGetFrameCount(photo.image, &gp::FrameDimensionTime, &mut frames)
                    != 0
                    || frames as usize != photo.delays.len())
            {
                return Err("GIF 动画帧不一致，请换用其他图片。".into());
            }
            Ok(photo)
        }
    }

    unsafe fn next(&mut self) -> bool {
        self.frame = (self.frame + 1) % self.delays.len();
        gp::GdipImageSelectActiveFrame(self.image, &gp::FrameDimensionTime, self.frame as u32) == 0
    }

    unsafe fn draw(&self, dc: HDC, w: i32, h: i32) {
        // Render into a temporary DC to avoid flicker around transparent areas.
        let buffer = CreateCompatibleDC(dc);
        if buffer.is_null() {
            return;
        }
        let bitmap = CreateCompatibleBitmap(dc, w, h);
        if bitmap.is_null() {
            DeleteDC(buffer);
            return;
        }
        let old = SelectObject(buffer, bitmap);
        let mut g = null_mut();
        if gp::GdipCreateFromHDC(buffer, &mut g) == 0 {
            gp::GdipGraphicsClear(g, 0xff132448);
            gp::GdipSetInterpolationMode(g, gp::InterpolationModeBilinear);
            let ratio = (self.width as f32 / w as f32).min(self.height as f32 / h as f32);
            let sw = (w as f32 * ratio).round().max(1.) as i32;
            let sh = (h as f32 * ratio).round().max(1.) as i32;
            let sx = (self.width as i32 - sw) / 2;
            let sy = (self.height as i32 - sh) / 2;
            let ok = gp::GdipDrawImageRectRectI(
                g,
                self.image,
                0,
                0,
                w,
                h,
                sx,
                sy,
                sw,
                sh,
                gp::UnitPixel,
                null(),
                0,
                null_mut(),
            ) == 0;
            gp::GdipDeleteGraphics(g);
            if ok {
                BitBlt(dc, 0, 0, w, h, buffer, 0, 0, SRCCOPY);
            }
        }
        SelectObject(buffer, old);
        DeleteObject(bitmap);
        DeleteDC(buffer);
    }
}

const SKY_W: usize = 960;
const SKY_H: usize = 540;
const SEA: usize = 336;
const SUN: f32 = 636.0;

/// Dusk over water. Compute the sky and ridgelines once. Only the narrow
/// reflection and the star points need updating on successive frames.
struct Twilight {
    pixels: Vec<u32>,
    time: f32,
}

fn mix(a: u32, b: u32, p: f32) -> u32 {
    let t = (p.clamp(0., 1.) * 256.) as u32;
    let u = 256 - t;
    let rb = ((a & 0xff00ff) * u + (b & 0xff00ff) * t) & 0xff00ff00;
    let g = ((a & 0x00ff00) * u + (b & 0x00ff00) * t) & 0x00ff0000;
    (rb | g) >> 8
}

fn rand01(x: u32) -> f32 {
    let seed = (x ^ x.rotate_left(11)).wrapping_mul(0x9e3779b1);
    (seed ^ (seed >> 16)) as f32 / u32::MAX as f32
}

const RIDGE_W: usize = 2048;
const RIDGE_H: usize = 1280;
// Render a static set of overlapping, backlit folds once per explicit selection.

#[cfg(feature = "lite")]
pub fn with_ridge(f: impl FnOnce(Option<&[u32]>)) {
    ACTIVE.with(|slot| {
        let layer = slot.try_borrow().ok();
        let src = layer
            .as_deref()
            .and_then(|item| item.as_ref())
            .and_then(|v| match &v.content {
                Content::Ridge(px) => Some(px.as_slice()),
                _ => None,
            });
        f(src);
    });
}
// The backdrop is generated once per selection, with no disk or network assets.
fn silk() -> Vec<u32> {
    let mut out = vec![0; RIDGE_W * RIDGE_H];
    for ix in 0..RIDGE_W {
        let x = ix as f32 / RIDGE_W as f32;
        let arc = 0.94 - 0.82 * x + 0.117 * (5.9 * x - 0.85).sin();
        let folds = [
            (arc - 0.24, 0xe4b5ff, 0x9456ee, 0x3b27be, 0.31),
            (arc - 0.135, 0xe8aeff, 0xbe70fa, 0x3524ab, 0.23),
            (arc, 0xd9f5ff, 0x638eff, 0x101986, 0.265),
            (
                arc + 0.068 + 0.149 * (2.8 * x + 0.7).sin(),
                0xa7edff,
                0x295ded,
                0x0c166d,
                0.32,
            ),
            (
                1.29 - 0.86 * x + 0.05 * (8. * x).cos(),
                0x84faff,
                0x12a7fb,
                0x1232b3,
                0.245,
            ),
            (
                1.36 - 0.51 * x - 0.17 * (5.8 * x).sin(),
                0xa5e9ff,
                0x4d74ff,
                0x161585,
                0.28,
            ),
        ];
        for y in 0..RIDGE_H {
            let t = y as f32 / RIDGE_H as f32;
            let mut c = mix(0x120f59, 0x7952f8, (t * 1.14 + 0.17 * x).sqrt());
            for (curve, rim, body, shade, b) in folds {
                let d = t - curve;
                if d >= 0. {
                    let q = (d / b).clamp(0., 1.);
                    let base = mix(body, shade, q * (2. - q));
                    c = mix(base, rim, 0.72 / (1. + d * 110.) + 0.23 / (1. + d * 580.));
                } else if d > -0.19 {
                    c = mix(c, 0x07104f, 0.52 * (1. + d / 0.19).powi(2));
                }
            }
            out[y * RIDGE_W + ix] = c;
        }
    }
    out
}

fn ridge() -> Vec<u32> {
    if crate::IS_LITE {
        return silk();
    }
    let mut pixels = vec![0; RIDGE_W * RIDGE_H];
    for ix in 0..RIDGE_W {
        let x = ix as f32 / RIDGE_W as f32;
        let curves = [
            (
                0.23 + 0.19 * (3.9 * x + 0.35).sin(),
                0xffd3c6,
                0xbd6196,
                0x653684,
            ),
            (
                0.44 - 0.29 * (3.9 * x - 2.00).sin(),
                0xff8f94,
                0xd34580,
                0x55247e,
            ),
            (
                0.54 - 0.23 * (5.0 * x + 0.45).sin(),
                0xeaa4ff,
                0x875aea,
                0x362682,
            ),
            (
                0.69 - 0.32 * (4.6 * x - 3.12).sin(),
                0x95d2ff,
                0x2956ce,
                0x172671,
            ),
            (
                0.76 + 0.17 * (5.1 * x + 3.75).sin(),
                0x90fcfb,
                0x237dd2,
                0x112773,
            ),
            (
                0.97 - 0.26 * (4.1 * x - 1.8).sin(),
                0x74bffe,
                0x304ebf,
                0x141d63,
            ),
        ];
        for iy in 0..RIDGE_H {
            let y = iy as f32 / RIDGE_H as f32;
            let glow =
                (1. - ((x - 0.66) * (x - 0.66) * 2.7 + (y - 0.32) * (y - 0.32) * 4.)).max(0.);
            let mut color = mix(
                mix(0x423b9f, 0xf78dc2, y * 2. + x * 0.45),
                0xffdcaa,
                glow * glow,
            );
            for (k, &(line, rim, body, shade)) in curves.iter().enumerate() {
                let d = y - line;
                if d >= 0. {
                    let pos = (x * 0.78 + k as f32 * 0.37).fract();
                    let a = (pos - 0.5).abs() * 2.;
                    let scale = 0.055 + 0.23 * a;
                    let light = 1. / (1. + d * 14. / (0.5 + a));
                    let toned = mix(body, shade, (d / scale * 0.58 + 0.42 * (1. - a)).min(1.));
                    let c = mix(toned, rim, light * light * 0.83);
                    color = mix(color, c, d * RIDGE_H as f32);
                } else if d > -0.12 {
                    let t = (1. + d / 0.12).max(0.);
                    color = mix(color, shade, 0.33 * t * t);
                }
            }
            pixels[iy * RIDGE_W + ix] = color;
        }
    }
    pixels
}
unsafe fn paint_ridge(dc: HDC, w: i32, h: i32, pixels: &[u32]) {
    let mut info: BITMAPINFO = zeroed();
    let hdr = &mut info.bmiHeader;
    hdr.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    hdr.biWidth = RIDGE_W as i32;
    hdr.biHeight = -(RIDGE_H as i32);
    hdr.biPlanes = 1;
    hdr.biBitCount = 32;
    SetStretchBltMode(dc, HALFTONE);
    SetBrushOrgEx(dc, 0, 0, null_mut());
    StretchDIBits(
        dc,
        0,
        0,
        w,
        h,
        0,
        0,
        RIDGE_W as i32,
        RIDGE_H as i32,
        pixels.as_ptr().cast(),
        &info,
        DIB_RGB_COLORS,
        SRCCOPY,
    );
}

fn ocean(y: usize) -> u32 {
    mix(
        0x817c9f,
        0x101f41,
        ((y - SEA) as f32 / (SKY_H - SEA) as f32).sqrt(),
    )
}

impl Twilight {
    fn new() -> Self {
        let mut scene = Self {
            pixels: vec![0; SKY_W * SKY_H],
            time: 0.,
        };
        for y in 0..SEA {
            let t = y as f32 / SEA as f32;
            let sky = if t < 0.47 {
                mix(0x132448, 0x726ba1, t / 0.47)
            } else {
                mix(0x726ba1, 0xffb190, (t - 0.47) / 0.53)
            };
            for x in 0..SKY_W {
                let dx = x as f32 - SUN;
                let dy = y as f32 - 211.;
                let d = (dx * dx + dy * dy).sqrt();
                let glow = (1. - d / 236.).max(0.);
                let colour = mix(sky, 0xffc29e, glow * glow);
                scene.pixels[y * SKY_W + x] = mix(colour, 0xffedc5, 47.5 - d);
            }
        }
        for (i, colour) in [0x9a7391, 0x655d87, 0x424670, 0x283455].iter().enumerate() {
            for x in 0..SKY_W {
                let s = x as f32 + i as f32 * 109.;
                let ridge = 281.
                    + 25. * i as f32
                    + 24. * (s / 86.).sin()
                    + 10. * (s / 35.).cos()
                    + 3. * (s / 8.).sin()
                    + 1.2 * (s / 2.6).sin()
                    - 0.00014 * (x as f32 - SUN).powi(2);
                for y in (ridge as usize)..SEA {
                    scene.pixels[y * SKY_W + x] = mix(*colour, 0xe4a299, (y as f32 - ridge) / 310.);
                }
            }
        }
        for y in SEA..SKY_H {
            scene.pixels[y * SKY_W..(y + 1) * SKY_W].fill(ocean(y));
        }
        scene.next();
        scene
    }

    fn next(&mut self) {
        let t = self.time;
        self.time = (self.time + 0.135) % 2000.;
        for i in 1..=108 {
            let x = (rand01(i * 7) * (SKY_W - 1) as f32) as usize;
            let y = (rand01(i * 17) * 147.) as usize;
            self.pixels[y * SKY_W + x] = mix(0x786a99, 0xffebd6, 0.5 + 0.43 * (i as f32 + t).sin());
        }
        for y in SEA..SKY_H {
            let depth = (y - SEA) as f32 / (SKY_H - SEA) as f32;
            let phase = rand01(y as u32) * 24.;
            let wave = (phase + t * 1.5).sin();
            let centre = SUN + (phase - t).sin() * (12. + 60. * depth);
            let radius = 44. + 25. * wave + 30. * depth;
            let water = ocean(y);
            let glint = mix(water, 0xffcd9b, (0.55 + 0.4 * wave) * (1. - depth));
            for x in 454..818 {
                let distance = (x as f32 - centre).abs();
                self.pixels[y * SKY_W + x] = mix(water, glint, (radius - distance) / radius);
            }
        }
    }

    unsafe fn draw(&self, dc: HDC, w: i32, h: i32) {
        let mut info: BITMAPINFO = zeroed();
        let header = &mut info.bmiHeader;
        header.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        header.biWidth = SKY_W as i32;
        header.biHeight = -(SKY_H as i32);
        header.biPlanes = 1;
        header.biBitCount = 32;
        header.biCompression = BI_RGB;
        SetStretchBltMode(dc, HALFTONE);
        SetBrushOrgEx(dc, 0, 0, null_mut());
        StretchDIBits(
            dc,
            0,
            0,
            w,
            h,
            0,
            0,
            SKY_W as i32,
            SKY_H as i32,
            self.pixels.as_ptr().cast(),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edition_wallpaper_policy() {
        if crate::IS_LITE {
            assert!(start(None, true).is_err());
        }
        assert_eq!(RIDGE_W * RIDGE_H, 2621440);
    }
    #[test]
    fn parses_supported_headers_and_rejects_oversize() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x07\x80\0\0\x04\x38";
        assert_eq!(header(png), Some((1920, 1080, vec![])));
        let jpg = b"\xff\xd8\xff\xe0\0\x03\0\xff\xc2\0\x08\x08\0\x03\0\x05\0";
        assert_eq!(header(jpg), Some((5, 3, vec![])));
        let mut bmp = [0u8; 80];
        bmp[..2].copy_from_slice(b"BM");
        bmp[14] = 40;
        bmp[18] = 2;
        bmp[22] = 3;
        assert_eq!(header(&bmp), Some((2, 3, vec![])));
        bmp[14] = 124;
        bmp[70..74].copy_from_slice(b"KNIL");
        assert!(header(&bmp).is_none());
        assert!(!valid_size(16384, 16384));
        assert!(header(b"<svg>").is_none());
        for example in [&png[..], &jpg[..]] {
            for n in 0..example.len() {
                assert!(header(&example[..n]).is_none());
            }
        }
    }

    #[test]
    fn gif_limits_and_timing() {
        let mut gif = b"GIF89a\x01\0\x01\0\0\0\0".to_vec();
        let frame = b"\x2c\0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0";
        gif.extend_from_slice(frame);
        gif.extend_from_slice(b"\x21\xf9\x04\0\x19\0\0\0");
        gif.extend_from_slice(frame);
        gif.push(0x3b);
        assert_eq!(header(&gif), Some((1, 1, vec![100, 250])));
        for n in 0..gif.len() {
            assert!(header(&gif[..n]).is_none());
        }
        gif.pop();
        for _ in 0..MAX_FRAMES {
            gif.extend_from_slice(frame);
        }
        gif.push(0x3b);
        assert!(header(&gif).is_none());
    }

    #[test]
    fn twilight_moves_without_growing_its_buffer() {
        let mut scene = Twilight::new();
        let old = scene.pixels.clone();
        let capacity = scene.pixels.capacity();
        scene.next();
        assert_ne!(old[SEA * SKY_W..], scene.pixels[SEA * SKY_W..]);
        assert_eq!(scene.pixels.capacity(), capacity);
    }
}
