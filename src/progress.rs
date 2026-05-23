use indicatif::{MultiProgress, ProgressBar, ProgressDrawTarget, ProgressStyle};

const PROGRESS_REFRESH_RATE: u8 = 10;
const SONG_MESSAGE_MAX_CHARS: usize = 72;

pub(crate) struct DownloadProgress {
    mp: MultiProgress,
    overall: ProgressBar,
}

impl DownloadProgress {
    pub(crate) fn new(total: u64) -> Self {
        let mp = MultiProgress::with_draw_target(ProgressDrawTarget::stderr_with_hz(
            PROGRESS_REFRESH_RATE,
        ));
        let overall = mp.add(ProgressBar::new(total));
        overall.set_style(
            ProgressStyle::default_bar()
                .template(
                    "{spinner:.green} [{elapsed_precise}] [{bar:40.cyan/blue}] {pos}/{len} 首 ({msg})",
                )
                .unwrap()
                .progress_chars("#>-"),
        );
        overall.set_message("准备中...");

        Self { mp, overall }
    }

    pub(crate) fn add_song(&self, name: &str) -> ProgressBar {
        let pb = self.mp.insert_before(&self.overall, ProgressBar::new(0));
        pb.set_style(
            ProgressStyle::default_bar()
                .template("  {spinner:.dim} [{bar:30.dim}] {bytes}/{total_bytes} {msg}")
                .unwrap()
                .progress_chars("=>-"),
        );
        pb.set_message(truncate_song_message(name));
        pb
    }

    pub(crate) fn finish_song(&self, pb: &ProgressBar, message: String) {
        pb.finish_and_clear();
        self.mp.remove(pb);
        let _ = self.mp.println(truncate_song_message(&message));
    }

    pub(crate) fn inc_completed(&self) {
        self.overall.inc(1);
    }

    pub(crate) fn finish_all(&self) {
        self.overall.finish_with_message("完成");
        self.overall.tick();
    }
}

pub(crate) fn truncate_song_message(message: &str) -> String {
    let mut chars = message.chars();
    let truncated = chars
        .by_ref()
        .take(SONG_MESSAGE_MAX_CHARS)
        .collect::<String>();
    if chars.next().is_some() {
        format!("{truncated}...")
    } else {
        truncated
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncates_long_song_messages() {
        let message = "a".repeat(80);
        let truncated = truncate_song_message(&message);
        assert_eq!(truncated.chars().count(), SONG_MESSAGE_MAX_CHARS + 3);
        assert!(truncated.ends_with("..."));
    }
}
