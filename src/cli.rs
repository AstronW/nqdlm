use clap::{Parser, Subcommand, ValueEnum, ValueHint};
use netease_qq_music_api::models::SongQuality;

use crate::url::ResourceType;

#[derive(Parser)]
#[command(name = "nqdlm", about = "网易云音乐与 QQ 音乐下载工具")]
pub struct CliArgs {
    #[command(subcommand)]
    pub command: Option<Command>,

    /// 音乐 URL 或 ID
    #[arg(value_name = "INPUT", value_hint = ValueHint::Other)]
    pub input: Option<String>,

    /// 平台
    #[arg(short, long, value_enum)]
    pub platform: Option<PlatformArg>,

    /// 资源类型
    #[arg(short = 'T', long, value_enum)]
    pub resource_type: Option<ResourceType>,

    /// 音质
    #[arg(short, long, value_enum, default_value_t = SongQualityArg::Lossless)]
    pub quality: SongQualityArg,

    /// 并行下载数
    #[arg(short = 'C', long, default_value_t = 5)]
    pub concurrency: usize,

    /// 输出目录
    #[arg(short = 'o', long, default_value = ".")]
    pub output: String,

    /// 跳过下载确认
    #[arg(short = 'y')]
    pub skip_prompt: bool,

    /// 保存外部 .lrc 歌词文件
    #[arg(long)]
    pub save_lrc: bool,
}

#[derive(Subcommand)]
pub enum Command {
    /// 登录音乐平台
    Login {
        /// 平台（不指定则交互选择）
        #[arg(short, long, value_enum)]
        platform: Option<PlatformArg>,
    },
    /// 生成 Shell 补全脚本
    Completions {
        /// Shell 类型
        shell: clap_complete::Shell,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum PlatformArg {
    Netease,
    Tencent,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum SongQualityArg {
    Master,
    Surround,
    Stereo,
    Hires,
    Lossless,
    Exhigh,
    Standard,
}

impl From<SongQualityArg> for SongQuality {
    fn from(q: SongQualityArg) -> Self {
        match q {
            SongQualityArg::Master => SongQuality::Master,
            SongQualityArg::Surround => SongQuality::Surround,
            SongQualityArg::Stereo => SongQuality::Stereo,
            SongQualityArg::Hires => SongQuality::Hires,
            SongQualityArg::Lossless => SongQuality::Lossless,
            SongQualityArg::Exhigh => SongQuality::Exhigh,
            SongQualityArg::Standard => SongQuality::Standard,
        }
    }
}

impl From<PlatformArg> for netease_qq_music_api::models::Platform {
    fn from(p: PlatformArg) -> Self {
        match p {
            PlatformArg::Netease => netease_qq_music_api::models::Platform::Netease,
            PlatformArg::Tencent => netease_qq_music_api::models::Platform::Tencent,
        }
    }
}
