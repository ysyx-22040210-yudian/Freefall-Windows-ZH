//! An isolated PulseAudio server with separate virtual microphone and speaker sinks.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{Cursor, Read, Seek, SeekFrom, Write},
    os::unix::fs::FileTypeExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, anyhow, bail, ensure};
use hound::{SampleFormat, WavReader, WavSpec, WavWriter};
use rustix::process::{Pid, Signal, kill_process};
use tempfile::TempDir;

pub fn output_with_timeout(
    cmd: &mut Command,
    limit: Duration,
    stdin_data: Option<&[u8]>,
) -> Result<Vec<u8>> {
    if stdin_data.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }
    cmd.stdout(Stdio::piped());
    let mut child = cmd.spawn().context("spawning subprocess")?;
    if let Some(data) = stdin_data {
        let mut stdin = child.stdin.take().context("missing child stdin")?;
        let owned = data.to_vec();
        thread::spawn(move || {
            let _ = stdin.write_all(&owned);
        });
    }
    let mut stdout = child.stdout.take().context("missing child stdout")?;
    let reader = thread::spawn(move || {
        let mut buf = Vec::new();
        stdout.read_to_end(&mut buf).map(|_| buf)
    });
    let deadline = Instant::now() + limit;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Command timed out after {:.1}s", limit.as_secs_f64());
        }
        thread::sleep(Duration::from_millis(10));
    };
    let bytes = reader
        .join()
        .map_err(|_| anyhow!("stdout reader panicked"))??;
    ensure!(status.success(), "Command exited with {status}");
    Ok(bytes)
}

pub fn run_status_timeout(cmd: &mut Command, limit: Duration) -> Result<()> {
    let mut child = cmd.spawn().context("spawning subprocess")?;
    let deadline = Instant::now() + limit;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Command timed out after {:.1}s", limit.as_secs_f64());
        }
        thread::sleep(Duration::from_millis(20));
    };
    ensure!(status.success(), "Command exited with {status}");
    Ok(())
}

