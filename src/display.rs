use indicatif::{MultiProgress, ProgressBar, ProgressStyle};
use std::sync::Mutex;

pub struct DownloadProgress {
    mp: MultiProgress,
    overall: ProgressBar,
    song_bars: Mutex<Vec<ProgressBar>>,
}

impl DownloadProgress {
    pub fn new(total: u64) -> Self {
        let mp = MultiProgress::new();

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
            song_bars: Mutex::new(Vec::new()),
        }
    }

    pub fn add_song(&self, name: &str) -> ProgressBar {
        let pb = self.mp.add(ProgressBar::new(0));
        pb.set_style(
            ProgressStyle::default_bar()
                .template("  {spinner:.dim} [{bar:30.dim}] {bytes}/{total_bytes} {msg}")
                .unwrap()
                .progress_chars("=>-"),
        );
        pb.set_message(name.to_string());
        self.song_bars.lock().unwrap().push(pb.clone());
        pb
    }

    pub fn inc_completed(&self) {
        self.overall.inc(1);
    }

    pub fn finish_all(&self) {
        self.overall.finish_with_message("完成");
        if let Ok(bars) = self.song_bars.lock() {
            for pb in bars.iter() {
                if !pb.is_finished() {
                    pb.finish_and_clear();
                }
            }
        }
    }
}
