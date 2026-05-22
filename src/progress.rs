use indicatif::{MultiProgress, ProgressBar, ProgressDrawTarget, ProgressStyle};
use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};

const PROGRESS_REFRESH_RATE: u8 = 10;
const SONG_MESSAGE_MAX_CHARS: usize = 72;
const MAX_SONG_ROWS: usize = 5;

pub(crate) struct DownloadProgress {
    mp: MultiProgress,
    overall: ProgressBar,
    max_song_rows: usize,
    visible_bars: Mutex<VecDeque<ProgressBar>>,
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

        Self {
            mp,
            overall,
            max_song_rows: song_rows_to_keep(total),
            visible_bars: Mutex::new(VecDeque::new()),
        }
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
        let mut visible_bars = self.visible_bars.lock().unwrap();
        visible_bars.push_back(pb.clone());
        self.trim_visible_bars(&mut visible_bars);
        pb
    }

    pub(crate) fn finish_song(&self, pb: &ProgressBar, message: String) {
        pb.set_style(
            ProgressStyle::default_spinner()
                .template("  {msg}")
                .unwrap(),
        );
        pb.finish_with_message(truncate_song_message(&message));

        let mut visible_bars = self.visible_bars.lock().unwrap();
        self.trim_visible_bars(&mut visible_bars);
    }

    pub(crate) fn inc_completed(&self) {
        self.overall.inc(1);
    }

    pub(crate) fn finish_all(&self) {
        self.overall.finish_with_message("完成");
        self.overall.tick();
    }

    fn trim_visible_bars(&self, visible_bars: &mut MutexGuard<'_, VecDeque<ProgressBar>>) {
        while visible_bars.len() > self.max_song_rows {
            if let Some(old_pb) = visible_bars.pop_front() {
                old_pb.finish_and_clear();
                self.mp.remove(&old_pb);
            }
        }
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

fn song_rows_to_keep(total: u64) -> usize {
    let total = usize::try_from(total).unwrap_or(usize::MAX);
    total.min(MAX_SONG_ROWS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_all_rows_when_total_is_small() {
        assert_eq!(song_rows_to_keep(4), 4);
    }

    #[test]
    fn caps_visible_rows_for_large_downloads() {
        assert_eq!(song_rows_to_keep(60), 5);
    }

    #[test]
    fn truncates_long_song_messages() {
        let message = "a".repeat(80);
        let truncated = truncate_song_message(&message);
        assert_eq!(truncated.chars().count(), SONG_MESSAGE_MAX_CHARS + 3);
        assert!(truncated.ends_with("..."));
    }
}
