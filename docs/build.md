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
node scripts/test-extension.mjs
node scripts/test-verify.mjs
node scripts/test-verification-resume.mjs
cargo build --manifest-path src-tauri/Cargo.toml
python scripts/test-browser-bridge.py
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/test-updater.ps1
# 发布构建时将用户目录映射到通用路径，避免在程序中嵌入本机用户名
$env:CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$env:USERPROFILE=/build"
npm run tauri:build
node scripts/test-installer.mjs
```

安装包位于 `src-tauri/target/release/bundle/nsis/`。`npm run dev` 仅预览界面，网页不能直接调用桌面下载与文件接口。

Windows 安装包使用[自定义 NSIS 模板](../src-tauri/windows/installer.nsi)，基于 Tauri CLI 2.11.2 内置模板，保留 [MIT 许可](../src-tauri/windows/LICENSE.tauri)。升级 Tauri CLI 时请对照新版模板，保留覆盖升级检测、运行中保护和快捷方式处理。构建后运行 `node scripts/test-installer.mjs`，它会提取已生成的安装回调，用模拟安装记录和样例文件验证升级分支，测试不写入 Windows 注册表。

调试构建支持用 `VIDEOTOOL_SELF_TEST=1` 和 `VIDEOTOOL_TEST_DIR` 指定独立目录运行真实工具集成测试。诊断入口不编译进发布安装包。原生消息测试需要先编译调试 EXE。扩展公开身份由 `extension/manifest.json` 的公钥固定，升级时不要随意更换。

## 第三方组件

0.6.8 安装包使用 [yt-dlp 官方 Windows x64 解压版](https://github.com/yt-dlp/yt-dlp/releases/tag/2026.08.19)。准备和更新工具时会核对 ZIP 的 SHA256，并保留与 `yt-dlp.exe` 同级的 `_internal` 运行目录。第一次从旧版缓存构建时请使用 `-Refresh`。

| 组件 | 版本 |
| --- | --- |
| yt-dlp | 2026.08.19 |
| FFmpeg / FFprobe | 9.0.1 |
| Deno | 2.9.6 |
| EJS（yt-dlp 内置） | 0.8.0 |

来源、校验值及第三方许可见 [第三方说明](../src-tauri/resources/bin/THIRD-PARTY-NOTICES.txt)、[工具清单](../src-tauri/resources/bin/bundled-tools.json) 和 [FFmpeg 许可](../src-tauri/resources/bin/LICENSE-FFmpeg.txt)。第三方程序保留其各自许可。