pub fn stop(child: &mut Child) {
    if child.try_wait().ok().flatten().is_some() {
        return;
    }
    if let Some(pid) = Pid::from_raw(child.id() as i32) {
        let _ = kill_process(pid, Signal::TERM);
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if child.try_wait().ok().flatten().is_some() {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn wait_for(mut predicate: impl FnMut() -> Result<bool>, timeout: Duration) -> Result<()> {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if predicate().unwrap_or(false) {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(50));
    }
    bail!("Virtual audio device did not become ready")
}

pub struct VirtualAudio {
    _root: TempDir,
    env: Vec<(String, String)>,
    output: PathBuf,
    record_mic: bool,
    clips: Vec<(String, Child, File)>,
    server: Option<Child>,
}

impl VirtualAudio {
    pub fn start(output: &Path, record_mic: bool) -> Result<Self> {
        let root = tempfile::Builder::new().prefix("sound-").tempdir()?;
        let root_str = root.path().to_string_lossy().into_owned();
        let socket = root.path().join("pulse");
        let pulse_server = format!("unix:{}", socket.display());
        let env = vec![
            ("PULSE_RUNTIME_PATH".into(), root_str.clone()),
            ("PULSE_STATE_PATH".into(), root_str.clone()),
            ("PULSE_SERVER".into(), pulse_server),
            ("PULSE_SOURCE".into(), "instruction.monitor".into()),
            ("PULSE_SINK".into(), "readback".into()),
            ("PULSE_COOKIE".into(), format!("{root_str}/cookie")),
        ];

        let log = File::create(output.join("pulse.log"))?;
        let log_err = log.try_clone()?;
        let mut cmd = Command::new("pulseaudio");
        cmd.args([
            "--daemonize=no",
            "--exit-idle-time=-1",
            "--use-pid-file=no",
            "-n",
            &format!(
                "--load=module-native-protocol-unix socket={}",
                socket.display()
            ),
            "--load=module-null-sink sink_name=instruction rate=48000",
            "--load=module-null-sink sink_name=readback rate=48000",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err));
        for (k, v) in &env {
            cmd.env(k, v);
        }
        let server = cmd.spawn().context("starting pulseaudio")?;

        let mut audio = Self {
            _root: root,
            env,
            output: output.to_path_buf(),
            record_mic,
            clips: Vec::new(),
            server: Some(server),
        };

        wait_for(
            || {
                let is_sock = fs::metadata(&socket).is_ok_and(|m| m.file_type().is_socket());
                Ok(is_sock && !audio.pulse(&["info"])?.is_empty())
            },
            Duration::from_secs(5),
        )?;

        let sources: BTreeSet<String> = audio
            .pulse(&["list", "short", "sources"])?
            .lines()
            .filter_map(|line| line.split_whitespace().nth(1).map(str::to_owned))
            .collect();
        let expected: BTreeSet<String> = ["instruction.monitor", "readback.monitor"]
            .into_iter()
            .map(str::to_owned)
            .collect();
        ensure!(
            sources == expected,
            "Refusing to record outside the isolated audio server"
        );

        let devices: &[&str] = if record_mic {
            &["readback", "instruction"]
        } else {
            &["readback"]
        };
        for &device in devices {
            let raw = tempfile::tempfile()?;
            let stdout = raw.try_clone()?;
            let mut rec = Command::new("pacat");
            rec.args([
                "--record",
                &format!("--device={device}.monitor"),
                "--rate=48000",
                "--channels=1",
                "--format=s16le",
                "--raw",
                "--latency-msec=50",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::from(stdout));
            audio.apply_env(&mut rec);
            let child = rec
                .spawn()
                .with_context(|| format!("starting pacat for {device}"))?;
            audio.clips.push((device.to_owned(), child, raw));
        }

        wait_for(
            || {
                Ok(audio
                    .pulse(&["list", "short", "source-outputs"])?
                    .lines()
                    .count()
                    == devices.len())
            },
            Duration::from_secs(5),
        )?;
        // Null sinks can register before the first audio block reaches a monitor.
        wait_for(
            || {
                Ok(audio
                    .clips
                    .iter()
                    .all(|(_, _, raw)| raw.metadata().is_ok_and(|m| m.len() >= 9600)))
            },
            Duration::from_secs(5),
        )?;

        Ok(audio)
    }

    pub fn apply_env(&self, cmd: &mut Command) {
        for (k, v) in &self.env {
            cmd.env(k, v);
        }
    }

    #[allow(dead_code)]
    pub fn pulse_server(&self) -> &str {
        self.env
            .iter()
            .find(|(k, _)| k == "PULSE_SERVER")
            .map(|(_, v)| v.as_str())
            .unwrap_or_default()
    }

    fn pulse(&self, args: &[&str]) -> Result<String> {
        let mut cmd = Command::new("pactl");
        cmd.args(args).stderr(Stdio::null());
        self.apply_env(&mut cmd);
        let bytes = output_with_timeout(&mut cmd, Duration::from_secs(3), None)?;
        Ok(String::from_utf8(bytes)?)
    }

    #[allow(dead_code)]
    pub fn inject(&self, instruction: &str, monitors: usize) -> Result<Child> {
        wait_for(
            || {
                Ok(self
                    .pulse(&["list", "short", "source-outputs"])?
                    .lines()
                    .count()
                    > monitors)
            },
            Duration::from_secs(12),
        )?;
        let mut espeak = Command::new("espeak-ng");
        espeak.args(["-v", "en-us", "-s", "155", "--stdout", "--stdin"]);
        let wav = output_with_timeout(
            &mut espeak,
            Duration::from_secs(5),
            Some(instruction.as_bytes()),
        )?;

        // Start the recording before playback. The monitor source is silent until the sink is active.
        let mut reader = WavReader::new(Cursor::new(wav))?;
        let sample_rate = reader.spec().sample_rate;
        let mut audio = tempfile::tempfile()?;
        audio.write_all(&vec![0u8; sample_rate as usize])?;
        for sample in reader.samples::<i16>() {
            audio.write_all(&sample?.to_le_bytes())?;
        }
        audio.seek(SeekFrom::Start(0))?;

        let mut pacat = Command::new("pacat");
        pacat
            .args([
                "--playback",
                "--device=instruction",
                &format!("--rate={sample_rate}"),
                "--raw",
                "--channels=1",
                "--format=s16le",
                "--latency-msec=70",
            ])
            .stdin(Stdio::from(audio));
        self.apply_env(&mut pacat);
        pacat.spawn().context("starting pacat playback")
    }

    pub fn finish(mut self) -> Result<()> {
        let mut timing = BTreeMap::new();
        let clips = std::mem::take(&mut self.clips);
        for (device, mut recorder, mut raw) in clips {
            let end = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs_f64();
            stop(&mut recorder);
            raw.seek(SeekFrom::Start(0))?;
            let mut buf = Vec::new();
            raw.read_to_end(&mut buf)?;
            let samples: Vec<i16> = buf
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&c| i16::from_le_bytes(c))
                .collect();
            timing.insert(device.clone(), end - samples.len() as f64 / 48000.0);

            let spec = WavSpec {
                channels: 1,
                sample_rate: 48000,
                bits_per_sample: 16,
                sample_format: SampleFormat::Int,
            };
            let mut writer = WavWriter::create(self.output.join(format!("{device}.wav")), spec)?;
            for &sample in &samples {
                writer.write_sample(sample)?;
            }
            writer.finalize()?;

            let audible = samples.iter().filter(|&&s| s.unsigned_abs() > 300).count();
            if self.record_mic && device == "readback" {
                ensure!(audible == 0, "Unexpected playback in overlay-only test");
            } else {
                ensure!(
                    audible >= 1000,
                    "Missing {device} audio ({audible} active samples)"
                );
            }
            println!("Isolated {device} verified ({audible} active samples)");
        }
        fs::write(
            self.output.join("audio-start.json"),
            serde_json::to_string(&timing)?,
        )?;
        if let Some(mut server) = self.server.take() {
            stop(&mut server);
        }
        Ok(())
    }
}

impl Drop for VirtualAudio {
    fn drop(&mut self) {
        for (_, mut recorder, _) in std::mem::take(&mut self.clips) {
            stop(&mut recorder);
        }
        if let Some(mut server) = self.server.take() {
            stop(&mut server);
        }
    }
}

#[allow(dead_code)]
pub fn test_speaker() -> Result<()> {
    let tmp = tempfile::Builder::new()
        .prefix("freefall-playback-")
        .tempdir()?;
    let output = tmp.path();
    let audio = VirtualAudio::start(output, false)?;
    let mut cmd = Command::new("cargo");
    cmd.args([
        "test",
        "--locked",
        "--bin",
        "freefall-rtc",
        "opus_over_local_webrtc_reaches_the_wav_sink",
        "--",
        "--nocapture",
    ]);
    audio.apply_env(&mut cmd);
    cmd.env("FREEFALL_TEST_SPEAKER", audio.pulse_server());
    run_status_timeout(&mut cmd, Duration::from_secs(120))?;
    thread::sleep(Duration::from_millis(250));
    audio.finish()?;

    let mut reader = WavReader::open(output.join("readback.wav"))?;
    let samples: Vec<i16> = reader.samples::<i16>().collect::<Result<_, _>>()?;
    let active: Vec<usize> = samples
        .iter()
        .enumerate()
        .filter_map(|(i, &s)| (s.unsigned_abs() > 1000).then_some(i))
        .collect();
    let (&first, &last) = active
        .first()
        .zip(active.last())
        .context("Less than 200 ms of audible output")?;
    ensure!(last - first >= 9600, "Less than 200 ms of audible output");
    let tone = &samples[first..last];
    let crossings = tone
        .windows(2)
        .filter(|pair| pair[0] < 0 && pair[1] >= 0)
        .count();
    let frequency = crossings as f64 * 48000.0 / tone.len() as f64;
    ensure!(
        (410.0..470.0).contains(&frequency),
        "Expected a 440 Hz tone, heard {frequency:.1} Hz"
    );
    println!("Received Opus through WebRTC and measured {frequency:.1} Hz at the virtual speaker");
    Ok(())
}
