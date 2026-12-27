use rodio::{OutputStream, Sink, Source};
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Duration;

#[derive(Clone, Copy)]
enum SoundKind {
    Bark,
    Yip,
    DoubleBark,
    Sigh,
}

pub struct BarkPlayer {
    tx: Sender<SoundKind>,
}

impl BarkPlayer {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel::<SoundKind>();
        thread::spawn(move || {
            let Ok((_stream, handle)) = OutputStream::try_default() else {
                while rx.recv().is_ok() {}
                return;
            };

            while let Ok(kind) = rx.recv() {
                if let Ok(sink) = Sink::try_new(&handle) {
                    match kind {
                        SoundKind::Bark => {
                            sink.append(WolfTone::new(44_100, 420.0, 170.0, 0.16, 0.28));
                        }
                        SoundKind::Yip => {
                            sink.append(WolfTone::new(44_100, 620.0, 390.0, 0.11, 0.22));
                        }
                        SoundKind::DoubleBark => {
                            sink.append(WolfTone::new(44_100, 460.0, 210.0, 0.13, 0.25));
                            sink.append(rodio::source::Zero::<f32>::new(1, 44_100).take_duration(Duration::from_millis(65)));
                            sink.append(WolfTone::new(44_100, 500.0, 220.0, 0.14, 0.26));
                        }
                        SoundKind::Sigh => {
                            sink.append(WolfTone::new(44_100, 280.0, 140.0, 0.28, 0.12));
                        }
                    }
                    sink.sleep_until_end();
                }
            }
        });
        Self { tx }
    }

    pub fn play_bark(&self) {
        let _ = self.tx.send(SoundKind::Bark);
    }

    pub fn play_yip(&self) {
        let _ = self.tx.send(SoundKind::Yip);
    }

    pub fn play_double_bark(&self) {
        let _ = self.tx.send(SoundKind::DoubleBark);
    }

    pub fn play_sigh(&self) {
        let _ = self.tx.send(SoundKind::Sigh);
    }
}

struct WolfTone {
    sample_rate: u32,
    sample_idx: u32,
    total_samples: u32,
    f_start: f32,
    f_end: f32,
    gain: f32,
}

impl WolfTone {
    fn new(sample_rate: u32, f_start: f32, f_end: f32, secs: f32, gain: f32) -> Self {
        Self {
            sample_rate,
            sample_idx: 0,
            total_samples: (sample_rate as f32 * secs) as u32,
            f_start,
            f_end,
            gain,
        }
    }
}

impl Iterator for WolfTone {
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        if self.sample_idx >= self.total_samples {
            return None;
        }
        let t = self.sample_idx as f32 / self.sample_rate as f32;
        let progress = self.sample_idx as f32 / self.total_samples as f32;
        self.sample_idx += 1;

        let freq = self.f_start + (self.f_end - self.f_start) * progress;
        let phase = (t * freq) % 1.0;
        let tri = 4.0 * (phase - 0.5).abs() - 1.0;

        let env = if progress < 0.08 {
            progress / 0.08
        } else {
            (1.0 - (progress - 0.08) / 0.92).powi(2)
        };

        Some(tri * env * self.gain)
    }
}

impl Source for WolfTone {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> u16 {
        1
    }

    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn total_duration(&self) -> Option<Duration> {
        Some(Duration::from_secs_f32(
            self.total_samples as f32 / self.sample_rate as f32,
        ))
    }
}
