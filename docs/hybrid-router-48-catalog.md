# Issue #48 — approved 28-component catalog review

Reviewed upstream repository identities and official Docker MCP registry source on 2026-12-13. This is a capability/identity matrix, not a claim that every server has been installed or run. Registry metadata can change; only the actual local catalog and reviewed gateway profile establish availability. A dash means no exact registry match established in this audit, not proof of absence. Native recipes and existing adapters still require execution and protocol validation. Additional components remain opt-in follow-up scope (#40/#41).

| Component | Upstream | Route / placement | Verified registry ID | Notes |
|---|---|---|---|---|
| BrowserOS neo | [Source](https://github.com/browseros-ai/BrowserOS) | Native GUI + HTTP | — | Existing adapter; enable actual MCP in browser |
| Mobile Next | [Source](https://github.com/mobile-next/mobile-mcp) | Native | — | Existing adapter; Node, ADB or Apple host |
| Android us-all | [Source](https://github.com/us-all/android-mcp-server) | Native | — | Existing adapter; device authorization; ADB |
| Android minhalvp | [Source](https://github.com/minhalvp/android-mcp-server) | Native | — | Existing adapter; uvx, ADB |
| Desktop Commander | [Source](https://github.com/wonderwhy-er/DesktopCommanderMCP) | Native or Docker | desktop-commander | Exact upstream match; Docker scoped filesystem differs from host desktop |
| Windows MCP | [Source](https://github.com/CursorTouch/Windows-MCP) | Native | — | Pinned recipe; Python 3.14; Windows desktop access |
| Screenshot MCP | [Source](https://github.com/ZhaiSoul/screenshot-mcp) | Native | — | Pinned verified ZIP recipe; Windows session |
| Screencast MCP | [Source](https://github.com/TMHSDigital/screencast-mcp) | Native | — | Pinned recipe; Node 22+, FFmpeg 8; noncommercial license |
| Chrome DevTools MCP | [Source](https://github.com/ChromeDevTools/chrome-devtools-mcp) | Native | — | Pinned isolated-browser recipe; Node, Chrome |
| Playwright MCP | [Source](https://github.com/microsoft/playwright-mcp) | Native or Docker | playwright | Pinned native recipe; exact Microsoft Docker match, not playwright-mcp-server |
| OS Doctor | [Source](https://github.com/brenordv/mcp-os-doctor) | Native | — | Windows diagnostics; additional setup follow-up |
| Sysinternals MCP | [Source](https://github.com/nijosmsft/sysinternals-mcp) | Native | — | User-provided Sysinternals binaries; follow-up |
| Appium MCP | [Source](https://github.com/appium/appium-mcp) | Native | — | Appium and device/session setup; follow-up |
| Everything Search | [Source](https://github.com/mamertofabian/mcp-everything-search) | Native | — | Windows Everything service; follow-up |
| PowerShell MCP | [Source](https://github.com/IMRRD/powershell-mcp) | Native | — | Sensitive command and remote administration; explicit scope; follow-up |
| Filesystem MCP | [Source](https://github.com/modelcontextprotocol/servers/tree/main/src/filesystem) | Native or Docker | filesystem | Exact reference project; configure scoped paths, Docker network disabled |
| FFmpeg MCP | [Source](https://github.com/ashutos1997/ffmpeg-mcp-server) | Native | — | FFmpeg/FFprobe and hardware dependencies; registry ffmpeg is a different CLI wrapper |
| Git MCP | [Source](https://github.com/modelcontextprotocol/servers/tree/main/src/git) | Native | — | Reference Git server source confirmed; scoped repositories; follow-up |
| Context7 | [Source](https://github.com/upstash/context7) | Remote or Docker | context7 | Registry remote entry, optional CONTEXT7_API_KEY header; use gateway for custom header |
| DBHub | [Source](https://github.com/bytebase/dbhub) | Native | — | Database credentials and scopes; follow-up |
| Docker MCP | [Source](https://github.com/L337-org/docker-mcp) | External privileged only | — | Registry docker is a different raw socket CLI wrapper; excluded from managed gateway |
| Open Transcribe MCP | [Source](https://github.com/fbossiere/open-transcribe-mcp) | Native / external | — | Provider credentials and audio consent; follow-up |
| Local Whisper MCP | [Source](https://github.com/OrihuelaConde/local-whisper-mcp) | Native | — | CPU/GPU, models and local media; follow-up |
| MobileBuildMCP | [Source](https://github.com/getsentry/MobileBuildMCP) | Remote Apple host | — | Apple toolchain; not a native Windows build server |
| LosslessCut | [Source](https://github.com/mifi/lossless-cut) | Desktop app | N/A | Not an MCP server; media workflow follow-up |
| ClaudeClip | [Source](https://github.com/gulkoa/claudeclip) | Native | — | FFmpeg video editing; follow-up |
| FFmpeg + FFprobe | [Source](https://ffmpeg.org/download.html) | CLI dependency | N/A | Not MCP servers; media dependency |
| yt-dlp MCP | [Source](https://github.com/manshaaazar/yt-dlp-mcp) | Native | — | Media download and metadata; follow-up |

Registry source evidence: [desktop-commander](https://github.com/docker/mcp-registry/blob/main/servers/desktop-commander/server.yaml), [filesystem](https://github.com/docker/mcp-registry/blob/main/servers/filesystem/server.yaml), [playwright](https://github.com/docker/mcp-registry/blob/main/servers/playwright/server.yaml), [context7](https://github.com/docker/mcp-registry/blob/main/servers/context7/server.yaml). Separate [Docker Hub](https://github.com/docker/mcp-registry/blob/main/servers/dockerhub/server.yaml) is ID `dockerhub`, not Docker Engine administration. The [docker](https://github.com/docker/mcp-registry/blob/main/servers/docker/server.yaml) entry mounts the Docker socket and is blocked. The [ffmpeg](https://github.com/docker/mcp-registry/blob/main/servers/ffmpeg/server.yaml) entry is not the selected FFmpeg MCP. Registry IDs are not launch commands. Runtime availability and tool grants must be reviewed independently.
