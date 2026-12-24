//! Every process Cogit started and has not reaped yet, so that exiting can stop them (R-170).

use crate::network::NetworkStop;
use std::io::{Read, Write as _};
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

static RUNNING: Mutex<Vec<Target>> = Mutex::new(Vec::new());
static STOPPING: AtomicBool = AtomicBool::new(false);
/// Processes started since launch: each costs 5-30 ms on Windows, so it is counted.
static SPAWNED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// How many processes Cogit has started so far.
#[must_use]
pub fn spawned() -> u64 {
    SPAWNED.load(Ordering::Relaxed)
}

#[derive(Debug, Clone)]
pub(crate) struct Target(Arc<Mutex<Option<Live>>>);

#[derive(Debug)]
struct Live {
    child: Child,
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
    #[cfg(unix)]
    deadline: Option<Instant>,
    #[cfg(target_os = "linux")]
    pidfd: Option<std::os::fd::OwnedFd>,
}

impl Live {
    fn signal(&mut self, force: bool, _defer: impl FnOnce(std::thread::JoinHandle<()>)) {
        let pid = self.child.id();
        #[cfg(windows)]
        {
            let _ = force;
            if self
                .job
                .as_ref()
                .is_some_and(|job| job::terminate(job, pid))
            {
                return;
            }
            match stop_tree(&self.child) {
                Ok(worker) => return _defer(worker),
                Err(err) => tracing::error!(pid, error=?err, "cannot terminate the process tree"),
            }
        }
        #[cfg(unix)]
        {
            use rustix::process::{Pid, Signal, kill_process_group};
            if !force {
                if self.deadline.is_some() {
                    return;
                }
                self.deadline = Some(Instant::now() + Duration::from_secs(1));
            } else {
                self.deadline = None;
            }
            let signal = if force { Signal::KILL } else { Signal::TERM };
            if let Some(group) = i32::try_from(pid)
                .ok()
                .filter(|n| *n > 1)
                .and_then(Pid::from_raw)
            {
                match kill_process_group(group, signal) {
                    Ok(()) => return,
                    Err(err) => {
                        tracing::error!(pid,error=?err,"cannot terminate the process group")
                    }
                }
                #[cfg(target_os = "linux")]
                if let Some(fd) = &self.pidfd {
                    match rustix::process::pidfd_send_signal(fd, signal) {
                        Ok(()) => return,
                        Err(err) => {
                            tracing::error!(pid,error=?err,"cannot signal the process handle")
                        }
                    }
                }
                if !force {
                    if let Err(err) = rustix::process::kill_process(group, signal) {
                        tracing::error!(pid,error=?err,"cannot terminate the process");
                    }
                    return;
                }
            }
        }
        if let Err(err) = self.child.kill() {
            tracing::error!(pid,error=?err,"cannot kill the child process");
        }
    }
}

impl Target {
    pub(crate) fn stop(&self, force: bool) -> bool {
        self.stop_with(force, drop)
    }

    fn stop_with(&self, force: bool, defer: impl FnOnce(std::thread::JoinHandle<()>)) -> bool {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(live) = state.as_mut() else {
            return false;
        };
        live.signal(force, defer);
        true
    }
}

#[derive(Debug)]
pub(crate) struct OwnedChild {
    pub(crate) target: Target,
    pub(crate) stdin: Option<std::process::ChildStdin>,
    stdout: Option<std::process::ChildStdout>,
    stderr: Option<std::process::ChildStderr>,
}

impl Target {
    fn disarm(&self, state: &mut Option<Live>) {
        state.take();
        RUNNING
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|t| !Arc::ptr_eq(&t.0, &self.0));
    }

    fn poll(&self) -> std::io::Result<Option<ExitStatus>> {
        #[cfg(test)]
        if FAIL_POLL.get() > 0 {
            FAIL_POLL.set(FAIL_POLL.get() - 1);
            return Err(std::io::Error::other("delayed exit"));
        }
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let live = state
            .as_mut()
            .ok_or_else(|| std::io::Error::other("process already reaped"))?;
        let status = live.child.try_wait()?;
        if status.is_some() {
            #[cfg(test)]
            ON_REAP.with(|hook| {
                if let Some(callback) = hook.take() {
                    callback();
                }
            });
            self.disarm(&mut state);
        } else {
            #[cfg(unix)]
            if live.deadline.is_some_and(|at| Instant::now() >= at) {
                live.signal(true, drop);
            }
        }
        Ok(status)
    }

    fn reap(&self) {
        let mut backoff = POLL;
        loop {
            match self.poll() {
                Ok(Some(_)) => return,
                Ok(None) => std::thread::sleep(POLL),
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(err) => {
                    tracing::error!(error=?err,"cannot poll child during cleanup");
                    std::thread::sleep(backoff);
                    backoff = (backoff * 2).min(Duration::from_secs(1));
                }
            }
        }
    }
}

impl Drop for OwnedChild {
    fn drop(&mut self) {
        if !self.target.stop(true) {
            return;
        }
        let start = Instant::now();
        loop {
            match self.target.poll() {
                Ok(Some(_)) => return,
                Ok(None) if start.elapsed() < AFTER_EXIT => {
                    std::thread::sleep(Duration::from_millis(10))
                }
                other => {
                    tracing::error!(?other, "child cleanup did not complete");
                    let target = self.target.clone();
                    if let Err(err) = worker("child cleanup", move || target.reap()) {
                        tracing::error!(error=?err,"cannot defer child cleanup");
                        self.target.reap();
                    }
                    return;
                }
            }
        }
    }
}

