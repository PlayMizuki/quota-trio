# Privacy and security

## What the app accesses

- Codex uses a local app-server process and recent rollout files. Claude Code optionally feeds rate limits to a status-line adapter. Quota Trio does not ask for provider passwords or API keys.
- Gemini quota requests go to the local Antigravity daemon over loopback. Gemini usage reads selected metadata from local conversation databases in read-only mode.
- DeepSeek Harness runs its own one-shot balance check. Its runtime also aggregates local compressed session records on demand. Only use trusted client installations. The app checks its versioned helper files and stops on mismatches.
- Local logs can contain private text. Usage views parse local records to derive counts. The app does not send those logs to a Quota Trio server. The provider clients may contact their own services. There is no central Quota Trio service.
- Settings and snapshots in `%APPDATA%\Quota Trio` are local, unencrypted files. The DeepSeek snapshot includes amounts. Hiding them affects presentation only. `QUOTA_TRIO_DATA_DIR` can point to an independent local folder. Keep data directories out of shared or synchronized folders.
- Uninstall by disabling launch at sign-in, restoring any previous Claude Code status line and quitting the app. Remove the extracted application folder. If desired, remove only the app's own cache and the dedicated `quota-trio-1-3` Harness profile. Keep the provider profiles and session logs.

## Reporting problems

Use [private vulnerability reporting](https://github.com/PlayMizuki/quota-trio/security/advisories/new) if available. If unavailable, open a minimal issue asking for private contact, without disclosing sensitive details. For ordinary bugs, include the app version, Windows version, provider, reproduction steps and a synthetic example.

请勿在公开反馈中粘贴密钥、登录信息、令牌、真实提示词、余额快照、数据库、完整日志或包含本机路径的截图。请使用脱敏后的最小复现数据。
