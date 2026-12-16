use crate::storage;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Lite,
    Balanced,
    Full,
    Game,
}
impl Mode {
    pub const ALL: [Self; 4] = [Self::Lite, Self::Balanced, Self::Full, Self::Game];
    pub fn label(self) -> &'static str {
        match self {
            Self::Lite => "极简",
            Self::Balanced => "平衡",
            Self::Full => "全功能",
            Self::Game => "游戏低功耗",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Lite => "lite",
            Self::Balanced => "balanced",
            Self::Full => "full",
            Self::Game => "game",
        }
    }
    pub fn low(self, fullscreen: bool) -> bool {
        fullscreen || self == Self::Game
    }
}
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub mode: Mode,
    pub widgets: bool,
    pub auto: bool,
    pub media: bool,
    pub zoom: u16,
    pub backdrop: bool,
    pub wall: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: Mode::Balanced,
            widgets: crate::IS_LITE,
            auto: true,
            media: false,
            zoom: 175,
            backdrop: crate::IS_LITE,
            wall: String::new(),
        }
    }
}
impl Settings {
    pub fn load() -> Result<Self, String> {
        let text = storage::read("Config/settings.ini")?;
        let cfg = Self::parse(&text)?;
        if text.is_empty() {
            cfg.save()?;
        }
        Ok(cfg)
    }
    fn parse(s: &str) -> Result<Self, String> {
        let mut c = Self::default();
        let mut seen = std::collections::HashSet::new();
        for line in s
            .trim_start_matches('\u{feff}')
            .lines()
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
        {
            let (k, v) = line.split_once('=').ok_or("配置格式不正确")?;
            if !seen.insert(k) {
                return Err("配置项重复，请检查 Config/settings.ini".into());
            }
            let flag = || v.parse::<bool>().map_err(|_| "配置开关不正确");
            match k {
                "version" if v == "1" => (),
                "mode" => {
                    c.mode = Mode::ALL
                        .into_iter()
                        .find(|m| m.key() == v)
                        .ok_or("未知性能模式")?
                }
                "zoom" if crate::IS_LITE => {
                    c.zoom = v
                        .parse::<u16>()
                        .ok()
                        .filter(|x| [100, 145, 175].contains(x))
                        .ok_or("放大倍率错误")?
                }
                "backdrop" if crate::IS_LITE => c.backdrop = flag()?,
                "widgets" => c.widgets = flag()?,
                "auto_game" => c.auto = flag()?,
                "media" => c.media = flag()? && !crate::IS_LITE,
                "wall"
                    if matches!(
                        v,
                        "" | "Assets/wall.jpg"
                            | "Assets/wall.png"
                            | "Assets/wall.bmp"
                            | "Assets/wall.gif"
                    ) =>
                {
                    c.wall = v.into()
                }
                _ => return Err("存在不受支持的设置，请检查 Config/settings.ini".into()),
            }
        }
        Ok(c)
    }
    fn encode(&self) -> String {
        let mut data = format!(
            "version=1\nmode={}\nwidgets={}\nauto_game={}\nmedia={}\nwall={}\n",
            self.mode.key(),
            self.widgets,
            self.auto,
            self.media,
            self.wall
        );
        if crate::IS_LITE {
            data.push_str(&format!("zoom={}\nbackdrop={}\n", self.zoom, self.backdrop));
        }
        data
    }
    pub fn save(&self) -> Result<(), String> {
        storage::write("Config/settings.ini", &self.encode())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn config_roundtrip() {
        for mode in Mode::ALL {
            let c = Settings {
                mode,
                wall: "Assets/wall.jpg".into(),
                ..Settings::default()
            };
            assert_eq!(Settings::parse(&c.encode()).unwrap(), c)
        }
    }
    #[test]
    fn private_defaults_and_validation() {
        assert!(Settings::parse("zoom=9000").is_err());
        let c = Settings::parse("").unwrap();
        assert!(!c.media && c.wall.is_empty() && c.auto);
        for s in [
            "wall=../../file",
            "autorun=true",
            "hide=true",
            "media=yes",
            "mode=other",
            "media=false\nmedia=true",
            "version=2",
        ] {
            assert!(Settings::parse(s).is_err())
        }
    }
    #[test]
    fn edition_media_policy() {
        assert_eq!(
            Settings::parse("media=true").unwrap().media,
            !crate::IS_LITE
        );
    }
    #[test]
    fn full_screen_throttle() {
        for m in Mode::ALL {
            assert!(m.low(true));
            assert_eq!(m.low(false), m == Mode::Game)
        }
    }
}
