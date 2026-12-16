# 从源码构建晨屿 1.0

目标为 Windows 11 x64，Rust 包名 `dawnisle`，Cargo 使用 `1.0.0`，文件属性的固定版本为 `1.0.0.0`。Lite 启用 Cargo 特性 `lite`，Full 使用默认特性，产物均为 `DawnIsle.exe`。编译器、临时目录和 Cargo 缓存默认放在源码根下的 `.work`。此目录不随源码分发。

## 环境和准备

在本机可写、无目录联接的干净路径打开 64 位 PowerShell 7，使用 Python 3.13。请在允许执行脚本的环境运行。不要为构建而改变系统执行策略。不要用管理员权限，也不要把脚本放进已经使用过的运行目录。

**首次联网**　`Prepare.py --fetch` 只下载缺少的 6 个 Rust GNU 组件，逐个比对[固定 SHA-256 清单](../Licenses/Toolchain.json)，核对后在本目录展开，无需安装器。清单对应 [Rust 1.96.0 官方发行清单](https://static.rust-lang.org/dist/channel-rust-1.96.0.toml)。`-Fetch` 只在获取 Cargo.lock 对应的 Windows GNU 依赖时允许 Cargo 联网。

```powershell
python -I -B -X utf8 .\Prepare.py --fetch
.\Build.ps1 -Fetch -Verify
```

如有离线工具包，先将六个原始归档按清单文件名放入 `.work/gnu-fetch`，运行不带 `--fetch` 的 `Prepare.py`。另外准备同一锁文件的 Cargo 索引和已校验 crate 缓存至 `.work/cargo-gnu/registry`。不要复制个人 Cargo 配置或认证文件。已存在 `.work/rust-gnu` 时直接使用经过核验的工具链，准备脚本会拒绝覆盖。

## 离线构建和测试

```powershell
.\Build.ps1 -Verify -TestHardLinks
.\audit\Test-Tools.ps1
```

`-Verify` 检查格式，运行 Clippy 和 Rust 单元测试。`-TestHardLinks` 单独运行硬链接拒写测试，需要支持 NTFS 硬链接的文件夹。若只需一个版本，可用 `-Edition Lite` 或 `-Edition Full`。打包需要两版。

构建脚本对当前进程临时设置工具路径、缓存和编译标志，执行结束后恢复。采用随 Rust 分发的 LLVM LLD 直接链接 GNU 目标，支持中文、空格和中点路径。`build.rs` 生成图标，`win_resource.rs` 生成 AMD64 COFF 版本资源。无须安装 Visual Studio。产物按版本分开存放。

```text
.work/build/release/Lite/DawnIsle.exe
.work/build/release/Full/DawnIsle.exe
```

不要取用 `release` 根部上次构建留下的中间 EXE。可单独运行以下静态检查，它们不启动桌面。

```powershell
python -I -B -X utf8 .\audit\Check-Release.py Lite
python -I -B -X utf8 .\audit\Check-Release.py Full
```

## 打包和复验

```powershell
python -I -B -X utf8 .\Package.py
python -I -B -X utf8 .\audit\Verify-Package.py
```

`Package.py` 按 [INPUTS.txt](../audit/INPUTS.txt) 读取明确列出的文件，重新检查两个 EXE。默认在空的 `dist/1.0` 生成两份便携 ZIP、一份独立源码 ZIP 和三个校验文件。独立源码 ZIP 不嵌套 `downloads`，其中 README 的远程下载入口指向项目仓库。ZIP 内部另有 `SHA256SUMS.txt`。再打包请向两条命令传递同一个新的 `--out` 目录。重新构建不会自动替换已发布的 `downloads`。

复验脚本对照当前源码和本次构建文件，检查路径、重复项、目录、CRC、逐文件 SHA-256、脚本、文档链接和依赖清单。另一套 PE 解析逻辑从映射后的导入地址表重新统计导入符号。静态检查通过后仍需[虚拟机验证](../audit/VM/现场验收.md)。重新构建的二进制或压缩包可能受工具版本和构建环境影响，应以当次生成的校验值为准。

开发资产若需独立保存，`Prepare.py`、`Check-Release.py`、`Package.py` 和 `Verify-Package.py` 可传同一专用目录 `--work`，`Build.ps1` 对应 `-WorkRoot`。在同一个源码根下运行全部命令。不要共享正在被其他构建改写的目录。
