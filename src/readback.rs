//! Optional local speech for labels only. App text is never read aloud.
use std::{
    process::Stdio,
    time::{Duration, Instant},
};

use anyhow::{Result, ensure};
use tokio::{io::AsyncWriteExt, sync::broadcast, task::JoinHandle, time::timeout};

use crate::process::command;

async fn pipe(program: &str, args: &[&str], input: &[u8]) -> Result<Vec<u8>> {
    let mut proc = command(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let mut stdin = proc.stdin.take().unwrap();
    let (output, ()) = tokio::try_join!(proc.wait_with_output(), async move {
        stdin.write_all(input).await?;
        stdin.shutdown().await
    })?;
    ensure!(
        output.status.success(),
        "{program} exited with {}",
        output.status
    );
    Ok(output.stdout)
}

#[cfg(not(windows))]
async fn speak(text: &str, speaker_device: Option<&str>) -> Result<()> {
    let wav = pipe("espeak-ng", &["--stdin", "--stdout"], text.as_bytes()).await?;
    let reader = hound::WavReader::new(std::io::Cursor::new(&wav))?;
    let spec = reader.spec();
    ensure!(
        spec.channels == 1 && spec.bits_per_sample == 16,
        "Unexpected speech audio format"
    );
    let offset = reader.into_inner().position() as usize;
    let rate_arg = format!("--rate={}", spec.sample_rate);
    let resolved = crate::audio_devices::resolve_linux_output_device(speaker_device);
    if let crate::audio_devices::ResolvedDevice::FallbackToDefault { requested } = &resolved {
        eprintln!(
            "[LOCAL SPEECH] Saved speaker \"{requested}\" unavailable; falling back to system default"
        );
    }
    let device_arg = resolved.device_arg().map(|dev| format!("--device={dev}"));
    let mut args = vec![
        "--playback",
        "--raw",
        "--format=s16le",
        "--channels=1",
        rate_arg.as_str(),
        "--latency-msec=75",
        "--client-name=freefall-readback",
    ];
    if let Some(dev) = device_arg.as_deref() {
        args.push(dev);
    }
    pipe("pacat", &args, &wav[offset..]).await?;
    Ok(())
}

#[cfg(windows)]
async fn speak(text: &str, _speaker_device: Option<&str>) -> Result<()> {
    // Use Windows' built-in SAPI speech synthesizer via PowerShell, passing
    // the label text over stdin so shell escaping is never needed.
    let shell = crate::options::executable("powershell")
        .or_else(|| crate::options::executable("pwsh"))
        .ok_or_else(|| anyhow::anyhow!("PowerShell required for local speech on Windows"))?;
    let script = concat!(
        "Add-Type -AssemblyName System.Speech; ",
        "$s = New-Object System.Speech.Synthesis.SpeechSynthesizer; ",
        "$t = [Console]::In.ReadToEnd(); ",
        "if ($t) { $s.Speak($t) }"
    );
    let shell_str = shell.to_string_lossy();
    pipe(
        &shell_str,
        &["-NoProfile", "-NonInteractive", "-Command", script],
        text.as_bytes(),
    )
    .await?;
    Ok(())
}

#[derive(Default)]
struct Labels(Option<(String, Instant)>);

impl Labels {
    fn accept(&mut self, text: &str, now: Instant) -> bool {
        let normalized = text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        if normalized.is_empty() {
            return false;
        }
        let redraw = self.0.as_ref().is_some_and(|(last, t)| {
            last == &normalized && now.duration_since(*t) < Duration::from_secs(4)
        });
        self.0 = Some((normalized, now));
        !redraw
    }
}

pub struct Readback {
    labels: Labels,
    queue: broadcast::Sender<String>,
    job: JoinHandle<()>,
}

impl Readback {
    pub fn start(speaker_device: Option<String>) -> Self {
        let (queue, mut rx) = broadcast::channel::<String>(4);
        let job = tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(text) => {
                        println!("[LOCAL SPEECH] Reading ink label");
                        match timeout(
                            Duration::from_secs(120),
                            speak(&text, speaker_device.as_deref()),
                        )
                        .await
                        {
                            Ok(Ok(())) => {}
                            Ok(Err(e)) => eprintln!("[LOCAL SPEECH] {e:#}"),
                            Err(_) => eprintln!("[LOCAL SPEECH] Playback timeout"),
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        });
        Self {
            labels: Labels::default(),
            queue,
            job,
        }
    }

    pub fn add(&mut self, text: &str) {
        if self.labels.accept(text, Instant::now()) {
            let _ = self.queue.send(text.chars().take(1000).collect());
        }
    }
}

impl Drop for Readback {
    fn drop(&mut self) {
        self.job.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn redraws_extend_the_deduplication_window() {
        let mut labels = Labels::default();
        let start = Instant::now();
        let accepted: Vec<_> = [
            (0, "Farewell"),
            (1, "  farewell "),
            (3, "FAREWELL"),
            (8, "Farewell"),
            (9, "Done"),
        ]
        .into_iter()
        .filter(|(t, s)| labels.accept(s, start + Duration::from_secs(*t)))
        .map(|(_, s)| s)
        .collect();
        assert_eq!(accepted, ["Farewell", "Farewell", "Done"]);
    }
}
