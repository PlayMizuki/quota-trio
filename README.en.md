# Quota Trio

A small floating Windows bar for Codex, Claude Code, Gemini in Antigravity and DeepSeek Harness. See remaining limits, reset times and local token counts without opening four dashboards.

[Windows x64 download](https://github.com/PlayMizuki/quota-trio/releases/latest) · [简体中文](README.md) · [Privacy](SECURITY.md)

<p><img src="docs/bar.png" width="350" alt="Compact bar with synthetic balances and percentages"></p>

## Start

Extract the portable ZIP to a trusted, permanent location on Windows 10 or 11 with [WebView2](https://developer.microsoft.com/microsoft-edge/webview2/). Compare its SHA-256 with the release checksum and start `quota-trio.exe`. The binary is unsigned. Set **设置 → 语言 → English** to switch languages.

Click the bar to open the dashboard. Click a provider to see reset times and local usage. Toggle **5h / 7d** on the left. A **7d** badge marks a weekly-only Codex plan. Drag the bar to the screen edge to collapse it. Right-click the bar or tray to hide DeepSeek amounts in the UI. Local balance updates continue.

| Source | Setup |
| --- | --- |
| Codex | Sign in to Codex and make `codex.exe` available. The app uses the local app-server and can fall back to recent session records. |
| Claude Code | Select **Claude → Connect the status line**. Merge the generated `statusLine` into `~/.claude/settings.json`. Back up any existing status line first. |
| Gemini | Start Antigravity. Only Gemini limits appear. Local desktop and CLI responses are deduplicated. |
| DeepSeek | Sign in to the desktop Harness. A dedicated, checked profile under `~/.dsh/profiles/quota-trio-1-3` queries its account service. No additional key is needed. |

Claude Code sends [rate limits](https://code.claude.com/docs/en/statusline) after a supported reply. Refreshing rereads the last local sample. The status-line adapter keeps only numeric limits and timestamps. Update its path if you move the executable. Restore the previous status-line command to disconnect.

Custom Harness installation folders can be selected with `QUOTA_TRIO_HARNESS_DIR`. To add one local session directory, set `QUOTA_TRIO_DSH_SESSIONS`. The integration uses internal Harness interfaces tested with the Windows 0.3.0 series. A client update may require changes. Each currency is shown separately. When a quota window is unavailable, the usage view labels its rolling five-hour or seven-day range. Local totals can differ from provider billing.

## Build and test

Install Node 24, stable Rust MSVC, Visual Studio C++ Build Tools, the Windows SDK and WebView2.

```powershell
npm ci
npm test
$env:BROWSER_CHANNEL = 'msedge'
npm run test:ui
cargo test --manifest-path src-tauri/Cargo.toml --release --locked --lib --features custom-protocol
cargo build --manifest-path src-tauri/Cargo.toml --release --locked --features custom-protocol
node tests/statusline.mjs
```

The UI test builds the frontend and runs on synthetic data. Use `npm run build` for a build without UI tests. The portable executable is `src-tauri/target/release/quota-trio.exe`.

Based on [Moolmool114/codex-quota](https://github.com/Moolmool114/codex-quota). The original MIT copyright notice is retained in [LICENSE](LICENSE). Product names and trademarks belong to their owners. Quota Trio is independently maintained.
