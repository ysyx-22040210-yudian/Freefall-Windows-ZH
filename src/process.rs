//! Subprocesses with explicit shutdown policies.
use std::{env, ffi::OsStr, path::PathBuf, process::Stdio, time::Duration};

use anyhow::{Context, Result, ensure};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::timeout,
};

use crate::options::executable;

pub fn sibling(name: &str) -> Result<PathBuf> {
    let exe = env::current_exe()?;
    let file_name = format!("{name}{}", env::consts::EXE_SUFFIX);
    let path = exe.with_file_name(&file_name);
    if path.is_file() {
        return Ok(path);
    }
    executable(name)
        .with_context(|| format!("Missing {file_name}. Build with cargo build --release --bins"))
}

#[cfg(windows)]
fn console_flags() -> u32 {
    use windows_sys::Win32::System::{Console::GetConsoleWindow, Threading::CREATE_NO_WINDOW};

    // A detached desktop bar must not create a console for every helper.
    if unsafe { GetConsoleWindow() }.is_null() {
        CREATE_NO_WINDOW
    } else {
        0
    }
}

pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(program);
    cmd.stdin(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(console_flags());
    cmd
}

pub fn isolate_process_group(cmd: &mut Command) -> &mut Command {
    #[cfg(unix)]
    {
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        // CREATE_NEW_PROCESS_GROUP so Ctrl+C in the parent console does not
        // tear down workers before graceful cleanup runs.
        use windows_sys::Win32::System::Threading::CREATE_NEW_PROCESS_GROUP;
        cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | console_flags());
    }
    cmd
}

pub async fn terminate_gracefully(child: &mut Child, grace: Duration) {
    #[cfg(unix)]
    {
        use rustix::process::{Pid, Signal, kill_process};
        if let Some(pid) = child.id().and_then(|id| Pid::from_raw(id as i32)) {
            let _ = kill_process(pid, Signal::TERM);
            if timeout(grace, child.wait()).await.is_err() {
                let _ = child.kill().await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = grace;
        let _ = child.kill().await;
        let _ = child.wait().await;
    }
}

pub async fn output(cmd: &mut Command, limit: Duration) -> Result<Vec<u8>> {
    let name = cmd.as_std().get_program().to_string_lossy().into_owned();
    let result = timeout(limit, cmd.output())
        .await
        .with_context(|| format!("{name} timed out"))?
        .with_context(|| format!("Starting {name}"))?;
    ensure!(
        result.status.success(),
        "{name} exited with {}",
        result.status
    );
    Ok(result.stdout)
}

pub async fn run(program: &str, args: &[&str]) -> Result<String> {
    let bytes = output(command(program).args(args), Duration::from_secs(3)).await?;
    Ok(String::from_utf8(bytes)?.trim().to_owned())
}

pub struct Worker {
    pub child: Child,
    pub writer: Option<ChildStdin>,
    pub reader: Lines<BufReader<ChildStdout>>,
}

impl Worker {
    pub fn start<'a>(name: &str, args: impl IntoIterator<Item = &'a str>) -> Result<Self> {
        Self::spawn(name, args, true)
    }

    pub fn start_graceful<'a>(name: &str, args: impl IntoIterator<Item = &'a str>) -> Result<Self> {
        Self::spawn(name, args, false)
    }

    fn spawn<'a>(
        name: &str,
        args: impl IntoIterator<Item = &'a str>,
        kill_on_drop: bool,
    ) -> Result<Self> {
        let mut cmd = command(sibling(name)?);
        cmd.args(args)
            .kill_on_drop(kill_on_drop)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        isolate_process_group(&mut cmd);
        let mut child = cmd.spawn().with_context(|| format!("Starting {name}"))?;
        let writer = child.stdin.take();
        let reader = BufReader::new(child.stdout.take().context("Missing worker output")?).lines();
        Ok(Self {
            child,
            writer,
            reader,
        })
    }

    pub fn stdin(&mut self) -> Result<&mut ChildStdin> {
        self.writer.as_mut().context("Worker stdin closed")
    }

    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub async fn expect(&mut self, expected: &str) -> Result<()> {
        let line = timeout(Duration::from_secs(2), self.reader.next_line())
            .await
            .context("Wayland input timed out")??;
        ensure!(
            line.as_deref() == Some(expected),
            "Wayland input worker closed"
        );
        Ok(())
    }

    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub async fn input(&mut self, event: serde_json::Value) -> Result<()> {
        timeout(
            Duration::from_secs(2),
            self.stdin()?.write_all(format!("{event}\n").as_bytes()),
        )
        .await??;
        self.expect("ok").await
    }
}