static ADMISSION: std::sync::RwLock<()> = std::sync::RwLock::new(());

#[cfg(all(test, windows))]
thread_local! {
    static BENCH_UNSUSPENDED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(windows)]
#[test]
#[ignore]
#[expect(clippy::print_stdout)]
fn git_version_spawn_cost() {
    let fixture = test_fixtures::linear(1).unwrap();
    let repo = crate::RepoHandle::open(fixture.path()).unwrap();
    let run = || {
        let output = repo.run_git(&["--version"]).unwrap();
        assert!(output.stdout.starts_with("git version "));
    };
    for _ in 0..10 {
        run();
    }
    let mut samples = [Vec::new(), Vec::new()];
    for round in 0..7 {
        for mode in [round % 2, 1 - round % 2] {
            BENCH_UNSUSPENDED.set(mode == 0);
            let start = Instant::now();
            for _ in 0..200 {
                run();
            }
            let ms = start.elapsed().as_secs_f64() * 1000.0 / 200.0;
            BENCH_UNSUSPENDED.set(false);
            samples[mode].push(ms);
            println!("round {round} suspended={} {ms:.4} ms/spawn", mode == 1);
        }
    }
    for series in &mut samples {
        series.sort_by(f64::total_cmp);
    }
    println!(
        "median ms/spawn: baseline {:.4}, suspended {:.4}",
        samples[0][3], samples[1][3]
    );
}

/// `Command::spawn`, remembered; refused once exiting has begun.
pub(crate) fn spawn(command: &mut Command) -> std::io::Result<OwnedChild> {
    let permit = ADMISSION.read().unwrap_or_else(PoisonError::into_inner);
    if STOPPING.load(Ordering::SeqCst) {
        return Err(exiting());
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    #[cfg(all(windows, test))]
    let suspend = !BENCH_UNSUSPENDED.get();
    #[cfg(all(windows, not(test)))]
    let suspend = true;
    #[cfg(windows)]
    if suspend {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(
            crate::runner::CREATE_NO_WINDOW | windows::Win32::System::Threading::CREATE_SUSPENDED.0,
        );
    }
    let spawned = command.spawn();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(crate::runner::CREATE_NO_WINDOW);
    }
    let mut child = spawned?;
    #[cfg(any(test, feature = "test-probes"))]
    if let Some((args, stderr)) = PIPE_COMMAND.get()
        && own_args(command)
            .take(args.len())
            .eq(args.iter().map(std::ffi::OsStr::new))
    {
        PIPE_COMMAND.set(None);
        FAIL_PIPE.set(Some(stderr));
    }
    SPAWNED.fetch_add(1, Ordering::Relaxed);
    let stdin = child.stdin.take();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let live = Live {
        #[cfg(windows)]
        job: job::enclose(&child),
        #[cfg(unix)]
        deadline: None,
        #[cfg(target_os = "linux")]
        pidfd: rustix::process::Pid::from_raw(child.id() as i32).and_then(|pid| {
            rustix::process::pidfd_open(pid, rustix::process::PidfdFlags::empty())
                .map_err(|err| tracing::debug!(error=?err,"no pidfd available"))
                .ok()
        }),
        child,
    };
    let target = Target(Arc::new(Mutex::new(Some(live))));
    let owner = OwnedChild {
        target: target.clone(),
        stdin,
        stdout,
        stderr,
    };
    #[cfg(test)]
    AFTER_CREATE.with(|hook| {
        if let Some(callback) = hook.take() {
            callback();
        }
    });
    RUNNING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(target.clone());
    #[cfg(windows)]
    let resumed = if suspend {
        job::resume(&target)
    } else {
        Ok(())
    };
    drop(permit);
    #[cfg(windows)]
    resumed?;
    // What runs, for counting spawns per action in a debug log (doc/14-profiling.md).
    tracing::debug!(
        program = ?command.get_program(),
        args = %spawn_summary(command),
        "spawn"
    );
    Ok(owner)
}

/// The arguments without git's `-c key=value` options.
fn own_args(command: &Command) -> impl Iterator<Item = &std::ffi::OsStr> {
    let mut args = command.get_args();
    std::iter::from_fn(move || {
        loop {
            let arg = args.next()?;
            if arg != "-c" {
                return Some(arg);
            }
            args.next();
        }
    })
}

