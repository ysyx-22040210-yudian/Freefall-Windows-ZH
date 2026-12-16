//! Decode real loopback Opus packets and measure the tone on a private virtual speaker.
#[cfg(target_os = "linux")]
#[path = "headless/voice.rs"]
mod voice;

#[cfg(target_os = "linux")]
fn main() -> anyhow::Result<()> {
    voice::test_speaker()
}

#[cfg(not(target_os = "linux"))]
fn main() -> anyhow::Result<()> {
    anyhow::bail!("The private PulseAudio voice harness is only supported on Linux");
}
