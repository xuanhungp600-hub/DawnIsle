# DawnIsle · 晨屿 version 1.0 许可与第三方声明

本仓库公开提供项目源码与对应的 Windows 便携包。自研部分尚未指定通用开源许可证。请勿将下列第三方许可当作整个项目的授权。涉及再分发或商用时，请先核实相应权利。应用与列出的上游或系统厂商没有隶属或背书关系。

## 程序坞和功能参考

- [MacDock v0.8.0](https://github.com/GodrezJr2/MacDock/tree/d8faa702e286294121ca916303bbdfcce9756c68) 的 `src/dock.rs` 中静止中心余弦放大和缓动逻辑经适配用于晨屿 `src/dock.rs`，Lite 的 `src/aqua.rs` 也调用该实现。Copyright (c) 2026 Jayson Christopher Lim。随源码及便携包保留 [MIT 许可全文](MacDock-MIT.txt)。
- [LumeDesktop v1.1.7](https://github.com/HLoongDev/Lumedesktop/tree/7efc2ef521225414885fe653cd355e028eb0078c) 仅作功能参考。上游客户端采用 GNU AGPL 第 3 版，部分文件另有许可。这里未打包其实现、服务端、网站、字体、素材或可执行程序。附带 [AGPL 文本](Lume-AGPL-3.0-reference.txt) 供查阅。

## 依赖和运行环境

- Windows Rust 绑定和宏依赖的版本、来源、许可表达式、校验值见 [crates.json](crates.json)。`crates/` 按名称与版本保留本次 GNU x64 目标所用的 13 个依赖包的许可文本，包括 unicode-ident 的 Unicode 声明。Cargo.lock 还记录其他架构的解析项。
- [Rust 标准库版权通知](Rust/COPYRIGHT-library.html) 及 `Rust/licenses/` 包含相应文本和运行时例外。工具链来自 Rust 1.96.0 官方分发，见[组件清单](Toolchain.json)。`MinGW/` 附运行时、winpthreads 和相关声明，参考 [mingw-w64 v12.0.0](https://github.com/mingw-w64/mingw-w64/tree/v12.0.0)。未对全部链接对象逐字节鉴定来源。
- Windows 系统 DLL、微软雅黑与 Segoe Fluent Icons 等由运行系统提供。没有打包 Windows 系统库或字体。应用图标、内置背景和界面图形在项目内以代码绘制，预览图来自应用自身的绘制缓冲区。未附带第三方宣传截图、桌面照片或媒体内容。