/// The first arguments that say what a command does; never a path list or a credential.
fn spawn_summary(command: &Command) -> String {
    let words: Vec<_> = own_args(command)
        .take(3)
        .map(std::ffi::OsStr::to_string_lossy)
        .collect();
    let args: Vec<_> = words.iter().map(AsRef::as_ref).collect();
    crate::runner::redacted_args(&args)
        .map(|arg| arg.chars().take(40).collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

/// How long a command's output is waited for once git has exited: what a process it
/// started still holds open is not part of the command (GR-04).
const AFTER_EXIT: Duration = Duration::from_secs(2);
const PIPE_CHUNKS: usize = 8;

/// How often a running command is checked for having exited while its pipes are quiet.
const POLL: Duration = Duration::from_millis(100);

pub(crate) fn output(command: &mut Command) -> std::io::Result<Output> {
    output_within(command, None, None)
}

/// `output` with `input` on stdin. Written from a thread of its own, left behind if a
/// process git started keeps the pipe: a child that fills its stdout before reading all
/// of stdin would otherwise wait on us forever.
pub(crate) fn output_fed(command: &mut Command, input: &[u8]) -> std::io::Result<Output> {
    output_within(command, Some(input), None)
}

/// `output`, `input` on stdin if any, that `stop` can end.
pub(crate) fn output_stoppable(
    command: &mut Command,
    input: Option<&[u8]>,
    stop: Option<&NetworkStop>,
) -> std::io::Result<Output> {
    output_within(command, input, stop)
}

fn output_within(
    command: &mut Command,
    input: Option<&[u8]>,
    stop: Option<&NetworkStop>,
) -> std::io::Result<Output> {
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = spawn(command)?;
    if let (Some(input), Some(mut pipe)) = (input, child.stdin.take()) {
        let input = input.to_vec();
        worker("stdin writer", move || {
            // A child that quit early says why in its exit code; the broken pipe adds nothing.
            let _ = pipe.write_all(&input);
        })?;
    }
    if let Some(stop) = stop {
        stop.hold(child.target.clone());
    }
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let status = collect(child, |is_stderr, chunk| {
        if is_stderr { &mut stderr } else { &mut stdout }.extend_from_slice(chunk);
    })?;
    status.output(stdout, stderr)
}

#[cfg(test)]
thread_local! {
    static FAIL_WORKER: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
    pub(crate) static LOSE_COMMIT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(crate) static LOSE_PREPARE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(any(test, feature = "test-probes"))]
thread_local! {
    static PIPE_COMMAND: std::cell::Cell<Option<(&'static [&'static str], bool)>> = const { std::cell::Cell::new(None) };
    pub(crate) static FAIL_PIPE: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
}

#[cfg(any(test, feature = "test-probes"))]
pub fn fail_pipe_for(args: &'static [&'static str], stderr: bool) {
    PIPE_COMMAND.set(Some((args, stderr)));
}

pub(crate) fn worker<T: Send + 'static>(
    name: &'static str,
    run: impl FnOnce() -> T + Send + 'static,
) -> std::io::Result<std::thread::JoinHandle<T>> {
    #[cfg(test)]
    if FAIL_WORKER.get() == Some(name) {
        FAIL_WORKER.set(None);
        return Err(std::io::Error::other(format!("Cannot start {name}")));
    }
    std::thread::Builder::new()
        .name(name.into())
        .spawn(run)
        .map_err(|err| std::io::Error::other(format!("Cannot start {name}: {err}")))
}

#[derive(Debug)]
pub(crate) struct Completion {
    pub status: ExitStatus,
    pub errors: String,
}

#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub(crate) struct Incomplete {
    pub output: Output,
    pub message: String,
}

impl Completion {
    pub(crate) fn output(self, stdout: Vec<u8>, stderr: Vec<u8>) -> std::io::Result<Output> {
        let output = Output {
            status: self.status,
            stdout,
            stderr,
        };
        if self.errors.is_empty() {
            return Ok(output);
        }
        Err(std::io::Error::other(Incomplete {
            output,
            message: self.errors,
        }))
    }
}

pub fn launch_detached(mut command: Command) -> std::io::Result<u32> {
    let (send, recv) = mpsc::channel();
    worker("desktop waiter", move || match command.spawn() {
        Ok(mut child) => {
            let _ = send.send(Ok(child.id()));
            if let Err(err) = child.wait() {
                tracing::warn!(error=?err,"cannot collect a desktop program");
            }
        }
        Err(err) => {
            let _ = send.send(Err(err));
        }
    })?;
    recv.recv().map_err(std::io::Error::other)?
}

type PipeMessage = (bool, std::io::Result<Vec<u8>>);

/// Waits for the process itself, hands `on_chunk` what it writes meanwhile, and gives what
/// is still being written after it exited `AFTER_EXIT`. The readers end on their own at EOF.
pub(crate) fn collect(
    child: OwnedChild,
    mut on_chunk: impl FnMut(bool, &[u8]),
) -> std::io::Result<Completion> {
    collect_interactive(child, |stderr, bytes, _| on_chunk(stderr, bytes))
}

pub(crate) fn collect_interactive(
    mut child: OwnedChild,
    mut on_chunk: impl FnMut(bool, &[u8], &mut Option<std::process::ChildStdin>),
) -> std::io::Result<Completion> {
    let (send, receive) = mpsc::sync_channel(PIPE_CHUNKS);
    let open = [child.stdout.is_some(), child.stderr.is_some()];
    if let Some(pipe) = child.stdout.take() {
        read_in_thread(pipe, false, send.clone())?;
    }
    if let Some(pipe) = child.stderr.take() {
        read_in_thread(pipe, true, send.clone())?;
    }
    drop(send);
    let mut premature = false;
    let mut result = drain(
        receive,
        open,
        || child.target.poll(),
        |stderr, bytes| {
            if bytes.is_empty() {
                if !stderr && child.stdin.take().is_some() {
                    premature = true;
                }
            } else {
                on_chunk(stderr, bytes, &mut child.stdin);
            }
        },
    )?;
    if premature && result.errors.is_empty() {
        result.errors.push_str(
            "\nIncomplete stdout: Git closed the pipe before acknowledging the transaction.",
        );
    }
    Ok(result)
}

