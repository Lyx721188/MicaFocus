# MicaFocus

[![Windows](https://github.com/Lyx721188/MicaFocus/actions/workflows/windows.yml/badge.svg)](https://github.com/Lyx721188/MicaFocus/actions/workflows/windows.yml)

Windows 11 原生专注计时器。专注期间，白名单里的应用可以照常操作，其他普通窗口的内容分别被模糊。拖动标题栏或调整窗口大小时，遮罩随对应窗口移动和缩放。应用继续在后台运行，结束专注后遮罩自动撤掉。

[下载 Windows x64 便携版](https://github.com/Lyx721188/MicaFocus/releases/latest) · [查看自动构建](https://github.com/Lyx721188/MicaFocus/actions/workflows/windows.yml)

![MicaFocus 的沉浸式云母标题栏、倒计时、每周计划和示例白名单](docs/preview.png)

## 使用

1. 在 Windows 11 x64 上完整解压 `MicaFocus-win-x64.zip`，运行文件夹内的 `MicaFocus.exe`。请保留旁边的运行库、清单和语言资源。当前版本未签名。
2. 勾选希望继续使用的应用。可以搜索、刷新正在运行的应用，或通过「添加本地应用」选择一个 `.exe`。白名单按文件名匹配，忽略大小写和路径，同名程序都会放行。
3. 选择 15、25、45、60 分钟，或输入 1 到 480 之间的分钟数，点击「开始专注」。也可以选择每周重复日期和一个起止时段，打开「定时专注」。结束时间早于开始时间时，计划延续到次日，按开始当天计算。
4. 最小化 MicaFocus 即可继续工作。计划使用系统本地时间，只在应用运行时生效。可随时从任务栏回到 MicaFocus 查看倒计时或修改白名单。加入白名单的窗口会立即解除遮罩。
5. 点击「结束专注」、按 **Ctrl + Alt + Q** 或直接关闭主窗口可解除限制。如果快捷键已被占用，程序会尝试 **Ctrl + Alt + Shift + Q**，请以窗口底部显示的组合为准。提前结束会跳过本次计划，重启程序会重新判断当前时段。

手动计时和计划重叠时，倒计时显示两者中较晚的结束时间。设置保存在 `%LOCALAPPDATA%\MicaFocus\settings.json`。首次启动时定时计划关闭，白名单为空。不需要管理员权限，不添加开机启动项。

## 遮罩与适用范围

主界面与沉浸式标题栏共用[云母背景](https://learn.microsoft.com/windows/apps/develop/ui/system-backdrops)。专注时，每个受限窗口都有自己的无边框遮罩。Windows 合成器通过 [HostBackdropBrush](https://learn.microsoft.com/uwp/api/windows.ui.composition.compositor.createhostbackdropbrush) 模糊遮罩正下方的窗口画面。遮罩没有文字、按钮或倒计时，程序不截屏、不保存窗口图像。透明窗口可能透出后方图层。关闭系统透明效果或启用节电策略时，Windows 可能改用实色。

遮罩只覆盖目标窗口的内容区，保留标题栏和缩放边缘。即使窗口最大化，仍可从标题栏还原或最小化。程序监听窗口位置、大小和可见性变化，逐个更新遮罩，并定期复核窗口层级。遮罩拦截鼠标操作，程序会尝试从受限应用移走键盘焦点，不会强制最小化或结束进程。

这是自愿使用的专注工具。桌面、任务栏、任务管理器、辅助功能及部分系统界面保持可用。窗口切换和新开窗口可能有短暂延迟。自绘标题栏上的控件、管理员窗口、独占全屏程序、特殊工具窗、受保护窗口和全局快捷键可能不受限制。Windows 拒绝切换前台窗口时，键盘输入可能仍会传给受限应用。不要把它用于访问控制或隐私保护。

## 本地开发

使用 Rust MSVC 工具链、Visual Studio C++ 生成工具和 Windows SDK。在 x64 开发者 PowerShell 中运行以下命令。

```powershell
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo run --locked -- --smoke-test
```

默认构建使用已安装的 Windows App Runtime。界面测试需在交互桌面运行，只对自建测试窗口应用遮罩，使用示例白名单，不读取或修改用户配置。正常启动使用 `cargo run --locked`。

### 生成便携版

```powershell
cargo build --locked --release --features portable
./scripts/package.ps1
```

打包脚本只复制可执行文件和 `naui-winui3` 准备的 Windows App SDK 运行库及其声明，另附本文档。默认输出到 `dist`，重复打包请用 `-OutputDir` 指定新目录。初次构建需要访问 crates.io 和 NuGet。

[GitHub Actions](.github/workflows/windows.yml) 在主分支推送、Pull Request、手动触发和版本标签上执行格式检查、编译、单元测试和打包。推送 `v*` 标签时还会将 ZIP 和 SHA-256 校验文件发布到 GitHub Releases。

## 实现

- Rust 通过 [naui-winui3](https://crates.io/crates/naui-winui3) 调用 Windows App SDK。XAML 由程序直接加载，使用系统原生控件。
- `src/session.rs` 处理计时、跨午夜、计划重叠与提前结束。`src/settings.rs` 负责本地设置。
- `src/desktop.rs` 通过 Win32 和 DWM 识别窗口、跟踪前台变化、读取可见边界并保持窗口层级。`src/shields.rs` 管理遮罩生命周期。
- `src/smoke.rs` 使用两个重叠的自建窗口，检查遮罩材质、标题栏留空、移动与缩放事件、层级、白名单放行和最小化释放。
