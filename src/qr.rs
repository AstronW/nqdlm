use anyhow::Context;
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use image::GenericImageView;

/// QR 码在终端中的目标宽度（字符数）。
const TARGET_WIDTH: u32 = 45;

/// 白色背景横向 margin（列数）。纵向 margin 取其一半以保持视觉方形。
const SIDE_MARGIN: usize = 4;

/// ANSI TrueColor：白色背景 + 黑色前景。
const COLOR_ON: &str = "\x1b[48;2;255;255;255m\x1b[38;2;0;0;0m";
const COLOR_OFF: &str = "\x1b[0m";

/// 从 data URL（"data:image/png;base64,..."）渲染 QR 码到终端。
///
/// 缩放 → 半块字符（▀▄█）打包纵向像素 → ANSI 白底黑字
/// → 在所有终端主题下产生正方形、可扫码的输出。
pub fn render_qr(data_url: &str) -> anyhow::Result<String> {
    let b64 = data_url
        .strip_prefix("data:image/png;base64,")
        .context("无效的 data URL 前缀")?;

    let png_bytes = BASE64.decode(b64).context("base64 解码失败")?;
    let img = image::load_from_memory(&png_bytes).context("PNG 解码失败")?;

    let (orig_w, orig_h) = img.dimensions();
    let target_h = TARGET_WIDTH * orig_h / orig_w;
    let gray = image::imageops::resize(
        &img.to_luma8(),
        TARGET_WIDTH,
        target_h,
        image::imageops::FilterType::Nearest,
    );

    let width = TARGET_WIDTH as usize;
    let height = target_h as usize;

    if height < 2 {
        anyhow::bail!("QR 码图片太小");
    }

    // 终端格子宽高比约为 1:2，margin 纵向减半以保持方形
    let top_margin = SIDE_MARGIN / 2;
    let total_width = width + SIDE_MARGIN * 2;

    let mut output = String::new();
    output.push_str(COLOR_ON);

    // 上边距
    for _ in 0..top_margin {
        push_white_row(&mut output, total_width);
    }

    // QR 主体：半块字符渲染
    for row in (0..height).step_by(2) {
        push_white_pad(&mut output, SIDE_MARGIN);

        for col in 0..width {
            let top_dark = gray.get_pixel(col as u32, row as u32).0[0] < 128;
            let bot_dark = if row + 1 < height {
                gray.get_pixel(col as u32, (row + 1) as u32).0[0] < 128
            } else {
                false
            };

            output.push(match (top_dark, bot_dark) {
                (true, true) => '\u{2588}',
                (true, false) => '\u{2580}',
                (false, true) => '\u{2584}',
                (false, false) => ' ',
            });
        }

        push_white_pad(&mut output, SIDE_MARGIN);
        output.push('\n');
    }

    // 下边距
    for _ in 0..top_margin {
        push_white_row(&mut output, total_width);
    }

    output.push_str(COLOR_OFF);
    Ok(output)
}

fn push_white_row(output: &mut String, width: usize) {
    for _ in 0..width {
        output.push(' ');
    }
    output.push('\n');
}

fn push_white_pad(output: &mut String, count: usize) {
    for _ in 0..count {
        output.push(' ');
    }
}
