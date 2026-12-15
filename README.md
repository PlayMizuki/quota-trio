<p align="center"><img src="trio.svg" width="72" alt="Quota Trio"></p>
<h1 align="center">Quota Trio · 剩余额度</h1>
<p align="center">一个 Windows 浮条，随时看四家 AI 工具还能用多少。</p>

<p align="center">
  <a href="https://github.com/PlayMizuki/quota-trio/releases/latest">下载 Windows 版</a> ·
  <a href="README.en.md">English</a> ·
  <a href="#从源码构建">从源码构建</a> ·
  <a href="SECURITY.md">隐私说明</a>
</p>

<p align="center">
  <img src="docs/bar.png" width="350" alt="短周期浮条。Codex 只有周额度时单独标注 7d，DeepSeek 显示金额">
</p>
<p align="center">
  <img src="docs/overview.png" width="44%" alt="明亮主题下的四家额度总览">
  &nbsp;&nbsp;
  <img src="docs/usage.png" width="44%" alt="深色主题下的 Gemini 本机用量与模型明细">
</p>
<p align="center"><sub>图中均为模拟数据。订阅显示剩余百分比，钱包显示金额。</sub></p>

## 第一次使用

1. 从 [Releases](https://github.com/PlayMizuki/quota-trio/releases/latest) 下载 Windows x64 便携包，解压到固定目录。可在 PowerShell 用 `Get-FileHash .\Quota-Trio-1.3.0-windows-x64.zip` 与同一版本的 `SHA256SUMS.txt` 核对。
2. 运行 `quota-trio.exe`。需要 Windows 10/11 和 [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)。此版本未签名，建议先核对来源与哈希，也可自行编译。
3. 单击浮条展开总览，再点卡片看周期、重置时间和本机 Token 明细。每个数据源单独工作，按需连接即可。

| 来源 | 如何连接 | 显示内容 |
| --- | --- | --- |
| Codex | 登录 Codex，确保能找到 `codex.exe` | 优先使用本机 app-server，离线尝试近期会话。5 小时窗口可选自动、显示、隐藏 |
| Claude Code | 打开 Claude 卡片，点「查看状态栏接入方法」 | 读取 Claude Code 提供的最近一次 5 小时、7 天数据，显示记录时间 |
| Gemini | 启动并登录 Antigravity | 只显示 Gemini 额度。默认合并桌面与 CLI 的本机记录，按响应去重 |
| DeepSeek | 安装并登录 DeepSeek Harness 桌面版 | 区分充值、赠送及币种。默认每 120 秒更新，有新记录时提前刷新 |

### 连接 Claude Code

公开版使用 [Claude Code 状态栏](https://code.claude.com/docs/en/statusline) 的 `rate_limits` 字段。点击卡片内的按钮可以复制按当前程序位置生成的配置。把 `statusLine` 合并进 `~/.claude/settings.json`，保留其余字段。已有状态栏时先备份自定义命令。下例的程序位置仅为示意。

```json
{
  "statusLine": {
    "type": "command",
    "command": "\"C:/Apps/Quota Trio/quota-trio.exe\" --claude-statusline"
  }
}
```

Claude Code 在收到支持额度信息的回复后提供读数。刷新按钮只重读本机记录。状态栏适配器输出精简额度行，只保存各周期的已用比例、重置时间及读取时间。移动程序后需更新路径。删除新增的 `statusLine` 字段或还原原命令即可断开。

### 连接 DeepSeek Harness

第一次检测到兼容安装和已有 `~/.dsh` 目录时，程序会在 `~/.dsh/profiles/quota-trio-1-3` 下初始化并校验五个文件。余额查询由 Harness 自己的账号服务处理，查询无需另填 Key，也不发起模型对话。用量明细按需读取本机压缩记录。此集成依赖 Harness 内部接口，已在 Windows 桌面版 0.3.0 系列验证，其他版本可能有差异。

- 自定义安装可设置 `QUOTA_TRIO_HARNESS_DIR` 指向包含 `DeepSeek Harness.exe` 的受信任本地目录。
- 额外的本机 Harness 会话根目录可通过 `QUOTA_TRIO_DSH_SESSIONS` 显式指定。默认只扫描个人会话。
- 出现「检查连接」时先退出浮窗，检查专用配置是否被修改。确认后可将该目录改名保留，重启后会重建。其他 Harness 配置保持原状。

## 日常操作

| 操作 | 效果 |
| --- | --- |
| 点浮条左端 `5h / 7d` | 切换显示周期。Codex 只有周额度时会标出 `7d` |
| 拖动浮条到左右边缘 | 收成四色窄条，移入展开。可在设置中关闭 |
| 右键浮条或托盘 → 隐藏 DeepSeek 金额 | 同时隐藏总览、详情、浮条及提示中的金额。后台仍更新本机缓存 |
| 图钉、Esc、F5 | 固定面板、返回或收起、刷新当前视图 |

设置支持中英文、跟随系统的明暗主题、透明度、动画、登录后启动和各自的刷新间隔。读数缺失或过期时显示横线，缓存有独立标记。没有有效官方周期时，用量明细按最近 5 小时或 7 天统计。跨设备消费、模型折算与账单以服务商为准。

## 数据边界

设置和额度快照默认保存在 `%APPDATA%\Quota Trio`。可设置 `QUOTA_TRIO_DATA_DIR` 使用独立本地目录。使用旧版单独额度工具的用户可沿用其自定义会话目录。前端无遥测。桌面客户端和 Harness 查询可能访问各自的服务。请勿上传会话、账号文件、真实余额快照或含个人信息的截图。详见 [SECURITY.md](SECURITY.md)。

## 从源码构建

准备 Node.js 24、Rust stable MSVC、Visual Studio C++ Build Tools、Windows SDK 和 WebView2。依赖版本由两个锁文件固定。

```powershell
npm ci
npm test
$env:BROWSER_CHANNEL = 'msedge'
npm run test:ui
cargo test --manifest-path src-tauri/Cargo.toml --release --locked --lib --features custom-protocol
cargo build --manifest-path src-tauri/Cargo.toml --release --locked --features custom-protocol
node tests/statusline.mjs
```

`npm run test:ui` 先构建前端，再使用模拟数据测试桌面和浮条。没有 Edge 时可执行 `npx playwright install chromium` 并移除 `BROWSER_CHANNEL`。只需构建时可用 `npm run build` 跳过界面测试。程序位于 `src-tauri/target/release/quota-trio.exe`。另有一项 Harness 账号实测默认跳过。

## 来源与许可

基于 [Moolmool114/codex-quota](https://github.com/Moolmool114/codex-quota) 的 Windows 桌面工具演进，保留原作者的 MIT 许可与版权声明。Quota Trio 采用 [MIT](LICENSE) 许可。各产品名称与商标归原权利人所有，本项目独立维护。