pub(crate) fn drain(
    receive: mpsc::Receiver<PipeMessage>,
    mut open: [bool; 2],
    mut poll: impl FnMut() -> std::io::Result<Option<ExitStatus>>,
    mut on_chunk: impl FnMut(bool, &[u8]),
) -> std::io::Result<Completion> {
    let mut errors = String::new();
    let mut deliver = |(stderr, chunk): PipeMessage| match chunk {
        Ok(bytes) => {
            if bytes.is_empty() {
                open[usize::from(stderr)] = false;
            }
            on_chunk(stderr, &bytes);
        }
        Err(err) => {
            open[usize::from(stderr)] = false;
            let stream = if stderr { "stderr" } else { "stdout" };
            errors.push_str(&format!("\nIncomplete {stream}: {err}"));
            on_chunk(stderr, &[]);
        }
    };
    let mut status = None;
    let mut give_up = None;
    loop {
        match receive.recv_timeout(POLL) {
            Ok(msg) => deliver(msg),
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if status.is_none() {
            status = poll()?;
            give_up = status.map(|_| Instant::now() + AFTER_EXIT);
        }
        if give_up.is_some_and(|at| Instant::now() >= at) {
            for msg in receive.try_iter().take(PIPE_CHUNKS + 2) {
                deliver(msg);
            }
            break;
        }
    }
    for (stream, unfinished) in ["stdout", "stderr"].into_iter().zip(open) {
        if unfinished {
            errors.push_str(&format!(
                "\nIncomplete {stream}: the reader did not finish after the process exited."
            ));
            tracing::warn!(stream, "output reader did not finish after process exit");
        }
    }
    let mut pause = Duration::from_millis(1);
    loop {
        if let Some(status) = status {
            return Ok(Completion { status, errors });
        }
        status = poll()?;
        if status.is_none() {
            std::thread::sleep(pause);
            pause = (pause * 2).min(POLL);
        }
    }
}

pub(crate) fn read_in_thread(
    mut pipe: impl Read + Send + 'static,
    is_stderr: bool,
    send: mpsc::SyncSender<PipeMessage>,
) -> std::io::Result<()> {
    #[cfg(any(test, feature = "test-probes"))]
    let fail = FAIL_PIPE.get() == Some(is_stderr) && FAIL_PIPE.take().is_some();
    #[cfg(test)]
    let lose_commit = !is_stderr && LOSE_COMMIT.take();
    #[cfg(test)]
    let lose_prepare = !is_stderr && LOSE_PREPARE.take();
    worker(
        if is_stderr {
            "stderr reader"
        } else {
            "stdout reader"
        },
        move || {
            let mut chunk = [0_u8; 8192];
            loop {
                let msg = match pipe.read(&mut chunk) {
                    Ok(0) => {
                        #[cfg(any(test, feature = "test-probes"))]
                        if fail {
                            let _ =
                                send.send((is_stderr, Err(std::io::Error::other("broken pipe"))));
                            break;
                        }
                        let _ = send.send((is_stderr, Ok(Vec::new())));
                        break;
                    }
                    #[cfg(test)]
                    Ok(n) if lose_commit && chunk[..n].windows(6).any(|s| s == b"commit") => {
                        let _ = send.send((false, Err(std::io::Error::other("lost commit"))));
                        break;
                    }
                    #[cfg(test)]
                    Ok(n) if lose_prepare && chunk[..n].windows(7).any(|s| s == b"prepare") => {
                        let _ = send.send((false, Err(std::io::Error::other("lost prepare"))));
                        break;
                    }
                    Ok(n) => Ok(chunk[..n].to_vec()),
                    Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(err) => {
                        let _ = send.send((is_stderr, Err(err)));
                        break;
                    }
                };
                if send.send((is_stderr, msg)).is_err() {
                    break;
                }
            }
        },
    )?;
    Ok(())
}
#[test]
fn debug_summary_redacts_values_before_shortening_arguments() {
    let mut command = Command::new("git");
    command.args([
        "config",
        "http.extraHeader",
        "Authorization: Bearer synthetic",
    ]);
    assert_eq!(
        spawn_summary(&command),
        "config http.extraHeader <redacted>"
    );
    let mut command = Command::new("git");
    command.args([
        "-c",
        "a.b=c",
        "config",
        "http.https://host/project.proxy=v1.extraHeader",
        "Authorization: Bearer synthetic",
    ]);
    assert!(spawn_summary(&command).ends_with(" <redacted>"));
    let mut command = Command::new("git");
    command.args(["fetch", "https://synthetic-with-a-very-long-password@host"]);
    assert_eq!(spawn_summary(&command), "fetch https://<redacted>@host");
}

#[test]
fn stalled_drain_never_certifies_an_unfinished_stream() {
    let (tx, rx) = mpsc::sync_channel(PIPE_CHUNKS);
    read_in_thread(
        std::io::Cursor::new(vec![b'x'; 8192 * 32]),
        false,
        tx.clone(),
    )
    .unwrap();
    read_in_thread(std::io::empty(), true, tx).unwrap();
    let mut bytes = Vec::new();
    let mut callbacks = 0;
    let done = drain(
        rx,
        [true, true],
        || Ok(Some(ExitStatus::default())),
        |stderr, chunk| {
            callbacks += 1;
            if callbacks == 2 {
                std::thread::sleep(AFTER_EXIT + POLL);
            }
            if !stderr {
                bytes.extend_from_slice(chunk);
            }
        },
    )
    .unwrap();
    assert!(!bytes.is_empty() && bytes.len() < 8192 * 32);
    for usage in [
        crate::runner::OutputUse::Data,
        crate::runner::OutputUse::Status,
    ] {
        let result = crate::runner::process_record(
            std::path::Path::new("."),
            None,
            "git test",
            Instant::now(),
            usage,
            Completion {
                status: done.status,
                errors: done.errors.clone(),
            }
            .output(bytes.clone(), Vec::new()),
        );
        if usage == crate::runner::OutputUse::Data {
            assert!(result.is_err());
        } else {
            let record = result.unwrap();
            assert_eq!(record.severity, crate::Severity::Warning);
            assert_eq!(record.stdout.as_bytes(), bytes);
            assert!(record.stderr.contains("Incomplete stdout"));
        }
    }
}

#[test]
fn slow_callbacks_receive_all_queued_output_after_exit() {
    const CHILD: &str = "COGIT_TEST_PIPE_CHILD";
    let bytes = [b'x'; 49_152];
    if std::env::var_os(CHILD).is_some() {
        std::io::stderr().write_all(&bytes).unwrap();
        std::process::exit(19);
    }
    let child = spawn(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "children::slow_callbacks_receive_all_queued_output_after_exit",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .stdout(Stdio::null())
            .stderr(Stdio::piped()),
    )
    .unwrap();
    let mut delays = [450, 2200].into_iter();
    let mut stderr = Vec::new();
    let status = collect(child, |is_stderr, chunk| {
        assert!(is_stderr);
        stderr.extend_from_slice(chunk);
        if let Some(ms) = delays.next() {
            std::thread::sleep(Duration::from_millis(ms));
        }
    })
    .unwrap();
    assert_eq!(status.status.code(), Some(19));
    assert_eq!(stderr.len(), bytes.len());
    assert_eq!(stderr, bytes);
}

#[test]
fn both_pipes_deliver_every_byte_past_the_queue_capacity() {
    let (send, receive) = mpsc::sync_channel(PIPE_CHUNKS);
    let bytes = |factor: u8| {
        (0..=u8::MAX)
            .map(|n| n.wrapping_mul(factor))
            .collect::<Vec<_>>()
            .repeat(64 * PIPE_CHUNKS + 1)
    };
    read_in_thread(std::io::Cursor::new(bytes(3)), false, send.clone()).unwrap();
    read_in_thread(std::io::Cursor::new(bytes(5)), true, send).unwrap();
    let mut streams = [Vec::new(), Vec::new()];
    while let Ok((stderr, chunk)) = receive.recv_timeout(Duration::from_secs(10)) {
        streams[usize::from(stderr)].extend(chunk.unwrap());
    }
    assert_eq!(streams[0], bytes(3));
    assert_eq!(streams[1], bytes(5));
}

fn exiting() -> std::io::Error {
    std::io::Error::other("Cogit is exiting")
}

#[must_use]
pub fn running() -> usize {
    RUNNING.lock().unwrap_or_else(PoisonError::into_inner).len()
}

/// Stops every tracked process tree and refuses new ones; returns how many were stopped.
pub fn stop_all() -> usize {
    STOPPING.store(true, Ordering::SeqCst);
    let targets = {
        let _exclusive = ADMISSION.write().unwrap_or_else(PoisonError::into_inner);
        RUNNING
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    };
    stop_targets(targets)
}

fn stop_targets(targets: Vec<Target>) -> usize {
    let mut pending = Vec::new();
    let count = targets
        .into_iter()
        .filter(|target| target.stop_with(true, |worker| pending.push(worker)))
        .count();
    for worker in pending {
        if worker.join().is_err() {
            tracing::error!("process tree cleanup panicked");
        }
    }
    count
}

#[cfg(all(test, windows))]
thread_local! {
    static TEST_TASKKILL: std::cell::Cell<Option<Command>> = const { std::cell::Cell::new(None) };
}

#[cfg(windows)]
fn stop_tree(child: &Child) -> std::io::Result<std::thread::JoinHandle<()>> {
    use std::os::windows::io::AsHandle as _;
    use std::os::windows::process::CommandExt as _;

    let pid = child.id();
    let handle = child.as_handle().try_clone_to_owned()?;
    // `/T` for sh, ssh and git-remote-https; `/F` since a windowless process cannot close.
    let mut command = Command::new("taskkill");
    command.args(["/PID", &pid.to_string(), "/T", "/F"]);
    #[cfg(test)]
    if let Some(substitute) = TEST_TASKKILL.take() {
        command = substitute;
    }
    command
        .creation_flags(crate::runner::CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    worker("process tree cleanup", move || {
        if let Err(err) = run_taskkill(command) {
            tracing::error!(pid, error=?err, "cannot terminate the process tree");
            job::kill_child(&handle, pid);
        }
    })
}

#[cfg(windows)]
fn run_taskkill(mut command: Command) -> std::io::Result<()> {
    let mut helper = command.spawn()?;
    let start = Instant::now();
    let err = loop {
        match helper.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => {
                return Err(std::io::Error::other(format!(
                    "taskkill exited with {status}"
                )));
            }
            Ok(None) if start.elapsed() < Duration::from_secs(1) => {
                std::thread::sleep(Duration::from_millis(10))
            }
            Ok(None) => {
                break std::io::Error::new(std::io::ErrorKind::TimedOut, "taskkill timed out");
            }
            Err(err) => break err,
        }
    };
    helper.kill()?;
    helper.wait()?;
    Err(err)
}

#[cfg(windows)]
#[test]
fn failed_taskkill_uses_the_held_process() {
    let child = spawn(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "children::disconnected_pipes_keep_the_process_stoppable",
            ])
            .env("COGIT_EARLY_EOF", "1"),
    )
    .unwrap();
    child.target.0.lock().unwrap().as_mut().unwrap().job = None;
    TEST_TASKKILL.set(Some(Command::new("cogit-missing-taskkill.exe")));
    let stop = NetworkStop::default();
    stop.hold(child.target.clone());
    assert!(stop.stop());
    assert!(!collect(child, |_, _| {}).unwrap().status.success());
}

