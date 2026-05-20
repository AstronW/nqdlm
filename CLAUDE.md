# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## 项目概述

nqdlm 是一个 Rust 命令行程序，用于下载网易云音乐和 QQ 音乐平台的音乐。命令行参数解析使用 `clap`，音乐平台 API 交互使用 `netease-qq-music-api`。

## 构建与开发

```bash
cargo build              # 调试构建
cargo build --release    # 发布构建
cargo run                # 构建并运行
cargo test               # 运行所有测试
cargo test -- <filter>   # 运行匹配名称的单个测试
cargo clippy -- -D warnings  # 代码检查
cargo fmt -- --check     # 格式检查
```

## 架构

### 模块划分

- **CLI** (`src/cli.rs`) — `clap` derive 宏。顶层 `nqdlm <url|id> [options]` 智能解析模式，唯一子命令 `nqdlm login`。选项：`--platform`、`--type`、`--quality`（默认 `lossless`）、`--concurrency`（默认 5）、`--output`/`-o`（默认 `./`）、`-y`（跳过确认）。
- **URL 解析** (`src/url.rs`) — 从网易云 (`music.163.com/#/<type>?id=`) 和 QQ 音乐 (`y.qq.com/n/ryqq_v2/<type>/`) 链接中提取 resource type（song/album/playlist）和 id。URL 优先于显式参数。
- **凭证管理** (`src/auth.rs`) — `~/.config/nqdlm/credentials.json` 单文件存储，按平台分 key。加载时检查 `is_expired()`，过期则尝试 `refresh()`，刷新成功自动写回，失败则提示重新登录。`nqdlm login` 进入交互选择平台 → 显示字符 QR 码（通过 `LoginSession::qr_code()`）→ 轮询 `status()` 等待扫码确认。
- **下载编排** (`src/download.rs`) — 对歌单/专辑：先获取歌曲列表并预览确认（除非 `-y`），再按 `--concurrency` 并行下载每首歌。对单曲：跳过预览直接下载。并行用 `tokio::task::spawn` + `Semaphore` 控制上限。
- **元数据与歌词** (`src/metadata.rs`) — 嵌入五个字段（歌曲名/歌手/专辑名/封面/歌词）。MP3 用 ID3v2，FLAC 用 Vorbis Comment。LRC 同时存为外部 `.lrc` 文件 + 内嵌纯文本 + 内嵌 LRC。
- **进度展示** (`src/display.rs`) — `indicatif::MultiProgress`：总进度条 + 每个活跃下载一行迷你进度条。
- **文件工具** (`src/file.rs`) — 文件名安全化（删除非法字符）、重名自动加序号、输出目录创建。

### 关键决策

- 只有 `login` 一个子命令，其余全部走 `nqdlm <url|id>` 智能解析
- URL 解析推断 platform 和 type，显式参数仅作无 URL 时的回退
- 歌曲级并行下载，默认 5 并发（`Semaphore`）
- 音质不可用时由 API 自动降级，不需手动重试
- 凭证过期/未登录均弹出询问登录，提示文字不同
- `nqdlm <url>` 时平台由 URL 确定，直接出对应 QR；`nqdlm login` 时询问平台
- 封面下载重试 3 次，失败不影响音频下载
- QR 码：V1 用 `image` crate 解码 `LoginSession::qr_code()` 的 PNG → Unicode 半块字符（▀▄█）渲染。不修改 `netease-qq-music-api`。如果显示效果不佳，V2 引入 `rqrr`（解码 QR 数据）+ `qrcode`（重新编码）
- 下载完成显示汇总（成功/失败数和列表）
- Ctrl+C 立即终止，已下载文件保留

## Agent skills

### Issue tracker

Local markdown — issues live under `.scratch/<feature-slug>/`. See `docs/agents/issue-tracker.md`.

### Triage labels

Default vocabulary (all five roles use their canonical names). See `docs/agents/triage-labels.md`.

### Domain docs

Single-context repo — one `CONTEXT.md` + `docs/adr/` at the root. See `docs/agents/domain.md`.
