use std::io::{Error, ErrorKind, Read};
use std::process::{Command, Stdio};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::time::{Duration, Instant};

/// Standard output of a command that must succeed within `limit`, or it is killed.
pub fn output_within(mut command: Command, limit: Duration) -> std::io::Result<Vec<u8>> {
    let start = Instant::now();
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let cleanup = |child: &mut std::process::Child| {
        let _ = child.kill();
        let _ = child.wait();
    };
    let stdout = child.stdout.take().ok_or_else(|| {
        cleanup(&mut child);
        Error::other("no standard output")
    })?;
    // Read on the side: a child that fills the pipe would otherwise never exit.
    let out = read_within(stdout, start, limit).inspect_err(|_| cleanup(&mut child))?;
    let status = loop {
        if let Some(status) = child.try_wait().inspect_err(|_| cleanup(&mut child))? {
            break status;
        }
        let remaining = remaining(start, limit).inspect_err(|_| cleanup(&mut child))?;
        std::thread::sleep(Duration::from_millis(50).min(remaining));
    };

    if status.success() {
        Ok(out)
    } else {
        Err(Error::other(format!("exited with {status}")))
    }
}

fn remaining(start: Instant, limit: Duration) -> std::io::Result<Duration> {
    limit
        .checked_sub(start.elapsed())
        .filter(|time| !time.is_zero())
        .ok_or_else(|| {
            Error::new(
                ErrorKind::TimedOut,
                format!("gave up after {} s", limit.as_secs()),
            )
        })
}

fn read_within(
    mut stdout: impl Read + Send + 'static,
    start: Instant,
    limit: Duration,
) -> std::io::Result<Vec<u8>> {
    let (send, receive) = sync_channel(2);
    let reader = std::thread::Builder::new().spawn(move || -> std::io::Result<()> {
        let mut chunk = [0; 8192];
        loop {
            match stdout.read(&mut chunk) {
                Ok(0) => return Ok(()),
                Ok(n) => {
                    if send.send(chunk[..n].to_vec()).is_err() {
                        return Ok(());
                    }
                }
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
        }
    })?;
    let mut out = Vec::new();
    loop {
        match receive.recv_timeout(remaining(start, limit)?) {
            Ok(bytes) => out.extend_from_slice(&bytes),
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => {
                reader
                    .join()
                    .map_err(|_| Error::other("the reader thread panicked"))??;
                return Ok(out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    #[test]
    fn inherited_stdout_cannot_hold_up_completion() -> std::io::Result<()> {
        let (reader, mut inherited) = std::io::pipe()?;
        inherited.write_all(b"parent")?;
        let err = read_within(reader, Instant::now(), Duration::from_millis(100)).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::TimedOut);
        assert!(inherited.write_all(&[0; 256 * 1024]).is_err());
        Ok(())
    }

    #[test]
    fn a_full_pipe_preserves_all_the_output() -> std::io::Result<()> {
        let bytes = vec![42; 256 * 1024];
        let out = read_within(
            std::io::Cursor::new(bytes.clone()),
            Instant::now(),
            Duration::MAX,
        )?;
        assert_eq!(out, bytes);
        Ok(())
    }
}
