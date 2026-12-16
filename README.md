# DawnIsle · 晨屿 version 1.0

晨屿是一款面向 **Windows 11 x64** 的便携桌面美化工具。用顶部菜单和程序坞打开应用、切换窗口、查看日历，也可以临时更换桌面背景。界面由 Rust 与 Win32 原生绘制，使用现有的 Windows 资源管理器。退出时移除晨屿自己的窗口和壁纸图层。

## 下载与选择

| 版本 | 适合的使用方式 | 下载便携包 | 校验文件 |
| --- | --- | --- | --- |
| **Lite 简洁版** | 喜欢玻璃程序坞、悬停放大和四张小组件卡片 | [Lite ZIP](https://github.com/xuanhungp600-hub/DawnIsle/raw/refs/heads/main/downloads/DawnIsle_Lite_1.0_Win11_x64.zip) | [SHA-256](downloads/DawnIsle_Lite_1.0_Win11_x64.zip.sha256) |
| **Full 完整版** | 需要媒体控制、动态壁纸、待办和倒数日 | [Full ZIP](https://github.com/xuanhungp600-hub/DawnIsle/raw/refs/heads/main/downloads/DawnIsle_Full_1.0_Win11_x64.zip) | [SHA-256](downloads/DawnIsle_Full_1.0_Win11_x64.zip.sha256) |

两个包共用源码，各自包含一个 `DawnIsle.exe`。界面布局也有区别。可以分目录保存，在同一个 Windows 会话中一次只运行一版。便携包不需要安装 Rust、Python 或额外服务。

1. 下载一个 ZIP 和对应的 `.sha256` 文件。用 PowerShell 执行下方命令核对下载内容。使用 Full 时将文件名中的 Lite 改为 Full。
2. 完整解压到本地可写的新文件夹。双击 **一键启动.cmd** 或 **DawnIsle.exe**。首次试用建议在有快照的虚拟机中进行。文件未经数字签名，遇到系统安全提示请先核验来源。
3. 点击右上角双开关进入控制中心。Windows 原生任务栏默认保留。点击 **退出并恢复任务栏**，或双击 **安全退出.cmd** 并确认。

```powershell
$file = 'DawnIsle_Lite_1.0_Win11_x64.zip'
$expected = ((Get-Content -LiteralPath "$file.sha256" -Raw) -split '\s+')[0]
if ((Get-FileHash -LiteralPath $file -Algorithm SHA256).Hash -ne $expected) { throw '校验失败，请勿运行' }
'校验一致'
```

> **若曾主动隐藏主任务栏，异常退出后请保留原解压目录。** 先运行其中的 **恢复任务栏.cmd**，核对任务栏已可见后再迁移或删除。详见[退出与恢复](docs/USAGE.md#退出与恢复)。

## 界面预览

**Lite** 首次启动尝试显示内置的「靛蓝流光」和时钟、日期、月历、系统资源卡。程序坞可选择 100%、145% 或 175% 放大。

![Lite 简洁版的菜单栏、四卡小组件和放大中的程序坞](docs/lite.png)

**Full** 首次启动保留当前桌面背景，组件和媒体控制默认关闭。下图已手动打开「晴岚叠影」和日历面板。中间的音乐图标可打开媒体授权菜单。

![Full 完整版的媒体入口、程序坞和日历面板](docs/full.png)

两张图由程序自己的绘制缓冲区合成，日期、时钟和资源读数使用示例值。示意图省略 Windows 任务栏、桌面图标及其他程序窗口。实际效果受屏幕缩放、资源管理器布局和前台窗口影响。

## 共同功能和差异

| 功能 | Lite | Full |
| --- | --- | --- |
| 启动台、本地搜索、收藏、窗口切换、控制中心 | 支持 | 支持 |
| 极简、平衡、全功能、游戏低功耗与全屏降载 | 支持 | 支持 |
| 程序坞 | 玻璃底板、可调放大、图标右键菜单 | 紧凑布局、跟随性能模式放大 |
| 小组件 | 时钟、日期、月历、系统资源 | 日历、系统资源、待办、倒数日 |
| 壁纸 | 本地静态图、内置静态背景 | 静态图、动态 GIF、内置静态和动态风景 |
| 灵动岛与本地媒体会话 | 未编入媒体模块 | 用户开启后可控制兼容播放器 |

两个版本均默认离线。晨屿没有账号、遥测、自动更新、登录启动或云端同步。配置和收藏以明文保存在程序旁边。自行启动的应用、文件选择器和 Windows 可能产生各自的系统记录。请勿公开已经使用过的运行目录。

## 获取源码和目录结构

[下载仓库 ZIP](https://github.com/xuanhungp600-hub/DawnIsle/archive/refs/heads/main.zip) 或使用 Git 获取。直接使用软件只需要上方的一个便携包。

```powershell
git clone https://github.com/xuanhungp600-hub/DawnIsle.git
Set-Location -LiteralPath .\DawnIsle
```

```text
DawnIsle/
├─ README.md                       项目入口和下载
├─ downloads/                      两个干净的便携 ZIP 和校验文件
├─ src/
│  ├─ main.rs                      窗口生命周期、输入与降载
│  ├─ aqua.rs、dock.rs、draw.rs     程序坞、图标和窗口绘制
│  ├─ apps.rs、menus.rs            收藏、搜索与菜单命令
│  ├─ model.rs、storage.rs         设置与便携目录写入
│  ├─ taskbar.rs                   主任务栏恢复
│  └─ wallpaper.rs、widgets.rs、media.rs
├─ Cargo.toml、Cargo.lock           编译特性与依赖锁
├─ build.rs、win_resource.rs        图标与 Windows 版本资源
├─ Prepare.py、Build.ps1、Package.py
├─ docs/                           使用、构建、验收范围和预览图
├─ audit/                          文件清单、静态检查及整包复验
│  └─ VM/                          性能和系统行为验收脚本
└─ Licenses/                       来源说明、工具链清单与许可原文
```

从源码首次构建使用 PowerShell 7 和 Python 3.13。以下两步需要联网获取固定版本工具链及锁定依赖。后续可以离线重建。

```powershell
python -I -B -X utf8 .\Prepare.py --fetch
.\Build.ps1 -Fetch -Verify
```

[完整构建及打包说明](docs/BUILD.md) · [日常使用与数据迁移](docs/USAGE.md) · [测试范围和已知限制](docs/CHECKS.md) · [虚拟机验收](audit/VM/现场验收.md)

## 来源与许可

程序坞放大和缓动适配自 MacDock 的 MIT 许可实现。LumeDesktop 用作功能参考。自研部分未指定通用开源许可证。第三方代码和许可各自保留，详见[许可与第三方声明](Licenses/NOTICE.md)。晨屿是独立项目，与相关上游项目和系统厂商没有隶属或背书关系。