/// A job object per process, holding everything it starts. `taskkill /T` follows parent
/// pids, and Git for Windows' bash breaks that chain: its `exec` leaves the new program
/// under a pid that is gone, so a hook's `exec sleep 600` outlived Stop.
///
/// No `KILL_ON_JOB_CLOSE`: what git leaves running on purpose (fsmonitor, credential-cache,
/// `gc --auto`) must outlive the command. The job only serves Stop and exiting.
#[cfg(windows)]
#[allow(unsafe_code)]
mod job {
    use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, TerminateJobObject,
    };
    use windows::core::PCWSTR;

    pub(super) fn kill_child(handle: &OwnedHandle, pid: u32) {
        use windows::Win32::System::Threading::{TerminateProcess, WaitForSingleObject};
        let handle = HANDLE(handle.as_raw_handle());
        unsafe {
            if WaitForSingleObject(handle, 0) != windows::Win32::Foundation::WAIT_OBJECT_0
                && let Err(err) = TerminateProcess(handle, 1)
            {
                tracing::error!(pid, error=?err, "cannot kill the child process");
            }
        }
    }

    pub(super) fn resume(target: &super::Target) -> std::io::Result<()> {
        use windows::Win32::Foundation::WIN32_ERROR;
        use windows::Win32::System::Diagnostics::ProcessSnapshotting::*;
        use windows::Win32::System::Threading::*;
        use windows::core::Owned;

        let state = target
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let child = &state.as_ref().ok_or_else(super::exiting)?.child;
        unsafe {
            let mut marker = HPSSWALK::default();
            WIN32_ERROR(PssWalkMarkerCreate(None, &mut marker)).ok()?;
            let marker = Owned::new(marker);
            let mut snapshot = HPSS::default();
            WIN32_ERROR(PssCaptureSnapshot(
                HANDLE(child.as_raw_handle()),
                PSS_CAPTURE_THREADS,
                None,
                &mut snapshot,
            ))
            .ok()?;
            #[repr(align(16))]
            struct ThreadBuffer([u8; size_of::<PSS_THREAD_ENTRY>()]);
            let mut buffer = ThreadBuffer([0; size_of::<PSS_THREAD_ENTRY>()]);
            let walk = PssWalkSnapshot(snapshot, PSS_WALK_THREADS, *marker, Some(&mut buffer.0));
            let free = PssFreeSnapshot(GetCurrentProcess(), snapshot);
            WIN32_ERROR(walk).ok()?;
            WIN32_ERROR(free).ok()?;
            let entry = buffer
                .0
                .as_ptr()
                .cast::<PSS_THREAD_ENTRY>()
                .read_unaligned();
            let thread = Owned::new(OpenThread(
                THREAD_SUSPEND_RESUME | THREAD_QUERY_LIMITED_INFORMATION,
                false,
                entry.ThreadId,
            )?);
            if GetProcessIdOfThread(*thread) != child.id() {
                return Err(std::io::Error::other("Child thread changed owner"));
            }
            match ResumeThread(*thread) {
                1 => Ok(()),
                u32::MAX => Err(std::io::Error::last_os_error()),
                count => Err(std::io::Error::other(format!(
                    "Unexpected child suspend count {count}"
                ))),
            }
        }
    }

    /// Without a job the process is still stopped by `taskkill /T`, as before.
    pub(super) fn enclose(child: &std::process::Child) -> Option<OwnedHandle> {
        let job = || -> windows::core::Result<OwnedHandle> {
            // SAFETY: an anonymous job with default security; the handle is owned from here on.
            let job =
                unsafe { OwnedHandle::from_raw_handle(CreateJobObjectW(None, PCWSTR::null())?.0) };
            // SAFETY: both handles are open for the duration of the call.
            unsafe {
                AssignProcessToJobObject(
                    HANDLE(job.as_raw_handle()),
                    HANDLE(child.as_raw_handle()),
                )?;
            }
            Ok(job)
        };
        match job() {
            Ok(job) => Some(job),
            Err(err) => {
                tracing::error!(error = ?err, context = "putting a child process in a job object");
                None
            }
        }
    }

    pub(super) fn terminate(job: &OwnedHandle, pid: u32) -> bool {
        match unsafe { TerminateJobObject(HANDLE(job.as_raw_handle()), 1) } {
            Ok(()) => true,
            Err(err) => {
                tracing::error!(error = ?err, pid, context = "ending a job object");
                false
            }
        }
    }
}

