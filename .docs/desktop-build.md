# 桌面安装包构建

使用各目标系统原生构建。推荐 Node.js 26.15.0、pnpm 12.28.0 和当前稳定版 Rust。在项目根目录先执行 `pnpm install --frozen-lockfile`。

## Linux x64

Arch Linux 用 `pacman` 安装原生构建依赖：

```sh
sudo pacman -S --needed base-devel webkit2gtk-4.1 libxdo openssl libayatana-appindicator librsvg patchelf fuse2
```

Ubuntu 24.04（包括 CI 运行器）才用 `apt`：

```sh
sudo apt-get update
sudo apt-get install -y build-essential libwebkit2gtk-4.1-dev libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev patchelf libfuse2t64
```

安装依赖后，构建命令相同：

```sh
rustup target add x86_64-unknown-linux-gnu
pnpm tauri build --target x86_64-unknown-linux-gnu -- --locked
```

`.deb` 和 `.AppImage` 分别位于 `src-tauri/target/x86_64-unknown-linux-gnu/release/bundle/deb/` 与 `src-tauri/target/x86_64-unknown-linux-gnu/release/bundle/appimage/`。Arch 本机用 AppImage 即可，不需要安装 `.deb`；只构建 AppImage 时，在 `-- --locked` 前加 `--bundles appimage`。若要启用实例围栏，运行机需另外安装可用的 `bubblewrap`。

## Windows x64

安装 Visual Studio Build Tools（勾选「使用 C++ 的桌面开发」，含 Windows SDK）及 WebView2 Runtime。使用 MSVC 目标：

```powershell
rustup target add x86_64-pc-windows-msvc
pnpm exec tauri build --target x86_64-pc-windows-msvc
```

NSIS 安装包位于 `src-tauri/target/x86_64-pc-windows-msvc/release/bundle/nsis/`。

PowerShell 传给原生程序的 `--` 分隔符可能被吞掉，因此上面的 PowerShell 命令不显式传 `--locked`。如果使用 Git Bash，可以写 `pnpm exec tauri build --target x86_64-pc-windows-msvc -- --locked`。

## macOS（Apple Silicon 和 Intel）

安装 Xcode Command Line Tools（`xcode-select --install`），然后构建通用包：

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
pnpm tauri build --target universal-apple-darwin -- --locked
```

`.app` 和 `.dmg` 分别位于 `src-tauri/target/universal-apple-darwin/release/bundle/macos/` 与 `src-tauri/target/universal-apple-darwin/release/bundle/dmg/`。

## GitHub Actions

在 Actions 中手动运行 **Build desktop installers**，完成后下载 Linux 的 `.deb` / `.AppImage`、Windows 的 `.exe` 或 macOS 的 `.dmg`。流水线未配置 Windows 代码签名或 Apple Developer ID 签名与公证，不应视为正式发布流程。

构建成功不代表 DSH 实例运行已通过目标平台验证。安装包不包含 Node/npm；还应实机验证安装 DSH 版本、启动实例、打开 Web、停止实例。Linux 的 bubblewrap 围栏不适用于这两个平台。
