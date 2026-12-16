//! Record the isolated compositor on a wall clock, including idle time.
use std::{
    fs::{self, File},
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Condvar, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, anyhow, ensure};
use serde_json::{Value, json};

use crate::voice::{output_with_timeout, run_status_timeout};

fn now_secs() -> Result<f64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs_f64())
}

fn encode_video(output: &Path) -> Result<()> {
    let text = fs::read_to_string(output.join("frames.jsonl"))?;
    let frames: Vec<Value> = text
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    ensure!(
        frames.len() >= 2 && frames.last().and_then(|f| f["end"].as_bool()) == Some(true),
        "Incomplete screen recording"
    );

    let timeline = output.join("screen.ffconcat");
    {
        let mut manifest = BufWriter::new(File::create(&timeline)?);
        writeln!(manifest, "ffconcat version 1.0")?;
        for pair in frames.windows(2) {
            let file = pair[0]["file"].as_str().context("missing frame file")?;
            let t0 = pair[0]["time"].as_f64().context("missing frame time")?;
            let t1 = pair[1]["time"].as_f64().context("missing following time")?;
            writeln!(manifest, "file frames/{file}")?;
            writeln!(manifest, "duration {:.6}", t1 - t0)?;
        }
        let last_file = frames[frames.len() - 2]["file"]
            .as_str()
            .context("missing final frame file")?;
        writeln!(manifest, "file frames/{last_file}")?;
        manifest.flush()?;
    }

    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-v", "error", "-nostdin", "-i"]).arg(&timeline);

    let timing_path = output.join("audio-start.json");
    let instruction_wav = output.join("instruction.wav");
    if timing_path.exists() && instruction_wav.exists() {
        let timing: Value = serde_json::from_str(&fs::read_to_string(&timing_path)?)?;
        let start = frames[0]["time"].as_f64().context("missing start time")?;
        let offset = timing["instruction"]
            .as_f64()
            .context("missing instruction start time")?
            - start;
        cmd.args(["-itsoffset", &offset.to_string(), "-i"])
            .arg(&instruction_wav)
            .args(["-c:a", "aac", "-af", "apad", "-shortest"]);
    }

    cmd.args([
        "-vf",
        "fps=20",
        "-c:v",
        "libx264",
        "-threads",
        "4",
        "-pix_fmt",
        "yuv420p",
        "-crf",
        "15",
        "-movflags",
        "+faststart",
    ])
    .arg(output.join("screen.mp4"));

    run_status_timeout(&mut cmd, Duration::from_secs(120))
}

pub struct ScreenRecorder {
    output: PathBuf,
    stop: Arc<(Mutex<bool>, Condvar)>,
    worker: Option<JoinHandle<Result<()>>>,
}

impl ScreenRecorder {
    pub fn start(output: &Path, env: Vec<(String, String)>) -> Result<Self> {
        let frames_dir = output.join("frames");
        fs::create_dir(&frames_dir)?;
        let stop = Arc::new((Mutex::new(false), Condvar::new()));
        let worker_stop = Arc::clone(&stop);
        let manifest_path = output.join("frames.jsonl");

        let worker = thread::spawn(move || -> Result<()> {
            let mut manifest = BufWriter::new(File::create(&manifest_path)?);
            let mut previous: Option<Vec<u8>> = None;
            let mut count: usize = 0;

            loop {
                if *worker_stop.0.lock().unwrap() {
                    break;
                }
                let start = Instant::now();
                let mut cmd = Command::new("grim");
                cmd.args(["-c", "-l", "2", "-"]);
                for (k, v) in &env {
                    cmd.env(k, v);
                }
                let raw = output_with_timeout(&mut cmd, Duration::from_secs(3), None)?;
                let timestamp = now_secs()?;
                if previous.as_deref() != Some(raw.as_slice()) {
                    let name = format!("{count:05}.png");
                    fs::write(frames_dir.join(&name), &raw)?;
                    writeln!(manifest, "{}", json!({"time": timestamp, "file": name}))?;
                    manifest.flush()?;
                    previous = Some(raw);
                    count += 1;
                }
                let wait = Duration::from_millis(50).saturating_sub(start.elapsed());
                if !wait.is_zero() {
                    let guard = worker_stop.0.lock().unwrap();
                    if !*guard {
                        let _ = worker_stop.1.wait_timeout(guard, wait).unwrap();
                    }
                }
            }
            writeln!(manifest, "{}", json!({"time": now_secs()?, "end": true}))?;
            manifest.flush()?;
            Ok(())
        });

        Ok(Self {
            output: output.to_path_buf(),
            stop,
            worker: Some(worker),
        })
    }

    pub fn finish(mut self) -> Result<()> {
        self.signal_stop();
        if let Some(worker) = self.worker.take() {
            worker
                .join()
                .map_err(|_| anyhow!("screen recorder panicked"))??;
        }
        encode_video(&self.output)
    }

    fn signal_stop(&self) {
        let mut done = self.stop.0.lock().unwrap();
        *done = true;
        self.stop.1.notify_all();
    }
}

impl Drop for ScreenRecorder {
    fn drop(&mut self) {
        self.signal_stop();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