#[test]
#[cfg(windows)]
fn stalled_taskkill_does_not_block_reap_or_other_targets() {
    const FLAG: &str = "COGIT_STALLED_TASKKILL";
    if let Some(ready) = std::env::var_os(FLAG) {
        std::fs::write(ready, []).unwrap();
        std::thread::sleep(Duration::from_secs(5));
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let ready = dir.path().join("helper");
    let exe = std::env::current_exe().unwrap();
    let mut helper = Command::new(&exe);
    helper
        .args([
            "--exact",
            "children::stalled_taskkill_does_not_block_reap_or_other_targets",
        ])
        .env(FLAG, &ready);
    let first = spawn(Command::new(&exe).arg("--list").stdout(Stdio::null())).unwrap();
    first.target.0.lock().unwrap().as_mut().unwrap().job = None;
    let second = spawn(
        Command::new(&exe)
            .args([
                "--exact",
                "children::disconnected_pipes_keep_the_process_stoppable",
            ])
            .env("COGIT_EARLY_EOF", "1"),
    )
    .unwrap();
    let targets = vec![first.target.clone(), second.target.clone()];
    let start = Instant::now();
    let shutdown = std::thread::spawn(move || {
        TEST_TASKKILL.set(Some(helper));
        stop_targets(targets)
    });
    while !ready.exists() {
        assert!(start.elapsed() < Duration::from_secs(3));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(collect(first, |_, _| {}).unwrap().status.success());
    assert!(!collect(second, |_, _| {}).unwrap().status.success());
    assert_eq!(shutdown.join().unwrap(), 2);
    assert!(start.elapsed() < Duration::from_secs(3));
}

#[test]
fn disconnected_pipes_keep_the_process_stoppable() {
    const FLAG: &str = "COGIT_EARLY_EOF";
    if std::env::var_os(FLAG).is_some() {
        std::thread::sleep(Duration::from_secs(2));
        std::process::exit(0);
    }
    for cancel in [true, false] {
        let stop = NetworkStop::default();
        let child = spawn(
            Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "children::disconnected_pipes_keep_the_process_stoppable",
                ])
                .env(FLAG, "1")
                .stdout(Stdio::null())
                .stderr(Stdio::null()),
        )
        .unwrap();
        stop.hold(child.target.clone());

        let worker = std::thread::spawn(move || collect(child, |_, _| {}).unwrap());
        if cancel {
            std::thread::sleep(Duration::from_millis(300));
            stop.stop();
        }
        assert_eq!(worker.join().unwrap().status.success(), !cancel);
    }
}

