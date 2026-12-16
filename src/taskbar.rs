//! Only change the visibility of an existing Explorer primary tray window.
//! A marker is persisted BEFORE hiding it. Never change appbar state or work area.
use crate::{storage, wide};
use std::ptr::null;
use windows_sys::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};
const FLAG: &str = "Data/restore.flag";
fn primary() -> Result<HWND, String> {
    unsafe {
        let h = FindWindowW(wide("Shell_TrayWnd").as_ptr(), null());
        let mut pid = 0;
        let mut shell = 0;
        GetWindowThreadProcessId(h, &mut pid);
        GetWindowThreadProcessId(GetShellWindow(), &mut shell);
        if h.is_null() || pid == 0 || pid != shell {
            return Err("未找到资源管理器的主任务栏，请稍后重试".into());
        }
        Ok(h)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tray {
    pid: u32,
    window: HWND,
}
impl Tray {
    fn current() -> Result<Self, String> {
        let window = primary()?;
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(window, &mut pid);
        }
        if pid == 0 || primary()? != window {
            return Err("任务栏身份已变化，请重试。".into());
        }
        Ok(Self { pid, window })
    }
    fn marker(self) -> String {
        format!("restore-v1 {} {}", self.pid, self.window as usize)
    }
    fn check(self) -> Result<(), String> {
        if Self::current()? != self {
            return Err("资源管理器会话已变化，未操作新的任务栏。请检查后使用恢复入口。".into());
        }
        Ok(())
    }
    fn visible(self) -> bool {
        unsafe { IsWindowVisible(self.window) != 0 }
    }
}
fn valid(s: &str) -> bool {
    let v: Vec<_> = s.split_whitespace().collect();
    v.len() == 3
        && v[0] == "restore-v1"
        && v[1].parse::<u32>().is_ok_and(|p| p > 0)
        && v[2].parse::<usize>().is_ok_and(|p| p > 0)
}
fn pending(s: &str) -> Result<bool, String> {
    if s.is_empty() {
        Ok(false)
    } else if valid(s) {
        Ok(true)
    } else {
        Err("恢复标记无效，请使用管理入口手动恢复".into())
    }
}
fn set(tray: Tray, visible: bool) -> Result<(), String> {
    tray.check()?;
    let h = tray.window;
    unsafe {
        if visible {
            if ShowWindowAsync(h, SW_SHOWNOACTIVATE) == 0 {
                return Err("任务栏未接受恢复请求，请稍后重试。".into());
            }
        } else {
            // Do not enqueue a hide which could execute after a timed-out rollback.
            // ShowWindow reports previous visibility. Check actual state below.
            if IsHungAppWindow(h) != 0 {
                return Err("资源管理器未响应，已取消隐藏。".into());
            }
            ShowWindow(h, SW_HIDE);
        }
        for _ in 0..25 {
            if IsWindow(h) != 0 && (IsWindowVisible(h) != 0) == visible {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        Err("系统未确认任务栏状态，请使用管理入口恢复".into())
    }
}
pub fn hide(owned: &std::cell::Cell<Option<Tray>>) -> Result<(), String> {
    let tray = Tray::current()?;
    if !tray.visible() {
        return Err("主任务栏本来就不可见，未接管".into());
    }
    storage::write(FLAG, &tray.marker())?;
    tray.check()?;
    // Remember the exact shell even if storage is removed during shutdown.
    owned.set(Some(tray));
    if let Err(e) = set(tray, false) {
        let accepted =
            tray.check().is_ok() && unsafe { ShowWindowAsync(tray.window, SW_SHOWNOACTIVATE) != 0 };
        let reply = if accepted {
            "已请求重新显示"
        } else {
            "未能提交恢复请求"
        };
        return Err(format!(
            "{e}\n{reply}，恢复标记已保留。请从控制中心重试恢复。"
        ));
    }
    Ok(())
}
fn should_show(saved: &str, current: &str, visible: bool) -> Result<bool, String> {
    if saved == current || visible {
        Ok(!visible)
    } else {
        Err("桌面会话已变化，请通过管理入口恢复当前主任务栏".into())
    }
}
fn verify_and_clear(tray: Tray) -> Result<(), String> {
    tray.check()?;
    if !tray.visible() {
        return Err("主任务栏仍不可见，已保留恢复标记。".into());
    }
    storage::write(FLAG, "").map_err(|e| format!("已确认任务栏可见，但未能清空恢复标记。{e}"))
}
pub fn restore_owned(tray: Tray) -> Result<(), String> {
    tray.check()?;
    if !tray.visible() {
        set(tray, true)?;
    }
    verify_and_clear(tray)
}
pub fn restore_pending() -> Result<(), String> {
    let saved = storage::read(FLAG)?;
    if !pending(&saved)? {
        return Ok(());
    }
    let tray = Tray::current()?;
    if should_show(&saved, &tray.marker(), tray.visible())? {
        set(tray, true)?;
    }
    verify_and_clear(tray)
}
// Only the user's explicit --recover command may target a new Explorer session.
pub fn recover() -> Result<(), String> {
    let tray = Tray::current()?;
    if !tray.visible() {
        set(tray, true)?;
    }
    tray.check()?;
    if !tray.visible() {
        return Err("主任务栏仍不可见，请稍后重试。".into());
    }
    if storage::read(FLAG).is_ok_and(|s| s.is_empty()) {
        return Ok(());
    }
    verify_and_clear(tray)
}
#[cfg(test)]
mod tests {
    #[test]
    fn recovery_does_not_reuse_foreign_session_intent() {
        use super::*;
        let saved = "restore-v1 12 334";
        let other = "restore-v1 23 456";
        assert!(!pending("").unwrap());
        assert!(pending("corrupt").is_err());
        assert!(pending(saved).unwrap());
        assert!(should_show(saved, saved, false).unwrap());
        assert!(!should_show(saved, other, true).unwrap());
        assert!(should_show(saved, other, false).is_err());
    }
    #[test]
    fn serialized_tray_identity_includes_both_process_and_window() {
        use super::*;
        let identity = |pid, window| Tray {
            pid,
            window: std::ptr::without_provenance_mut(window),
        };
        let a = identity(912, 101);
        let saved = a.marker();
        assert!(valid(&saved));
        assert!(should_show(&saved, &a.marker(), false).unwrap());
        for other in [identity(912, 102), identity(913, 101)] {
            assert!(should_show(&saved, &other.marker(), false).is_err());
            assert!(!should_show(&saved, &other.marker(), true).unwrap());
        }
    }
    #[test]
    fn only_recognizes_restore_intent() {
        for s in [
            "",
            "hide",
            "restore-v1 0 0",
            "restore-v1 32 12 14",
            "restore-v1 -1 4",
        ] {
            assert!(!super::valid(s))
        }
        assert!(super::valid("restore-v1 732 142500"));
    }
}
