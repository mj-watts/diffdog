use anyhow::{Context, Result, bail};
use std::io::{self, Read};
use std::process::{Command, Stdio};

pub fn run(command: &mut Command, limit: usize) -> Result<Vec<u8>> {
    run_with_status(command, limit, None)
}

pub fn run_diff(command: &mut Command, limit: usize) -> Result<Vec<u8>> {
    run_with_status(command, limit, Some(1))
}

fn run_with_status(command: &mut Command, limit: usize, accepted: Option<i32>) -> Result<Vec<u8>> {
    let program = command.get_program().to_string_lossy().into_owned();
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("Could not start {program}"))?;
    let mut stderr = child.stderr.take().unwrap();
    let errors = std::thread::spawn(move || {
        let mut first = Vec::new();
        let _ = (&mut stderr).take(8192).read_to_end(&mut first);
        let _ = io::copy(&mut stderr, &mut io::sink());
        first
    });
    let mut stdout = Vec::new();
    let read = child
        .stdout
        .take()
        .unwrap()
        .take(limit as u64 + 1)
        .read_to_end(&mut stdout);
    let too_large = stdout.len() > limit;
    if too_large || read.is_err() {
        let _ = child.kill();
    }
    let status = child.wait();
    let stderr = errors.join().unwrap_or_default();
    read.with_context(|| format!("Could not read output from {program}"))?;
    if too_large {
        bail!("Output exceeded the viewer limit ({limit} bytes)");
    }
    let status = status?;
    if !status.success() && !status.code().is_some_and(|code| Some(code) == accepted) {
        let message = String::from_utf8_lossy(&stderr);
        bail!("{program} failed ({status}): {}", message.trim());
    }
    Ok(stdout)
}