#[test]
fn reap_disarms_shutdown_before_guard_drop() {
    let child = spawn(
        Command::new(std::env::current_exe().unwrap())
            .arg("--list")
            .stdout(Stdio::null()),
    )
    .unwrap();
    let snapshot = child.target.clone();
    let start = Instant::now();
    while child.target.poll().unwrap().is_none() {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!snapshot.stop(true));
    assert!(
        !RUNNING
            .lock()
            .unwrap()
            .iter()
            .any(|t| Arc::ptr_eq(&t.0, &snapshot.0))
    );
    drop(child);
}

#[test]
fn pipe_reads_retry_interrupts_and_report_errors() {
    struct Script(u8);
    impl Read for Script {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.0 += 1;
            match self.0 {
                1 | 3 => {
                    buf[0] = self.0;
                    Ok(1)
                }
                2 => Err(std::io::ErrorKind::Interrupted.into()),
                _ => Err(std::io::Error::other("broken stream")),
            }
        }
    }
    let (tx, rx) = mpsc::sync_channel(8);
    read_in_thread(Script(0), false, tx).unwrap();
    let chunks: Vec<_> = rx.into_iter().collect();
    assert_eq!(chunks.len(), 3);
    assert_eq!(chunks[0].1.as_ref().unwrap(), &[1]);
    assert_eq!(chunks[1].1.as_ref().unwrap(), &[3]);
    assert!(chunks[2].1.is_err());
    let (tx, rx) = mpsc::sync_channel(8);
    read_in_thread(Script(0), false, tx.clone()).unwrap();
    read_in_thread(std::io::Cursor::new(b"other"), true, tx).unwrap();
    let mut streams = [Vec::new(), Vec::new()];
    let done = drain(
        rx,
        [true, true],
        || Ok(Some(ExitStatus::default())),
        |err, bytes| streams[usize::from(err)].extend_from_slice(bytes),
    )
    .unwrap();
    let [stdout, stderr] = streams;
    let err = done.output(stdout, stderr).unwrap_err();
    let partial = err.get_ref().unwrap().downcast_ref::<Incomplete>().unwrap();
    assert_eq!(partial.output.stdout, [1, 3]);
    assert!(partial.output.stderr.starts_with(b"other"));
    assert!(partial.message.contains("stdout"));
    assert!(partial.output.status.success());
}

#[cfg(test)]
thread_local! {
    static AFTER_CREATE: std::cell::Cell<Option<Box<dyn FnOnce()>>> = const {std::cell::Cell::new(None)};
    static FAIL_POLL: std::cell::Cell<u8> = const {std::cell::Cell::new(0)};
    static ON_REAP: std::cell::Cell<Option<Box<dyn FnOnce()>>> = const {std::cell::Cell::new(None)};
}

