//! Media access is opt-in. No album art, history, identifiers or metadata written to disk.
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc::{sync_channel, SyncSender},
    Arc, Mutex,
};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
#[cfg_attr(target_env = "msvc", link(name = "runtimeobject"))]
#[cfg_attr(target_env = "gnu", link(name = "windows.0.52.0"))]
extern "system" {
    fn RoInitialize(kind: u32) -> i32;
    fn RoUninitialize();
}
#[derive(Clone, Copy)]
pub enum Action {
    Refresh,
    Prev,
    Toggle,
    Next,
}
fn query(action: Action, live: &AtomicBool) -> windows::core::Result<String> {
    macro_rules! wait_for {
        ($op:expr) => {{
            if !live.load(Ordering::Acquire) {
                return Ok(String::new());
            }
            let operation = $op?;
            let since = std::time::Instant::now();
            while operation.Status()? == windows::Foundation::AsyncStatus::Started {
                if !live.load(Ordering::Acquire) || since.elapsed().as_secs() >= 4 {
                    let _ = operation.Cancel();
                    return Ok("播放器响应超时".into());
                }
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
            operation.GetResults()?
        }};
    }
    let m = wait_for!(Manager::RequestAsync());
    let Ok(s) = m.GetCurrentSession() else {
        return Ok("暂无媒体会话".into());
    };
    let ok = match action {
        Action::Refresh => true,
        Action::Prev => wait_for!(s.TrySkipPreviousAsync()),
        Action::Toggle => wait_for!(s.TryTogglePlayPauseAsync()),
        Action::Next => wait_for!(s.TrySkipNextAsync()),
    };
    if !ok {
        return Ok("播放器未接受指令".into());
    }
    let playing = s.GetPlaybackInfo()?.PlaybackStatus()? == Status::Playing;
    let title = wait_for!(s.TryGetMediaPropertiesAsync())
        .Title()?
        .to_string_lossy();
    let title: String = title.chars().filter(|c| !c.is_control()).take(80).collect();
    Ok(format!(
        "{}  {}",
        if playing { "正在播放" } else { "媒体" },
        if title.is_empty() {
            "未知曲目"
        } else {
            &title
        }
    ))
}
pub struct Media {
    active: Arc<AtomicBool>,
    dirty: Arc<AtomicBool>,
    tx: SyncSender<Action>,
    text: Arc<Mutex<String>>,
}
impl Drop for Media {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
    }
}
impl Media {
    pub fn new() -> Result<Self, String> {
        let (tx, rx) = sync_channel(2);
        let text = Arc::new(Mutex::new("正在连接播放器…".into()));
        let update = text.clone();
        let active = Arc::new(AtomicBool::new(true));
        let live = active.clone();
        let dirty = Arc::new(AtomicBool::new(false));
        let notify = dirty.clone();
        std::thread::Builder::new()
            .name("media".into())
            .spawn(move || {
                let ready = unsafe { RoInitialize(1) >= 0 };
                for action in rx {
                    if !live.load(Ordering::Acquire) {
                        break;
                    }
                    let result = if ready {
                        query(action, &live).unwrap_or_else(|_| "媒体会话不可用".into())
                    } else {
                        "媒体接口初始化失败".into()
                    };
                    if let Ok(mut data) = update.lock() {
                        if *data != result {
                            *data = result;
                            notify.store(true, Ordering::Release);
                        }
                    }
                }
                if ready {
                    unsafe { RoUninitialize() }
                }
            })
            .map_err(|_| "无法启动媒体线程")?;
        let s = Self {
            tx,
            text,
            active,
            dirty,
        };
        s.send(Action::Refresh);
        Ok(s)
    }
    pub fn send(&self, action: Action) {
        let _ = self.tx.try_send(action);
    }
    pub fn changed(&self) -> bool {
        self.dirty.swap(false, Ordering::AcqRel)
    }
    pub fn title(&self) -> String {
        self.text.lock().map(|s| s.clone()).unwrap_or_default()
    }
}
