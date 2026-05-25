# nqdlm examples

将命令中的 `*_URL_HERE` 和 `*_ID_HERE` 替换为实际 URL 或 ID 后再运行。

## URL 输入

```bash
# 网易云音乐单曲
nqdlm 'NETEASE_SONG_URL_HERE'

# 网易云音乐专辑，保存到指定目录
nqdlm -o ~/music 'NETEASE_ALBUM_URL_HERE'

# 网易云音乐歌单，跳过确认提示
nqdlm -y 'NETEASE_PLAYLIST_URL_HERE'

# QQ 音乐单曲，额外保存外部 LRC 文件
nqdlm --save-lrc 'TENCENT_SONG_URL_HERE'

# QQ 音乐歌单，提高并发数
nqdlm -C 10 'TENCENT_PLAYLIST_URL_HERE'
```

## ID 输入

```bash
# 网易云音乐单曲 ID
nqdlm --platform netease -T song NETEASE_SONG_ID_HERE

# 网易云音乐专辑 ID
nqdlm --platform netease -T album NETEASE_ALBUM_ID_HERE

# 网易云音乐歌单 ID
nqdlm --platform netease -T playlist NETEASE_PLAYLIST_ID_HERE

# QQ 音乐单曲 ID
nqdlm --platform tencent -T song TENCENT_SONG_ID_HERE

# QQ 音乐专辑 ID
nqdlm --platform tencent -T album TENCENT_ALBUM_ID_HERE

# QQ 音乐歌单 ID
nqdlm --platform tencent -T playlist TENCENT_PLAYLIST_ID_HERE
```

## 常用组合

```bash
# 无损音质，指定输出目录，额外保存 LRC
nqdlm -q lossless -o ~/music --save-lrc 'SONG_URL_HERE'

# 标准音质，下载歌单，跳过确认，限制并发为 3
nqdlm -q standard -C 3 -y 'PLAYLIST_URL_HERE'

# 生成 fish 补全脚本
nqdlm completions fish > ~/.config/fish/completions/nqdlm.fish
```