#[test]
fn repeated_poll_errors_allow_concurrent_shutdown() {
    let child = spawn(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "children::disconnected_pipes_keep_the_process_stoppable",
            ])
            .env("COGIT_EARLY_EOF", "1"),
    )
    .unwrap();
    let target = child.target.clone();
    let reaper = std::thread::spawn(move || {
        FAIL_POLL.set(5);
        target.reap();
        assert_eq!(FAIL_POLL.get(), 0);
    });
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(stop_targets(vec![child.target.clone()]), 1);
    reaper.join().unwrap();
    assert!(!child.target.stop(true));
}

#[test]
fn failed_cleanup_worker_keeps_registration_through_reap() {
    let child = spawn(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "children::disconnected_pipes_keep_the_process_stoppable",
            ])
            .env("COGIT_EARLY_EOF", "1"),
    )
    .unwrap();
    let target = child.target.clone();
    let registered = move || {
        RUNNING
            .lock()
            .unwrap()
            .iter()
            .any(|t| Arc::ptr_eq(&t.0, &target.0))
    };
    let during = registered.clone();
    ON_REAP.set(Some(Box::new(move || assert!(during()))));
    FAIL_POLL.set(3);
    FAIL_WORKER.set(Some("child cleanup"));
    drop(child);
    assert!(FAIL_WORKER.get().is_none());
    assert!(ON_REAP.take().is_none(), "child never reaped");
    assert!(!registered());
}

#[test]
fn shutdown_includes_inflight_creation() {
    const CHILD: &str = "COGIT_TEST_ADMISSION";
    if std::env::var_os(CHILD).is_none() {
        assert!(
            Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "children::shutdown_includes_inflight_creation",
                    "--nocapture"
                ])
                .env(CHILD, "1")
                .status()
                .unwrap()
                .success()
        );
        return;
    }
    let (tx, rx) = mpsc::channel();
    AFTER_CREATE.set(Some(Box::new(move || {
        std::thread::spawn(move || tx.send(stop_all()).unwrap());
        while !STOPPING.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
    })));
    let result = output(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "children::disconnected_pipes_keep_the_process_stoppable",
            ])
            .env("COGIT_EARLY_EOF", "1"),
    );
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), 1);
    assert!(!result.unwrap().status.success());
    assert_eq!(running(), 0);
    assert!(spawn(&mut Command::new("git")).is_err());
}

#[cfg(windows)]
#[test]
fn suspended_until_registered() {
    const FLAG: &str = "COGIT_TEST_SUSPENDED";
    if let Some(file) = std::env::var_os(FLAG) {
        std::fs::write(file, []).unwrap();
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("started");
    let probe = file.clone();
    AFTER_CREATE.set(Some(Box::new(move || {
        std::thread::sleep(Duration::from_millis(300));
        assert!(!probe.exists());
    })));
    assert!(
        output(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "children::suspended_until_registered"])
                .env(FLAG, &file)
        )
        .unwrap()
        .status
        .success()
    );
    assert!(file.exists());
}

#[test]
fn setup_failure_reaps_before_returning() {
    const FLAG: &str = "COGIT_TEST_SETUP";
    if let Some(file) = std::env::var_os(FLAG) {
        std::thread::sleep(Duration::from_millis(500));
        std::fs::write(file, []).unwrap();
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("late");
    FAIL_WORKER.set(Some("stderr reader"));
    let err = output(
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "children::setup_failure_reaps_before_returning"])
            .env(FLAG, &marker),
    )
    .unwrap_err();
    assert!(err.to_string().contains("stderr reader"));
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", "children::setup_failure_reaps_before_returning"])
        .env(FLAG, &marker);
    let stream = crate::network::Streamed {
        root: dir.path(),
        stop: None,
        journal: &|_| {},
    };
    FAIL_WORKER.set(Some("network watchdog"));
    let err = stream
        .run(command, &["fetch"], |_| {}, Duration::from_secs(5))
        .unwrap_err();
    assert!(err.to_string().contains("network watchdog"));
    std::thread::sleep(Duration::from_secs(1));
    assert!(!marker.exists());
}

#[cfg(unix)]
#[test]
fn ignored_term_is_escalated() {
    let stop = NetworkStop::default();
    let mut cmd = Command::new("sh");
    cmd.args(["-c", "trap '' TERM; echo ready; sleep 4; exit 0"])
        .stdout(Stdio::piped());
    let child = spawn(&mut cmd).unwrap();
    stop.hold(child.target.clone());
    let status = collect(child, |_, _| {
        stop.stop();
    })
    .unwrap();
    assert!(!status.status.success());
}

#[cfg(unix)]
#[test]
fn term_handler_can_exit_during_grace() {
    let mut cmd = Command::new("sh");
    cmd.args([
        "-c",
        "trap 'exit 42' TERM; echo ready; while :; do sleep 0.1; done",
    ])
    .stdout(Stdio::piped());
    let child = spawn(&mut cmd).unwrap();
    let stop = NetworkStop::default();
    stop.hold(child.target.clone());
    let done = collect(child, |_, _| {
        stop.stop();
    })
    .unwrap();
    assert_eq!(done.status.code(), Some(42));
}
