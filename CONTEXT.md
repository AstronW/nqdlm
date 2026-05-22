# CONTEXT.md

领域语言术语表。在 issue 标题、重构方案、测试名称中使用本表中定义的术语，避免同义词漂移。

## 平台

- **平台 (Platform)** — 音乐来源。枚举值 `Netease`（网易云音乐）和 `Tencent`（QQ 音乐）。不要用 "netease"、"qq"、"QQ 音乐" 等变体。
- **凭证 (Credential / Token)** — 用户登录后获得的认证信息。每个平台独立持有。凭证有过期时间（expires_at），过期后可通过 `refresh` 刷新或需重新登录。

## 内容类型

- **歌曲 (Song)** — 单首可下载的音乐。包含 id、名称 (name)、歌手列表 (artists)、所属专辑 (album)、封面图(pic_url)。
- **专辑 (Album)** — 同一发行下的歌曲集合，如 "十一月的萧邦"。id、名称、封面、描述、歌曲列表。
- **歌单 (Playlist)** — 用户或系统创建/收藏的歌曲集合，如 "华语经典 500 首"。id、名称、封面、描述、歌曲列表。

## URL 解析

- **链接 (URL)** — 指向歌曲/专辑/歌单的分享链接。网易云格式 `music.163.com/#/<type>?id=<id>`，QQ 音乐格式 `y.qq.com/n/ryqq_v2/<type>/<id>`。
- **智能解析 (URL Parsing)** — 从 URL 中提取 content type、platform 和 resource id，无需用户显式指定 `--platform` 和 `--type`。

## 下载

- **音质 (Quality)** — 七级：`Master`（超清母带）、`Surround`（环绕声）、`Stereo`（立体声）、`Hires`、`Lossless`（无损）、`Exhigh`（极高）、`Standard`（标准）。默认 `Lossless`。
- **降级 (Fallback)** — 当请求音质不可用时，API 自动返回可用音质；不需调用方手动重试。
- **并发 (Concurrency)** — 同一时刻并行下载的歌曲数，默认 5。
- **输出目录 (Output Directory)** — 默认当前工作目录，`-o` 覆盖。歌单/专辑自动创建 `playlist-{name}/` 或 `album-{name}/` 子目录；单曲平铺。

## 歌词

- **LRC** — 带时间戳的同步歌词格式。默认不保存外部 `.lrc` 文件，使用 `--save-lrc` 启用。歌词始终嵌入音频文件。
- **同步歌词 (Synchronized Lyrics)** — 从原始 LRC 解析时间戳后嵌入音频文件。翻译歌词不写入外部 `.lrc`，也不嵌入音频文件。

## 元数据 (Metadata)

嵌入音频文件内的标签信息。五个字段：

- **歌曲名** (song name)
- **歌手** (artist)
- **专辑名** (album name)
- **专辑封面** (cover art) — 从 `pic_url` 下载并嵌入
- **歌词** (lyrics) — MP3/ID3v2 写入同步歌词帧；其他格式写入原始 LRC 文本
