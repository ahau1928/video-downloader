# 开发与构建

建议使用 Node.js 24、Rust、MSVC C++ 构建工具以及 WebView2。

```powershell
npm ci
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/prepare-tools.ps1 -Refresh
npm run tauri:dev
```

仓库不提交依赖可执行文件和构建产物。准备脚本从发布渠道获取并校验工具。已有有效缓存时可省略 `-Refresh`。网络需要代理时查看脚本的 `Proxy` 参数。

```powershell
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
node scripts/test-formats.mjs
node scripts/test-links.mjs
node scripts/test-bili-season.mjs
node scripts/test-bili-covers.mjs
node scripts/test-bili-guard.mjs
node scripts/test-app-update.mjs
node scripts/test-extension.mjs
node scripts/test-verify.mjs
node scripts/test-verification-resume.mjs
cargo build --manifest-path src-tauri/Cargo.toml
python scripts/test-browser-bridge.py
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/test-updater.ps1
# 发布构建时将用户目录映射到通用路径，避免在程序中嵌入本机用户名
$env:CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$env:USERPROFILE=/build"
npm run tauri:build
node scripts/build-upgrade.mjs
node scripts/test-installer.mjs
```

安装包位于 `src-tauri/target/release/bundle/nsis/`。`npm run dev` 仅预览界面，网页不能直接调用桌面下载与文件接口。

Windows 安装包使用[自定义 NSIS 模板](../src-tauri/windows/installer.nsi)，基于 Tauri CLI 2.11.2 内置模板，保留 [MIT 许可](../src-tauri/windows/LICENSE.tauri)。升级 Tauri CLI 时请对照新版模板，保留覆盖升级检测、运行中保护和快捷方式处理。构建后运行 `node scripts/test-installer.mjs`，它会提取已生成的安装回调，用模拟安装记录和样例文件验证升级分支，测试不写入 Windows 注册表。

调试构建支持用 `VIDEOTOOL_SELF_TEST=1` 和 `VIDEOTOOL_TEST_DIR` 指定独立目录运行真实工具集成测试。诊断入口不编译进发布安装包。原生消息测试需要先编译调试 EXE。扩展公开身份由 `extension/manifest.json` 的公钥固定，升级时不要随意更换。

## 软件更新与签名

Windows 构建使用锁定的 Tauri CLI 2.13.1 和 NSIS 3.13。完整包生成后，`build-upgrade.mjs` 用同一份安装清单和主程序构建精简包。请在同一次构建中生成这两个文件，确保版本一致。安装器测试用独立的模拟安装记录检查工具保留、缺件修复和未安装时拒绝精简包等情况。

正式发布前，使用 PowerShell 7.4 或更新版本运行 `./scripts/package-update.ps1`，生成本地 `release/<版本>/`。这一步读取当前 Windows 帐户的本地加密签名密钥，核对应用内置公钥，并为两个安装包分别绑定版本签名。脚本不会联网或创建 Release。

维护者应妥善保存签名密钥并确保有安全备份。当前打包脚本在 `%LOCALAPPDATA%\VideoDownloaderSigning` 读取 `release.pub` 和 Windows DPAPI 保护的 `release.dpapi`。加密副本依赖原 Windows 用户配置。重装系统或更换构建机前须确保密钥可安全恢复。不要把私钥、解密内容或凭据提交到 Git。

打包后运行 `python scripts/test-update-packages.py`。脚本解压两个 NSIS 文件的数据块，检查 CRC、主程序、浏览器助手和配套脚本一致，核对完整包中的工具文件，并确认精简包没有夹带工具程序。

在 GitHub 的正式 Release 中保留 `video-downloader_<版本>_x64-setup.exe`、`video-downloader_<版本>_x64-upgrade.exe`、各自的 `.sig`、`latest.json` 和 `SHA256.txt`。清单中的 `windows-x86_64` 为完整包，`windows-x86_64-light` 为精简包。只有签名、版本、目标和下载地址均匹配时，应用才会安装。发布前请验证附件，再把该 Release 标为最新正式版。

调试程序同时设置 `VIDEOTOOL_SIGNED_TEST`（含签名清单和两个安装包的目录）以及指向新建隔离目录的 `VIDEOTOOL_TEST_DIR` 后，只执行本地校验。结果写入隔离目录的 `signature-test.json`。该测试会验证原文件、拒绝错配版本及内容被修改的包，不会启动安装器。

## 第三方组件

0.6.11 的完整安装包使用 [yt-dlp Windows x64 解压版](https://github.com/yt-dlp/yt-dlp/releases/tag/2026.12.12)、[Gyan 的 FFmpeg essentials](https://www.gyan.dev/ffmpeg/builds/) 和 [Deno Windows x64](https://github.com/denoland/deno/releases/tag/v2.9.10)。准备脚本会按缓存清单复核三个原始 ZIP 的 SHA256，解压到干净目录，验证工具能启动且版本匹配后再替换打包目录。旧副本留在忽略提交的 `tool-store` 下。第一次从旧版缓存构建时请使用 `-Refresh`。

| 组件 | 版本 |
| --- | --- |
| yt-dlp | 2026.12.12 |
| FFmpeg / FFprobe | 9.1 |
| Deno | 2.9.10 |
| EJS（yt-dlp 内置） | 0.9.0 |

来源、校验值及第三方许可见 [第三方说明](../src-tauri/resources/bin/THIRD-PARTY-NOTICES.txt)、[工具清单](../src-tauri/resources/bin/bundled-tools.json) 和 [FFmpeg 许可](../src-tauri/resources/bin/LICENSE-FFmpeg.txt)。第三方程序保留其各自许可。
