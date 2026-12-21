use crate::location::{RepoLocation, SshHost};
use crate::routes::RepoCall;
use crate::{AppState, RepoId, RepoSummary};
use git_engine::{GitError, NetworkStop};
use parking_lot::Mutex;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const INSIDE_AGENT: &str = "COGIT_INSIDE_AGENT";
const AGENT_IN_DISTRO: &str = "COGIT_AGENT";
#[cfg(not(test))]
const WSL_PROGRAM: &str = "wsl.exe";
#[cfg(test)]
const WSL_PROGRAM: &str = "cogit-test-missing-wsl.exe";

#[cfg(test)]
static WSL_SPAWNS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn wsl_shell(distro: &str) -> Command {
    #[cfg(all(test, not(feature = "loopback")))]
    if let Some(command) = wsl_tests::local_shell() {
        return command;
    }
    #[cfg(test)]
    WSL_SPAWNS.fetch_add(1, Ordering::Relaxed);
    let mut command = Command::new(WSL_PROGRAM);
    command.args(["-d", distro, "-e", "sh", "-c"]);
    command
}

const SSH_BOOTSTRAP_TIMEOUT: Duration = Duration::from_secs(180);
const WSL_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(90);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);
const START_FAILURE_TTL: Duration = Duration::from_secs(60);

const NOT_INSTALLED: i32 = 97;
const LAST_WORDS: usize = 40;

static AGENT_BINARY: OnceLock<&'static [u8]> = OnceLock::new();
static AGENT_DIR: OnceLock<String> = OnceLock::new();

pub fn provide_agent_binary(bytes: &'static [u8]) {
    if !bytes.is_empty() && AGENT_BINARY.set(bytes).is_err() {
        tracing::error!(context = "the agent binary was provided twice");
    }
}

fn agent_dir(bytes: &[u8]) -> &'static str {
    AGENT_DIR.get_or_init(|| {
        use std::hash::{Hash as _, Hasher as _};
        let mut hasher = std::hash::DefaultHasher::new();
        bytes.hash(&mut hasher);
        format!(
            "{}-{:08x}",
            env!("CARGO_PKG_VERSION"),
            hasher.finish() & 0xffff_ffff
        )
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Host {
    Loopback(PathBuf),
    Wsl { distro: String },
    Ssh { host: SshHost },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase", tag = "state")]
pub enum BackendState {
    Starting,
    Started,
    Failed,
    Lost { reason: String },
}

impl Host {
    #[must_use]
    pub fn of(path: &Path) -> Option<Self> {
        Self::checked(path).ok().flatten()
    }

    pub(crate) fn checked(path: &Path) -> Result<Option<Self>, GitError> {
        let location =
            RepoLocation::checked(path).map_err(|reason| GitError::InvalidState(reason.into()))?;
        Ok(match location {
            RepoLocation::Wsl { distro, .. } => Some(Self::Wsl { distro }),
            RepoLocation::Ssh { host, .. } => Some(Self::Ssh { host }),
            RepoLocation::Local => None,
        })
    }

    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Loopback(_) => "loopback".to_owned(),
            Self::Wsl { distro } => format!("WSL: {distro}"),
            Self::Ssh { host } => format!("SSH: {host}"),
        }
    }

    fn command(
        &self,
        login: &AgentLogin<'_>,
        askpass: &mut Option<git_engine::RepositoryAskpass>,
    ) -> Result<Command, GitError> {
        match self {
            Self::Ssh { host } => crate::ssh_transport::command(
                host,
                ssh_agent_bytes()?,
                login.key,
                login.background,
                askpass,
            ),
            Self::Loopback(exe) => {
                let mut command = Command::new(exe);
                command.arg("serve");
                Ok(command)
            }
            Self::Wsl { distro } => {
                let mut command = wsl_shell(distro);
                if let Some(agent) = std::env::var_os(AGENT_IN_DISTRO) {
                    command.args([r#"exec "$1" serve"#, "cogit-agent"]);
                    command.arg(agent);
                    return Ok(command);
                }
                let Some(bytes) = AGENT_BINARY.get() else {
                    return Err(GitError::Unavailable(format!(
                        "This build of Cogit carries no agent, so it cannot open repositories in {}. \
                         Build it with COGIT_AGENT_BIN, or set {AGENT_IN_DISTRO} to an agent inside the distribution.",
                        self.label()
                    )));
                };
                command.args([
                    &format!(
                        r#"a="$HOME/.cache/cogit/agent/$1/cogit-agent"; [ -x "$a" ] || exit {NOT_INSTALLED}; exec "$a" serve"#
                    ),
                    "cogit-agent",
                    agent_dir(bytes),
                ]);
                Ok(command)
            }
        }
    }

    fn install(&self) -> Result<bool, GitError> {
        let (Self::Wsl { distro }, Some(bytes)) = (self, AGENT_BINARY.get()) else {
            return Ok(false);
        };
        let started = std::time::Instant::now();
        let mut command = wsl_shell(distro);
        command
            .arg(concat!(
                r#"set -e; d="$HOME/.cache/cogit/agent"; mkdir -p "$d/$1"; t="$d/$1/.part.$$"; "#,
                r#"cat > "$t"; chmod 755 "$t"; mv -f "$t" "$d/$1/cogit-agent"; cd "$d"; "#,
                r#"ls -1t | tail -n +3 | while IFS= read -r old; do rm -rf -- "$old"; done"#
            ))
            .args(["cogit-install", agent_dir(bytes)])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        hide_window(&mut command);
        let mut child = command.spawn().map_err(|err| self.unreachable(&err))?;
        let mut input = child
            .stdin
            .take()
            .ok_or_else(|| self.unreachable(&"missing agent input"))?;
        let mut errors = child
            .stderr
            .take()
            .ok_or_else(|| self.unreachable(&"missing agent diagnostics"))?;
        let mut diagnostic = Vec::new();
        let (status, written) = std::thread::scope(|scope| {
            let writer = scope.spawn(move || input.write_all(bytes));
            let reader = scope.spawn(|| errors.read_to_end(&mut diagnostic));
            let deadline = Instant::now() + Duration::from_secs(60);
            let status = loop {
                match child.try_wait() {
                    Ok(Some(status)) => break Ok(status),
                    Ok(None) if Instant::now() < deadline => {
                        std::thread::sleep(Duration::from_millis(50))
                    }
                    result => {
                        let _ = child.kill();
                        let _ = child.wait();
                        break Err(result.err().unwrap_or_else(|| {
                            std::io::Error::new(
                                std::io::ErrorKind::TimedOut,
                                "timed out installing the agent",
                            )
                        }));
                    }
                }
            };
            let written = writer
                .join()
                .unwrap_or_else(|_| Err(std::io::Error::other("agent upload stopped")));
            let read = reader
                .join()
                .unwrap_or_else(|_| Err(std::io::Error::other("agent diagnostic reader stopped")));
            (status.and_then(|status| read.map(|_| status)), written)
        });
        if !matches!(status, Ok(status) if status.success()) || written.is_err() {
            return Err(GitError::Unavailable(format!(
                "Cogit could not install its agent in {}: {}\n{}\n{}",
                self.label(),
                status.map_or_else(|err| err.to_string(), |status| status.to_string()),
                written.err().map(|err| err.to_string()).unwrap_or_default(),
                String::from_utf8_lossy(&diagnostic)
            )));
        }
        tracing::info!(host = ?self, elapsed_ms = started.elapsed().as_millis(), "agent installed");
        Ok(true)
    }

    fn agent_path(&self, path: &Path) -> String {
        match (self, RepoLocation::of(path)) {
            (Self::Wsl { .. }, RepoLocation::Wsl { path, .. })
            | (Self::Ssh { .. }, RepoLocation::Ssh { path, .. }) => path,
            _ => path.to_string_lossy().into_owned(),
        }
    }

    pub(crate) fn source_path(&self, source: &str) -> String {
        let windows_drive = source.as_bytes().get(1) == Some(&b':')
            && source
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic());
        match self {
            Self::Wsl { .. } if Host::of(Path::new(source)).as_ref() == Some(self) => {
                self.agent_path(Path::new(source))
            }
            Self::Wsl { .. } if windows_drive => format!(
                "/mnt/{}{}",
                source[..1].to_ascii_lowercase(),
                source[2..].replace('\\', "/")
            ),
            _ => source.to_owned(),
        }
    }

    pub(crate) fn local_path(&self, path: &str) -> PathBuf {
        match self {
            Self::Loopback(_) => PathBuf::from(path),
            Self::Ssh { host } => host.repository_url(path).into(),
            Self::Wsl { distro } => {
                let mut local = String::with_capacity(16 + distro.len() + path.len());
                local.push_str(r"\\wsl.localhost\");
                local.push_str(distro);
                local.extend(path.chars().map(|c| if c == '/' { '\\' } else { c }));
                local.into()
            }
        }
    }

    fn unreachable(&self, err: &dyn std::fmt::Display) -> GitError {
        GitError::Unavailable(format!("Cogit could not reach {}: {err}", self.label()))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StartReason {
    Open,
    Command,
    Background,
}

#[derive(Default)]
struct AgentLogin<'a> {
    key: Option<&'a git_engine::Credential>,
    background: bool,
}

fn ssh_agent_bytes() -> Result<&'static [u8], GitError> {
    AGENT_BINARY.get().copied().ok_or_else(|| GitError::Unavailable(
        "This build of Cogit carries no agent. Install a release or build with COGIT_AGENT_BIN to open repositories over SSH.".into()
    ))
}

fn hide_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = command;
}

pub(crate) fn host_of(root: &Path) -> Option<Host> {
    if std::env::var_os(INSIDE_AGENT).is_some() {
        return None;
    }
    let host = Host::of(root);
    #[cfg(feature = "loopback")]
    if !matches!(&host, Some(Host::Ssh { .. })) {
        return loopback().or(host);
    }
    host
}

#[cfg(feature = "loopback")]
pub(crate) fn loopback() -> Option<Host> {
    if std::env::var_os(INSIDE_AGENT).is_some() {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let name = format!("cogit-agent{}", std::env::consts::EXE_SUFFIX);
    exe.ancestors()
        .skip(1)
        .take(2)
        .map(|dir| dir.join(&name))
        .find(|candidate| candidate.is_file())
        .map(Host::Loopback)
}

#[derive(Debug, Default)]
struct LastWords {
    lines: VecDeque<String>,
    exit: Option<String>,
}

impl LastWords {
    fn told(&self) -> String {
        let mut text = self.exit.clone().unwrap_or_default();
        if !self.lines.is_empty() {
            text.push_str("\nIts last output:\n");
            for (index, line) in self.lines.iter().enumerate() {
                if index > 0 {
                    text.push('\n');
                }
                text.push_str(line);
            }
        }
        text
    }
}

struct Spawned {
    child: Child,
    words: Arc<Mutex<LastWords>>,
    listener: JoinHandle<()>,
}

impl Spawned {
    fn finish_failed_start(mut self) -> (Option<i32>, String) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
        while matches!(self.child.try_wait(), Ok(None)) {
            if std::time::Instant::now() >= deadline {
                let _ = self.child.kill();
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        self.finish()
    }

    fn finish(mut self) -> (Option<i32>, String) {
        let status = self.child.wait();
        if self.listener.join().is_err() {
            tracing::error!(context = "agent stderr reader panicked");
        }
        let mut words = self.words.lock();
        let code = status
            .as_ref()
            .ok()
            .and_then(std::process::ExitStatus::code);
        words.exit = Some(match status {
            Ok(status) => format!("The agent exited: {status}."),
            Err(err) => format!("The agent's exit is unknown: {err}."),
        });
        (code, words.told())
    }
}

fn during_handshake<T>(
    child: &mut Child,
    timeout: Duration,
    connect: impl FnOnce() -> T,
) -> Option<T> {
    std::thread::scope(|scope| {
        let (done, timer) = std::sync::mpsc::channel::<()>();
        let watchdog = scope.spawn(move || {
            let timed_out =
                timer.recv_timeout(timeout) == Err(std::sync::mpsc::RecvTimeoutError::Timeout);
            if timed_out {
                let _ = child.kill();
            }
            timed_out
        });
        let result = connect();
        drop(done);
        (!watchdog.join().unwrap_or(true)).then_some(result)
    })
}

fn monitor_connection(
    connection: &std::sync::Weak<agent::Client>,
    mut exited: impl FnMut() -> bool,
    interval: Duration,
    timeout: Duration,
    poll: Duration,
) -> bool {
    let mut now = Duration::ZERO;
    let mut next = interval;
    let mut pending: Option<(Duration, std::sync::mpsc::Receiver<()>)> = None;
    while !exited() {
        if let Some((deadline, reply)) = &pending {
            match reply.try_recv() {
                Ok(()) => {
                    pending = None;
                    next = now + interval;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) if now < *deadline => {}
                Err(_) => return false,
            }
        } else if let Some(client) = connection.upgrade() {
            if !client.has_pending_calls() {
                next = now + interval;
            } else if now >= next {
                let (done, reply) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    if client
                        .call(serde_json::json!(Request::CheckConnection), None)
                        .is_ok()
                    {
                        let _ = done.send(());
                    }
                });
                pending = Some((now + timeout, reply));
            }
        } else if now >= next + timeout {
            return false;
        }
        std::thread::sleep(poll);
        now += poll;
    }
    true
}

type Failure = (Option<i32>, GitError);

#[derive(Debug)]
pub(crate) struct Agent {
    host: Host,
    key: Option<git_engine::Credential>,
    pid: u32,
    client: Option<Arc<agent::Client>>,
    leaving: Arc<AtomicBool>,
    words: Arc<Mutex<LastWords>>,
}

impl Agent {
    fn start(
        host: &Host,
        login: &AgentLogin<'_>,
        on_event: impl Fn(Value) + Send + Clone + 'static,
        on_ask: impl Fn(Value, &dyn Fn() -> bool) -> Value + Send + Sync + Clone + 'static,
        on_lost: impl FnOnce(String) + Send + 'static,
    ) -> Result<Self, GitError> {
        let (client, spawned) =
            match Self::connect(host, login, on_event.clone(), on_ask.clone()) {
                Err((Some(NOT_INSTALLED), _))
                    if std::env::var_os(AGENT_IN_DISTRO).is_none() && host.install()? =>
                {
                    Self::connect(host, login, on_event, on_ask)
                }
                other => other,
            }
            .map_err(|(_, err)| err)?;
        Ok(Self::watch(
            host,
            client,
            spawned,
            on_lost,
            login.key.cloned(),
        ))
    }

    fn connect(
        host: &Host,
        login: &AgentLogin<'_>,
        on_event: impl Fn(Value) + Send + 'static,
        on_ask: impl Fn(Value, &dyn Fn() -> bool) -> Value + Send + Sync + 'static,
    ) -> Result<(agent::Client, Spawned), Failure> {
        let mut askpass = None;
        let mut command = host
            .command(login, &mut askpass)
            .map_err(|err| (None, err))?;
        let invocation = std::iter::once(command.get_program())
            .chain(command.get_args())
            .map(|arg| format!("{arg:?}"))
            .collect::<Vec<_>>()
            .join(" ");
        command
            .env(INSIDE_AGENT, "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        hide_window(&mut command);
        let mut child = command
            .spawn()
            .map_err(|err| (None, host.unreachable(&err)))?;
        let (Some(output), Some(mut input), Some(errors)) =
            (child.stdout.take(), child.stdin.take(), child.stderr.take())
        else {
            return Err((
                None,
                GitError::Internal("the agent has no pipes".to_owned()),
            ));
        };
        let words = Arc::new(Mutex::new(LastWords::default()));
        let heard = Arc::clone(&words);
        let label = host.label();
        let startup_stderr = Arc::new(Mutex::new(matches!(host, Host::Ssh { .. }).then(Vec::new)));
        let capture = Arc::clone(&startup_stderr);
        let listener = std::thread::spawn(move || {
            let mut reader = BufReader::new(errors);
            let mut raw = Vec::new();
            while let Ok(1..) = reader.read_until(b'\n', &mut raw) {
                if let Some(bytes) = capture.lock().as_mut() {
                    bytes.extend_from_slice(&raw);
                }
                let line = String::from_utf8_lossy(&raw).trim_end().to_owned();
                raw.clear();
                if !crate::agent_log::relay(&label, &line) {
                    continue;
                }
                let mut words = heard.lock();
                if words.lines.len() == LAST_WORDS {
                    words.lines.pop_front();
                }
                words.lines.push_back(line);
            }
        });
        let mut spawned = Spawned {
            child,
            words,
            listener,
        };
        let mut output = BufReader::new(output);
        if matches!(host, Host::Ssh { .. }) {
            let bytes = ssh_agent_bytes().map_err(|err| (None, err))?;
            let result = during_handshake(&mut spawned.child, SSH_BOOTSTRAP_TIMEOUT, || {
                crate::ssh_transport::bootstrap(&mut output, &mut input, bytes).and_then(|()| {
                    agent::Client::connect_with(output, input, on_event, on_ask)
                        .map_err(|err| host.unreachable(&err))
                })
            })
            .unwrap_or_else(|| {
                Err(GitError::Unavailable(
                    "Timed out starting the agent over SSH.".into(),
                ))
            });
            match result {
                Ok(client) => {
                    startup_stderr.lock().take();
                    return Ok((client, spawned));
                }
                Err(err) => {
                    let (code, _) = spawned.finish_failed_start();
                    let stderr =
                        String::from_utf8_lossy(&startup_stderr.lock().take().unwrap_or_default())
                            .into_owned();
                    let summary = if let Some(message) = git_engine::host_key_summary(&stderr) {
                        message
                    } else if stderr.to_ascii_lowercase().contains("permission denied") {
                        "SSH authentication failed. Configure a public key for this account. Password-only login is unavailable.".to_owned()
                    } else {
                        err.to_string()
                    };
                    return Err((
                        code,
                        git_engine::GitCommandError {
                            id: git_engine::next_output_id(),
                            repo: host.label(),
                            operation: "Connect over SSH".into(),
                            command: invocation,
                            stdout: String::new(),
                            stderr,
                            summary,
                            exit_code: code,
                            auth_required: None,
                        }
                        .into(),
                    ));
                }
            }
        }
        let timeout = if matches!(host, Host::Wsl { .. }) {
            WSL_HANDSHAKE_TIMEOUT
        } else {
            HANDSHAKE_TIMEOUT
        };
        let connected = during_handshake(&mut spawned.child, timeout, || {
            agent::Client::connect_with(output, input, on_event, on_ask)
        })
        .unwrap_or_else(|| {
            Err(agent::AgentError::Handshake(format!(
                "Timed out starting {}.",
                host.label()
            )))
        });
        match connected {
            Ok(client) => Ok((client, spawned)),
            Err(err) => {
                let (code, told) = spawned.finish_failed_start();
                let code = if matches!(err, agent::AgentError::Protocol { .. }) {
                    Some(NOT_INSTALLED)
                } else {
                    code
                };
                Err((
                    code,
                    GitError::Unavailable(format!(
                        "Cogit's agent in {} did not start: {err}\n{told}",
                        host.label()
                    )),
                ))
            }
        }
    }

    fn watch(
        host: &Host,
        client: agent::Client,
        spawned: Spawned,
        on_lost: impl FnOnce(String) + Send + 'static,
        key: Option<git_engine::Credential>,
    ) -> Self {
        tracing::info!(?host, version = client.version(), "agent started");
        let leaving = Arc::new(AtomicBool::new(false));
        let words = Arc::clone(&spawned.words);
        let pid = spawned.child.id();
        let left = Arc::clone(&leaving);
        let client = Arc::new(client);
        let connection = Arc::downgrade(&client);
        std::thread::spawn(move || {
            let mut spawned = spawned;
            if !monitor_connection(
                &connection,
                || !matches!(spawned.child.try_wait(), Ok(None)),
                Duration::from_secs(10),
                Duration::from_secs(30),
                Duration::from_millis(250),
            ) {
                spawned
                    .words
                    .lock()
                    .lines
                    .push_back("The agent stopped answering connection checks.".into());
                let _ = spawned.child.kill();
            }
            let (_, told) = spawned.finish();
            if left.load(Ordering::Acquire) {
                tracing::info!(reason = told, "agent ended");
            } else {
                tracing::error!(reason = told, "agent lost");
                on_lost(told);
            }
        });
        Self {
            host: host.clone(),
            key,
            pid,
            client: Some(client),
            leaving,
            words,
        }
    }

    fn is_gone(&self) -> bool {
        self.client.as_ref().is_none_or(|client| client.is_gone())
    }

    fn ask<T: DeserializeOwned>(
        &self,
        request: &Request,
        stop: Option<&NetworkStop>,
    ) -> Result<T, GitError> {
        self.stream(
            request,
            &|| stop.is_some_and(NetworkStop::is_stopped),
            &mut |_| {},
        )
    }

    fn stream<T: DeserializeOwned>(
        &self,
        request: &Request,
        canceled: &dyn Fn() -> bool,
        on_chunk: &mut dyn FnMut(agent::Json),
    ) -> Result<T, GitError> {
        self.stream_with_wake(request, canceled, on_chunk, None)
    }

    fn stream_with_wake<T: DeserializeOwned>(
        &self,
        request: &Request,
        canceled: &dyn Fn() -> bool,
        on_chunk: &mut dyn FnMut(agent::Json),
        register: Option<&mut dyn FnMut(agent::CallWake)>,
    ) -> Result<T, GitError> {
        let Some(client) = &self.client else {
            return Err(GitError::Internal("the agent is stopping".to_owned()));
        };
        let request = serde_json::value::to_raw_value(request).map_err(|err| garbled(&err))?;
        match client
            .call_streaming_with_wake(request, canceled, on_chunk, register)
            .map_err(|err| self.lost(&err))?
        {
            Ok(answer) => serde_json::from_str(answer.get()).map_err(|err| garbled(&err)),
            Err(error) => Err(
                match serde_json::from_str(error.get()).unwrap_or_else(|err| garbled(&err)) {
                    GitError::RepoMissing(path) => {
                        GitError::RepoMissing(self.host.local_path(&path).display().to_string())
                    }
                    other => other,
                },
            ),
        }
    }

    fn lost(&self, err: &agent::AgentError) -> GitError {
        GitError::Unavailable(format!(
            "Cogit's agent in {} stopped: {err}\n{}\nRefresh (F5) starts it again.",
            self.host.label(),
            self.words.lock().told()
        ))
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        self.leaving.store(true, Ordering::Release);
        self.client = None;
    }
}

fn check_git(host: &Host, agent: &Agent) -> Result<(), GitError> {
    let version: String = agent.ask(&Request::GitVersion, None).map_err(|err| {
        if matches!(host, Host::Ssh { .. }) {
            return match err {
                GitError::Command(_) => err,
                _ => GitError::Unavailable(format!("Cogit could not run Git on {}. Check that Git is installed and in the SSH session's PATH.\n{err}", host.label())),
            };
        }
        GitError::Unavailable(format!(
            "Git is not installed in {}, and Cogit needs it there: sudo apt install git\n{err}",
            host.label()
        ))
    })?;
    let version = version.trim_start_matches("git version ").to_owned();
    if git_engine::is_below_min_git(&version) {
        tracing::warn!(host = ?host, version, "git in the distribution is older than Cogit is tested with");
    }
    tracing::info!(host = ?host, version, "git of the agent");
    Ok(())
}

fn linux_trash(paths: &[PathBuf]) -> std::io::Result<()> {
    let platform = crate::desktop::Platform::current();
    let Some(launch) = crate::desktop::trash_command(platform, paths) else {
        return Err(std::io::Error::other("there is no bin on this system"));
    };
    crate::desktop::run(&launch).map_err(|err| {
        if err.kind() == std::io::ErrorKind::NotFound {
            std::io::Error::other(
                "gio is not installed, so there is no bin to delete to: sudo apt install libglib2.0-bin",
            )
        } else {
            err
        }
    })
}

fn garbled(err: &serde_json::Error) -> GitError {
    GitError::Internal(format!(
        "Cogit's agent sent an answer that does not parse: {err}"
    ))
}

#[derive(Debug, Clone)]
pub(crate) struct Remote {
    preferences: bool,
    verified_cleanup: bool,
    checked_editor: bool,
    verified_export: bool,
    pub(crate) packed_lines: bool,
    pub(crate) graph_wire: Option<u32>,
    agent: Arc<Agent>,
    id: RepoId,
}

impl Remote {
    pub(crate) fn id(&self) -> RepoId {
        self.id
    }

    pub(crate) fn host(&self) -> &Host {
        &self.agent.host
    }

    pub(crate) fn stream<T: DeserializeOwned>(
        &self,
        request: &Request,
        canceled: &dyn Fn() -> bool,
        on_chunk: &mut dyn FnMut(agent::Json),
        register: Option<&mut dyn FnMut(agent::CallWake)>,
    ) -> Result<T, GitError> {
        self.agent
            .stream_with_wake(request, canceled, on_chunk, register)
    }

    pub(crate) fn ask<T: DeserializeOwned>(
        &self,
        request: &Request,
        stop: Option<&NetworkStop>,
    ) -> Result<T, GitError> {
        self.agent.ask(request, stop)
    }

    pub(crate) fn call<T: DeserializeOwned>(
        &self,
        request: &Request,
        stop: Option<&NetworkStop>,
        on_line: Option<&mut dyn FnMut(&str)>,
    ) -> Result<T, GitError> {
        if let Request::Repo(call) = request {
            call.check_capabilities(
                self.preferences,
                self.verified_cleanup,
                self.checked_editor,
                self.verified_export,
            )?;
        }
        let canceled = || stop.is_some_and(NetworkStop::is_stopped);
        match on_line {
            None => self.agent.stream(request, &canceled, &mut |_| {}),
            Some(on_line) => self.agent.stream(request, &canceled, &mut |chunk| {
                if let Ok(line) = serde_json::from_str::<String>(chunk.get()) {
                    on_line(&line);
                }
            }),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum Request {
    Open {
        path: String,
        #[serde(default)]
        compact: bool,
    },
    OpenSubmodule {
        owner: RepoId,
        key: String,
        #[serde(default)]
        compact: bool,
    },
    OpenWorktree {
        owner: RepoId,
        path: String,
        #[serde(default)]
        compact: bool,
    },
    GraphWindowWire {
        repo: RepoId,
        generation: u32,
        start: u32,
        count: u32,
    },
    Reread {
        repo: RepoId,
        #[serde(default)]
        compact: bool,
    },
    ConfigFile {
        repo: RepoId,
        scope: git_engine::ConfigScope,
    },
    SaveConfigFile {
        repo: RepoId,
        scope: git_engine::ConfigScope,
        text: String,
        crlf: bool,
    },
    Close {
        repo: RepoId,
    },
    SafetyLog,
    Trash {
        repo: RepoId,
        paths: Vec<String>,
    },
    Overview {
        repo: RepoId,
    },
    Clone {
        request: git_engine::CloneRequest,
        sign_in: Option<crate::SignIn>,
    },
    // A separate request keeps an older agent from ignoring depth and doing a full clone.
    ShallowClone {
        request: git_engine::CloneRequest,
        sign_in: Option<crate::SignIn>,
    },
    Init {
        path: String,
    },
    GitVersion,
    CheckConnection,
    RemoteBranches {
        source: String,
        sign_in: Option<crate::SignIn>,
    },
    Scan {
        root: String,
        max_depth: usize,
    },
    Pulse {
        root: String,
    },
    SubmoduleOutline {
        root: String,
        parent: String,
    },
    PullProbe {
        root: String,
    },
    Show {
        repo: Option<RepoId>,
    },
    GraphBudget {
        bytes: usize,
    },
    Stream(crate::streams::StreamCall),
    Undo {
        repo: RepoId,
        id: Option<u32>,
    },
    Repo(RepoCall),
}

#[derive(Debug, Serialize, Deserialize)]
struct Opened<T = RepoSummary> {
    #[serde(default)]
    preferences: bool,
    #[serde(default)]
    verified_cleanup: bool,
    #[serde(default)]
    checked_editor: bool,
    #[serde(default)]
    verified_export: bool,
    #[serde(default)]
    packed_lines: bool,
    #[serde(default)]
    graph_wire: Option<u32>,
    summary: T,
    lane: Option<String>,
}

impl Opened {
    fn remote(&self, agent: Arc<Agent>) -> Remote {
        Remote {
            preferences: self.preferences,
            verified_cleanup: self.verified_cleanup,
            checked_editor: self.checked_editor,
            verified_export: self.verified_export,
            packed_lines: self.packed_lines,
            graph_wire: self.graph_wire,
            agent,
            id: self.summary.repo,
        }
    }
}

fn opened(
    state: &AppState,
    result: Result<RepoSummary, GitError>,
    compact: bool,
) -> Result<agent::Json, agent::Json> {
    let summary = result.map_err(|error| to_raw(&error))?;
    let lane = state
        .repos
        .read()
        .get(&summary.repo)
        .map(|open| git_engine::slash_path(&open.lane));
    #[derive(Serialize)]
    #[serde(untagged)]
    enum Summary<'a> {
        Named(&'a RepoSummary),
        Compact(crate::agent_wire::Compact<&'a RepoSummary>),
    }
    Ok(to_raw(&Opened {
        preferences: true,
        verified_cleanup: true,
        checked_editor: true,
        verified_export: true,
        packed_lines: true,
        graph_wire: Some(crate::graph_wire::WIRE_VERSION),
        lane,
        summary: if compact {
            Summary::Compact(crate::agent_wire::Compact(&summary))
        } else {
            Summary::Named(&summary)
        },
    }))
}

pub fn serve_agent(
    state: &AppState,
    request: Value,
    call: &agent::Call,
) -> Result<agent::Json, agent::Json> {
    let op = crate::agent_log::call_name(&request);
    crate::agent_log::timed(&op, || serve_request(state, request, call))
}

fn serve_request(
    state: &AppState,
    request: Value,
    call: &agent::Call,
) -> Result<agent::Json, agent::Json> {
    let request: Request = serde_json::from_value(request).map_err(|err| {
        to_raw(&GitError::Internal(format!(
            "not a request of this agent: {err}"
        )))
    })?;
    match request {
        Request::Open { path, compact } => {
            opened(state, state.open_repository(Path::new(&path)), compact)
        }
        Request::OpenSubmodule {
            owner,
            key,
            compact,
        } => opened(state, state.open_submodule(owner, &key), compact),
        Request::OpenWorktree {
            owner,
            path,
            compact,
        } => opened(state, state.open_worktree(owner, &path), compact),
        Request::GraphWindowWire {
            repo,
            generation,
            start,
            count,
        } => answer(Ok(state.graph_window_wire(repo, generation, start, count))),
        Request::Reread { repo, compact } => {
            crate::agent_wire::reply(state.reread_repository(repo), compact)
        }
        Request::ConfigFile { repo, scope } => answer(state.config_file(Some(repo), scope)),
        Request::SaveConfigFile {
            repo,
            scope,
            text,
            crlf,
        } => answer(state.save_config_file(Some(repo), scope, &text, crlf)),
        Request::Close { repo } => answer(Ok(state.close_repository(repo))),
        Request::SafetyLog => answer(Ok(state.safety_log())),
        Request::Clone { request, sign_in } | Request::ShallowClone { request, sign_in } => answer(
            state
                .clone_repository(&request, sign_in.as_ref(), call.stop(), |line| {
                    call.chunk(to_raw(&line));
                })
                .map(|done| git_engine::slash_path(&done)),
        ),
        Request::CheckConnection => answer(Ok(())),
        Request::GitVersion => answer(git_engine::git_version()),
        Request::RemoteBranches { source, sign_in } => {
            answer(state.remote_branches(&source, sign_in.as_ref(), None))
        }
        Request::Pulse { root } => answer(Ok(crate::repo_rows::pulse(Path::new(&root)))),
        Request::SubmoduleOutline { root, parent } => answer(crate::repo_rows::submodule_outline(
            Path::new(&root),
            &parent,
        )),
        Request::PullProbe { root } => {
            answer(state.pull_probe_until(Path::new(&root), Some(call.stop())))
        }
        Request::Scan { root, max_depth } => {
            git_engine::discover::scan_cancellable(
                Path::new(&root),
                &git_engine::discover::ScanOptions { max_depth },
                || call.stop().is_stopped(),
                |found| call.chunk(to_raw(&found)),
            );
            answer(Ok(()))
        }
        Request::Init { path } => answer(
            state
                .init_repository(Path::new(&path))
                .map(|done| git_engine::slash_path(&done)),
        ),
        Request::Trash { repo, paths } => answer(state.move_to_trash(repo, &paths, linux_trash)),
        Request::Overview { repo } => answer(
            state
                .get(repo)
                .map(|open| state.local_overview_of(&open))
                .ok_or_else(|| crate::not_open(repo)),
        ),
        Request::Show { repo } => {
            state.show_repository(repo);
            answer(Ok(()))
        }
        Request::GraphBudget { bytes } => {
            state.set_graph_cache_budget(bytes);
            answer(Ok(()))
        }
        Request::Stream(stream) => stream.run(state, call),
        Request::Undo { repo, id } => answer(match id {
            Some(id) => state.undo_entry(repo, id),
            None => state.undo_last(repo),
        }),
        Request::Repo(repo_call) => {
            tracing::debug!(call = repo_call.name(), "agent call");
            repo_call.run(state, call)
        }
    }
}

pub(crate) fn answer<T: Serialize>(
    result: Result<T, GitError>,
) -> Result<agent::Json, agent::Json> {
    result
        .map(|value| to_raw(&value))
        .map_err(|err| to_raw(&err))
}

pub(crate) fn to_raw(value: &impl Serialize) -> agent::Json {
    serde_json::value::to_raw_value(value).unwrap_or_else(|err| {
        tracing::error!(error = ?err, context = "a reply of the agent");
        serde_json::value::RawValue::NULL.to_owned()
    })
}

pub(crate) fn to_json(value: &impl Serialize) -> Value {
    serde_json::to_value(value).unwrap_or_else(|err| Value::String(err.to_string()))
}

impl AppState {
    pub fn open_repository_on(&self, host: &Host, path: &Path) -> Result<RepoSummary, GitError> {
        self.open_on_with_login(host, path, None)
    }

    pub(crate) fn open_on_with_login(
        &self,
        host: &Host,
        path: &Path,
        sign_in: Option<&crate::SignIn>,
    ) -> Result<RepoSummary, GitError> {
        let began = self.closes_so_far();
        let agent = self.connect_agent(host, sign_in, StartReason::Open)?;
        let request = Request::Open {
            path: host.agent_path(path),
            compact: true,
        };
        self.adopt(&agent, &request, None, began)
    }

    pub(crate) fn open_through(
        &self,
        owner: RepoId,
        remote: &Remote,
        request: &Request,
    ) -> Result<RepoSummary, GitError> {
        let began = self.closes_so_far();
        self.adopt(&remote.agent, request, Some(owner), began)
    }

    pub(crate) fn reread_through(
        &self,
        repo: RepoId,
        remote: &Remote,
        background: bool,
    ) -> Result<RepoSummary, GitError> {
        let remote = if remote.agent.is_gone() {
            &self.reconnect(repo, remote, background)?
        } else {
            remote
        };
        let summary: RepoSummary = remote.ask(
            &Request::Reread {
                repo: remote.id,
                compact: true,
            },
            None,
        )?;
        let root = remote.agent.host.local_path(&summary.root);
        Ok(RepoSummary {
            repo,
            root: git_engine::slash_path(&root),
            ..summary
        })
    }

    fn reconnect(
        &self,
        repo: RepoId,
        remote: &Remote,
        background: bool,
    ) -> Result<Remote, GitError> {
        let root = self.root_of(repo)?;
        let agent = self.connect_agent(
            &remote.agent.host,
            None,
            if background {
                StartReason::Background
            } else {
                StartReason::Open
            },
        )?;
        let opened: Opened = agent.ask(
            &Request::Open {
                path: agent.host.agent_path(&root),
                compact: true,
            },
            None,
        )?;
        let fresh = opened.remote(agent);
        let mut remotes = self.remotes.write();
        let current = remotes
            .get_mut(&repo)
            .ok_or_else(|| crate::not_open(repo))?;
        if !Arc::ptr_eq(&current.agent, &remote.agent) {
            return Ok(current.clone());
        }
        *current = fresh.clone();
        drop(remotes);
        if self.is_shown(repo) {
            fresh.ask::<()>(
                &Request::Show {
                    repo: Some(fresh.id),
                },
                None,
            )?;
        }
        tracing::info!(repo = repo.0, root = %root.display(), "reconnected to the agent");
        Ok(fresh)
    }

    fn adopt(
        &self,
        agent: &Arc<Agent>,
        request: &Request,
        owner: Option<RepoId>,
        began: crate::registry::Opening<'_>,
    ) -> Result<RepoSummary, GitError> {
        let opened: Opened = agent.ask(request, None)?;
        let remote = opened.remote(Arc::clone(agent));
        let Opened { summary, lane, .. } = opened;
        let root = agent.host.local_path(&summary.root);
        let lane = lane.map_or_else(|| root.clone(), |lane| agent.host.local_path(&lane));
        let Some(id) = self.register_remote(root.clone(), summary.name.clone(), owner, lane, began)
        else {
            if let Err(err) = agent.ask::<bool>(&Request::Close { repo: summary.repo }, None) {
                tracing::error!(error = ?err, context = "close in the agent");
            }
            return Err(GitError::InvalidState(format!(
                "{} was closed while it was opening",
                root.display()
            )));
        };
        self.remotes.write().insert(id, remote);
        Ok(RepoSummary {
            repo: id,
            root: git_engine::slash_path(&root),
            ..summary
        })
    }

    #[doc(hidden)]
    #[must_use]
    pub fn agent_process_id(&self, repo: RepoId) -> Option<u32> {
        self.remote(repo).map(|remote| remote.agent.pid)
    }

    #[must_use]
    pub fn is_remote(&self, repo: RepoId) -> bool {
        self.remotes.read().contains_key(&repo)
    }

    /// Windows is ending the session and takes `wsl.exe` and `ssh.exe` down on its own; an
    /// agent gone from now on is not lost (R-1013). `false`: another program refused, the
    /// session goes on.
    pub fn end_of_session(&self, ending: bool) {
        for agent in self.agents.lock().values() {
            agent.leaving.store(ending, Ordering::Release);
        }
    }

    pub(crate) fn budget_on_agents(&self, bytes: usize) {
        let agents: Vec<Arc<Agent>> = self.agents.lock().values().cloned().collect();
        for agent in agents {
            if let Err(err) = agent.ask::<()>(&Request::GraphBudget { bytes }, None) {
                tracing::error!(error = ?err, context = "graph budget in the agent");
            }
        }
    }

    pub(crate) fn show_on_agents(&self, shown: Option<RepoId>) {
        let target = shown.and_then(|repo| self.remote(repo));
        let agents: Vec<Arc<Agent>> = self.agents.lock().values().cloned().collect();
        for agent in agents {
            let repo = target
                .as_ref()
                .filter(|remote| Arc::ptr_eq(&remote.agent, &agent))
                .map(|remote| remote.id);
            if let Err(err) = agent.ask::<()>(&Request::Show { repo }, None) {
                tracing::error!(error = ?err, context = "show in the agent");
            }
        }
    }

    pub(crate) fn remote(&self, repo: RepoId) -> Option<Remote> {
        self.remotes.read().get(&repo).cloned()
    }

    pub(crate) fn forget_remote(&self, repo: RepoId) {
        let Some(remote) = self.remotes.write().remove(&repo) else {
            return;
        };
        if let Err(err) = remote.ask::<bool>(&Request::Close { repo: remote.id }, None) {
            tracing::error!(error = ?err, context = "close in the agent");
        }
    }

    pub(crate) fn clone_through(
        &self,
        host: &Host,
        request: &git_engine::CloneRequest,
        sign_in: Option<&crate::SignIn>,
        stop: &NetworkStop,
        mut on_line: impl FnMut(&str),
    ) -> Result<PathBuf, GitError> {
        let agent = self.agent(host)?;
        let request = git_engine::CloneRequest {
            source: host.source_path(request.source.trim()),
            target: host.agent_path(Path::new(request.target.trim())),
            ..request.clone()
        };
        let sign_in = sign_in
            .filter(|_| !matches!(host, Host::Ssh { .. }))
            .cloned();
        let request = if request.depth.is_some() {
            Request::ShallowClone { request, sign_in }
        } else {
            Request::Clone { request, sign_in }
        };
        let done: String = agent.stream(&request, &|| stop.is_stopped(), &mut |chunk| {
            if let Ok(line) = serde_json::from_str::<String>(chunk.get()) {
                on_line(&line);
            }
        })?;
        Ok(host.local_path(&done))
    }

    pub(crate) fn on_host_of<T: DeserializeOwned>(
        &self,
        root: &Path,
        request: impl FnOnce(String) -> Request,
    ) -> Option<Result<T, GitError>> {
        self.on_host_of_until(root, None, request)
    }

    /// `on_host_of` that `stop` cancels in the agent.
    pub(crate) fn on_host_of_until<T: DeserializeOwned>(
        &self,
        root: &Path,
        stop: Option<&NetworkStop>,
        request: impl FnOnce(String) -> Request,
    ) -> Option<Result<T, GitError>> {
        let host = host_of(root)?;
        let request = request(host.agent_path(root));
        let agent = if matches!(host, Host::Ssh { .. }) {
            self.live_agent(&host)
                .ok_or_else(|| GitError::Unavailable(format!("{} is not connected.", host.label())))
        } else {
            self.connect_agent(&host, None, StartReason::Background)
        };
        Some(agent.and_then(|agent| agent.ask(&request, stop)))
    }

    pub(crate) fn find_repositories_through(
        &self,
        host: &Host,
        root: &Path,
        max_depth: usize,
        cancelled: &dyn Fn() -> bool,
        on_found: &mut dyn FnMut(git_engine::discover::Found) -> bool,
    ) -> Result<(), GitError> {
        let agent = self.agent(host)?;
        let listening = std::cell::Cell::new(true);
        let request = Request::Scan {
            root: host.agent_path(root),
            max_depth,
        };
        agent.stream(
            &request,
            &|| !listening.get() || cancelled(),
            &mut |chunk| match serde_json::from_str::<git_engine::discover::Found>(chunk.get()) {
                Ok(found) if listening.get() => {
                    let path = host.local_path(&found.path.to_string_lossy());
                    listening.set(on_found(git_engine::discover::Found { path, ..found }));
                }
                Ok(_) => {}
                Err(err) => {
                    tracing::error!(error = ?err, context = "repository found by the agent")
                }
            },
        )
    }

    pub(crate) fn remote_branches_through(
        &self,
        host: &Host,
        source: &str,
        sign_in: Option<&crate::SignIn>,
    ) -> Result<git_engine::RemoteBranches, GitError> {
        self.agent(host)?.ask(
            &Request::RemoteBranches {
                source: host.source_path(source.trim()),
                sign_in: sign_in
                    .filter(|_| !matches!(host, Host::Ssh { .. }))
                    .cloned(),
            },
            None,
        )
    }

    pub(crate) fn init_through(&self, host: &Host, path: &Path) -> Result<PathBuf, GitError> {
        let done: String = self.agent(host)?.ask(
            &Request::Init {
                path: host.agent_path(path),
            },
            None,
        )?;
        Ok(host.local_path(&done))
    }

    pub(crate) fn overview_through(
        &self,
        open: &crate::OpenRepo,
        remote: &Remote,
    ) -> crate::RepoOverview {
        match remote.ask::<crate::RepoOverview>(&Request::Overview { repo: remote.id }, None) {
            Ok(row) => crate::RepoOverview {
                repo: open.id,
                name: open.display_name.clone(),
                root: git_engine::slash_path(&open.root),
                ..row
            },
            Err(err) => {
                tracing::error!(error = ?err, context = "repository row in the agent");
                crate::RepoOverview {
                    repo: open.id,
                    name: open.display_name.clone(),
                    root: git_engine::slash_path(&open.root),
                    branch: None,
                    branch_at: None,
                    ahead: 0,
                    behind: 0,
                    dirty: false,
                    missing: true,
                    state: git_engine::RepoState::Clean,
                    sparse: None,
                }
            }
        }
    }

    pub(crate) fn undo_through(
        &self,
        repo: RepoId,
        remote: &Remote,
        id: Option<u32>,
    ) -> Result<crate::SafetyEntry, GitError> {
        let entry: crate::SafetyEntry = remote.ask(
            &Request::Undo {
                repo: remote.id,
                id,
            },
            None,
        )?;
        Ok(crate::SafetyEntry { repo, ..entry })
    }

    pub(crate) fn remote_safety_log(&self) -> Vec<crate::SafetyEntry> {
        let remotes: Vec<(RepoId, Remote)> = self
            .remotes
            .read()
            .iter()
            .map(|(id, remote)| (*id, remote.clone()))
            .collect();
        let mut asked: Vec<Arc<Agent>> = Vec::new();
        let mut entries = Vec::new();
        for (_, remote) in &remotes {
            if asked.iter().any(|agent| Arc::ptr_eq(agent, &remote.agent)) {
                continue;
            }
            asked.push(remote.agent.clone());
            let log: Vec<crate::SafetyEntry> = match remote.ask(&Request::SafetyLog, None) {
                Ok(log) => log,
                Err(err) => {
                    tracing::error!(error = ?err, context = "safety log of an agent");
                    continue;
                }
            };
            entries.extend(log.into_iter().filter_map(|mut entry| {
                let (id, _) = remotes
                    .iter()
                    .find(|(_, r)| Arc::ptr_eq(&r.agent, &remote.agent) && r.id == entry.repo)?;
                entry.repo = *id;
                Some(entry)
            }));
        }
        entries
    }

    pub fn start_agents_of_last_run(&self, file: PathBuf) {
        let distros = self.hosts_used.lock().begin(file);
        std::thread::scope(|scope| {
            for distro in distros {
                scope.spawn(move || {
                    let started = std::time::Instant::now();
                    match self.started_agent(&Host::Wsl { distro }, None, true) {
                        Ok(_) => tracing::info!(
                            elapsed_ms = started.elapsed().as_millis(),
                            "agent of the last run started ahead"
                        ),
                        Err(err) => {
                            tracing::error!(error = ?err, context = "agent of the last run");
                        }
                    }
                });
            }
        });
    }

    fn agent(&self, host: &Host) -> Result<Arc<Agent>, GitError> {
        self.connect_agent(host, None, StartReason::Command)
    }

    fn connect_agent(
        &self,
        host: &Host,
        sign_in: Option<&crate::SignIn>,
        reason: StartReason,
    ) -> Result<Arc<Agent>, GitError> {
        if let Host::Wsl { distro } = host {
            self.hosts_used.lock().remember(distro);
        }
        self.start_for(host, sign_in, reason)
    }

    fn live_agent(&self, host: &Host) -> Option<Arc<Agent>> {
        self.agents
            .lock()
            .get(host)
            .filter(|agent| !agent.is_gone())
            .cloned()
    }

    fn started_agent(
        &self,
        host: &Host,
        sign_in: Option<&crate::SignIn>,
        background: bool,
    ) -> Result<Arc<Agent>, GitError> {
        self.start_for(
            host,
            sign_in,
            if background {
                StartReason::Background
            } else {
                StartReason::Open
            },
        )
    }

    fn recent_start_error(&self, host: &Host) -> Option<GitError> {
        let failures = self.agent_failures.lock();
        let (at, text) = failures.get(host)?;
        (at.elapsed() < START_FAILURE_TTL).then(|| {
            if matches!(host, Host::Wsl { .. }) {
                let _ = self.events.send(crate::AppEvent::Backend {
                    host: host.label(),
                    state: BackendState::Failed,
                });
            }
            GitError::Unavailable(text.clone())
        })
    }

    fn start_for(
        &self,
        host: &Host,
        sign_in: Option<&crate::SignIn>,
        reason: StartReason,
    ) -> Result<Arc<Agent>, GitError> {
        if let Some(agent) = self.live_agent(host) {
            return Ok(agent);
        }
        if reason != StartReason::Open
            && let Some(err) = self.recent_start_error(host)
        {
            return Err(err);
        }
        let gate = Arc::clone(self.agent_starts.lock().entry(host.clone()).or_default());
        let _starting = gate.lock();
        if reason != StartReason::Open
            && let Some(err) = self.recent_start_error(host)
        {
            return Err(err);
        }
        if let Some(agent) = self.live_agent(host) {
            return Ok(agent);
        }
        let sink = Arc::new(crate::agent_events::Sink {
            host: host.clone(),
            remotes: Arc::downgrade(&self.remotes),
            journal: Arc::clone(&self.journal),
            events: self.events.clone(),
            rows: Arc::clone(&self.cached_rows),
        });
        let events = self.events.clone();
        let label = host.label();
        let tell = move |state: BackendState| {
            let _ = events.send(crate::AppEvent::Backend {
                host: label.clone(),
                state,
            });
        };
        tell(BackendState::Starting);
        let lost = tell.clone();
        let (asked, passwords) = (host.clone(), Arc::clone(&self.passwords));
        let host_keys = Arc::clone(&self.host_keys);
        let launch = |login: AgentLogin<'_>| {
            Agent::start(
                host,
                &login,
                move |event| sink.take(event),
                move |question, withdrawn| {
                    crate::agent_events::answer_agent(
                        &asked, &passwords, &host_keys, question, withdrawn,
                    )
                },
                move |reason| lost(BackendState::Lost { reason }),
            )
            .and_then(|agent| {
                if !matches!(host, Host::Loopback(_)) {
                    check_git(host, &agent)?;
                }
                Ok(agent)
            })
        };
        let started = if let Host::Ssh { host: address } = host {
            let previous = self
                .agents
                .lock()
                .get(host)
                .and_then(|agent| agent.key.clone());
            self.signed_in(sign_in, |credential| {
                let selected = credential(&address.repository_url("/"));
                let key = if sign_in.is_some() {
                    selected
                } else {
                    previous.or(selected)
                };
                launch(AgentLogin {
                    key: key.as_ref(),
                    background: reason == StartReason::Background,
                })
            })
        } else {
            launch(AgentLogin::default())
        };
        let agent = Arc::new(started.inspect_err(|err| {
            let text = match err {
                GitError::Command(command) => {
                    format!("{err}\n{}\n{}", command.stdout, command.stderr)
                }
                _ => err.to_string(),
            };
            self.agent_failures
                .lock()
                .insert(host.clone(), (Instant::now(), text));
            tell(BackendState::Failed);
        })?);
        self.agent_failures.lock().remove(host);
        tell(BackendState::Started);
        if let Some(bytes) = self.graph_cache_budget()
            && let Err(err) = agent.ask::<()>(&Request::GraphBudget { bytes }, None)
        {
            tracing::error!(error = ?err, context = "graph budget in the agent");
        }
        self.agents.lock().insert(host.clone(), agent.clone());
        Ok(agent)
    }
}

#[cfg(all(test, not(feature = "loopback")))]
mod wsl_tests {
    use super::*;

    thread_local! {
        static SHELL_HOME: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
    }

    pub(super) fn local_shell() -> Option<Command> {
        SHELL_HOME.with_borrow(|home| {
            let home = home.as_ref()?;
            let shell = if cfg!(windows) {
                crate::terminal::bash_of(crate::desktop::find_git_bash().as_deref())
            } else {
                PathBuf::from("sh")
            };
            let mut command = Command::new(shell);
            command
                .current_dir(home)
                .args(["-c", r#"export HOME=.; exec sh -c "$@""#, "fixture"]);
            Some(command)
        })
    }

    fn shell_agent(protocol: u32) -> Vec<u8> {
        use std::fmt::Write as _;
        let mut frame = Vec::new();
        let hello = agent::write_frame(
            &mut frame,
            &agent::FromAgent::Welcome {
                protocol,
                version: "fixture".into(),
            },
        );
        assert!(hello.is_ok(), "{hello:?}");
        let mut script = String::from("#!/bin/sh\nprintf '");
        for byte in frame {
            assert!(write!(script, "\\{byte:03o}").is_ok());
        }
        script.push_str("'\ncat >/dev/null\n");
        script.into_bytes()
    }

    fn fixture_agent() -> &'static [u8] {
        static SCRIPT: OnceLock<Vec<u8>> = OnceLock::new();
        SCRIPT.get_or_init(|| shell_agent(agent::PROTOCOL))
    }

    #[test]
    fn wsl_installs_a_missing_agent_and_replaces_an_incompatible_one() {
        let home = test_fixtures::tempdir().unwrap();
        let bytes = fixture_agent();
        provide_agent_binary(bytes);
        SHELL_HOME.replace(Some(home.path().to_owned()));
        let installed = home
            .path()
            .join(".cache/cogit/agent")
            .join(agent_dir(bytes))
            .join("cogit-agent");
        let host = Host::Wsl {
            distro: "fixture".into(),
        };
        for missing in [true, false] {
            if missing {
                assert!(!installed.exists());
            } else {
                std::fs::write(&installed, shell_agent(agent::PROTOCOL + 1)).unwrap();
            }
            let agent = Agent::start(
                &host,
                &AgentLogin::default(),
                |_| {},
                |_, _| Value::Null,
                |_| {},
            )
            .unwrap();
            assert_eq!(agent.client.as_ref().unwrap().version(), "fixture");
            assert_eq!(std::fs::read(&installed).unwrap(), bytes);
            let words = Arc::clone(&agent.words);
            drop(agent);
            let deadline = Instant::now() + Duration::from_secs(10);
            while words.lock().exit.is_none() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(words.lock().exit.is_some());
        }
        SHELL_HOME.replace(None);
    }

    #[cfg(windows)]
    #[test]
    fn cr2_old_wsl_agent_cannot_supply_a_stale_read_only_copy() {
        let f = test_fixtures::linear(1).unwrap();
        let state = AppState::new();
        let summary = state.open_repository(f.path()).unwrap();
        let repo = summary.repo;
        let old: Opened = serde_json::from_value(
            serde_json::json!({"summary":summary,"preferences":true,"lane":null}),
        )
        .unwrap();
        let cache = test_fixtures::tempdir().unwrap();
        let oid = f.oid("HEAD").unwrap();
        let copy = cache.path().join(&oid[..12]).join("file0.txt");
        std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
        std::fs::write(&copy, "wrong bytes").unwrap();
        let mut permissions = copy.metadata().unwrap().permissions();
        permissions.set_readonly(true);
        std::fs::set_permissions(&copy, permissions).unwrap();
        let host = Host::Wsl {
            distro: "fixture".into(),
        };
        let stale = host.source_path(&copy.to_string_lossy());
        let (mut requests, output) = std::io::pipe().unwrap();
        let (input, mut replies) = std::io::pipe().unwrap();
        agent::write_frame(
            &mut replies,
            &agent::FromAgent::Welcome {
                protocol: 5,
                version: "legacy".into(),
            },
        )
        .unwrap();
        let client = agent::Client::connect(input, output).unwrap();
        let responder = std::thread::spawn(move || {
            let _: Option<agent::ToAgent> = agent::read_frame(&mut requests).unwrap();
            if let Ok(Some(agent::ToAgent::Call { id, .. })) = agent::read_frame(&mut requests) {
                let _ = agent::write_frame(
                    &mut replies,
                    &agent::FromAgent::Reply {
                        id,
                        outcome: Ok(to_raw(&stale)),
                    },
                );
                return true;
            }
            false
        });
        let remote = old.remote(Arc::new(Agent {
            host,
            key: None,
            pid: 0,
            client: Some(Arc::new(client)),
            leaving: Arc::default(),
            words: Arc::default(),
        }));
        state.remotes.write().insert(repo, remote);
        let result = state.export_read_only(repo, &oid, "file0.txt", cache.path());
        state.remotes.write().remove(&repo);
        assert!(matches!(result,Err(GitError::Unavailable(message)) if message.contains("Update")));
        assert!(!responder.join().unwrap());
    }

    type PendingCall = (
        Arc<agent::Client>,
        std::io::PipeReader,
        std::io::PipeWriter,
        JoinHandle<bool>,
    );

    fn pending_call() -> Result<PendingCall, Box<dyn std::error::Error>> {
        let (mut requests, output) = std::io::pipe()?;
        let (input, mut replies) = std::io::pipe()?;
        agent::write_frame(
            &mut replies,
            &agent::FromAgent::Welcome {
                protocol: agent::PROTOCOL,
                version: "fixture".into(),
            },
        )?;
        let client = Arc::new(agent::Client::connect(input, output)?);
        let waiting = client.clone();
        let caller = std::thread::spawn(move || {
            matches!(
                waiting.call(Value::Null, None),
                Err(agent::AgentError::Gone(_))
            )
        });
        let _: Option<agent::ToAgent> = agent::read_frame(&mut requests)?;
        let _: Option<agent::ToAgent> = agent::read_frame(&mut requests)?;
        Ok((client, requests, replies, caller))
    }

    #[test]
    fn a_pending_probe_gets_its_remaining_polls_after_resume() {
        let (client, mut requests, replies, caller) = pending_call().unwrap();
        let mut polls = 0;
        let before = Instant::now();
        assert!(monitor_connection(
            &Arc::downgrade(&client),
            || {
                polls += 1;
                if polls == 2 {
                    let probe = agent::read_frame(&mut requests).unwrap();
                    assert!(before.elapsed() > Duration::from_nanos(10));
                    assert!(
                        matches!(probe, Some(agent::ToAgent::Call { request, .. }) if request == serde_json::json!(Request::CheckConnection))
                    );
                }
                polls == 3
            },
            Duration::ZERO,
            Duration::from_nanos(10),
            Duration::from_nanos(1),
        ));
        drop(replies);
        assert!(caller.join().unwrap());
    }

    #[test]
    fn a_silent_agent_is_detected_while_the_call_is_still_waiting() {
        let (client, mut requests, replies, caller) = pending_call().unwrap();
        assert!(!monitor_connection(
            &Arc::downgrade(&client),
            || false,
            Duration::ZERO,
            Duration::from_millis(80),
            Duration::from_millis(5)
        ));
        let probe: Option<agent::ToAgent> = agent::read_frame(&mut requests).unwrap();
        assert!(
            matches!(probe, Some(agent::ToAgent::Call { request, .. }) if request == serde_json::json!(Request::CheckConnection))
        );
        drop(replies);
        assert!(caller.join().unwrap());
    }

    #[test]
    fn a_slow_operation_keeps_running_while_the_agent_answers_probes() {
        let (input, send) = std::io::pipe().unwrap();
        let (receive, output) = std::io::pipe().unwrap();
        let (finished, release) = std::sync::mpsc::channel();
        let release = Mutex::new(release);
        let probes = std::sync::atomic::AtomicUsize::new(0);
        std::thread::scope(|scope| {
            let server = scope.spawn(|| {
                agent::serve(
                    input,
                    output,
                    |_| {},
                    |request, _| {
                        if request == serde_json::json!(Request::CheckConnection) {
                            probes.fetch_add(1, Ordering::Relaxed);
                        } else {
                            release.lock().recv_timeout(Duration::from_secs(5)).unwrap();
                        }
                        Ok(to_raw(&()))
                    },
                )
            });
            let client = Arc::new(agent::Client::connect(receive, send).unwrap());
            let caller = client.clone();
            let operation = scope.spawn(move || caller.call(Value::Null, None));
            let started = Instant::now();
            let alive = monitor_connection(
                &Arc::downgrade(&client),
                || {
                    probes.load(Ordering::Relaxed) >= 3
                        || started.elapsed() > Duration::from_secs(4)
                },
                Duration::from_millis(5),
                Duration::from_secs(1),
                Duration::from_millis(5),
            );
            finished.send(()).unwrap();
            assert!(operation.join().unwrap().unwrap().is_ok());
            drop(client);
            server.join().unwrap().unwrap();
            assert!(alive && probes.load(Ordering::Relaxed) >= 3);
        });
    }

    #[test]
    fn disabled_wsl_leaves_local_work_and_background_rows_available() {
        provide_agent_binary(fixture_agent());
        let fixture = test_fixtures::linear(3).unwrap();
        let far = Path::new(r"\\wsl.localhost\Ubuntu\home\repo");
        let state = AppState::new();
        let _counter = COUNTER_TEST.lock();
        let before = WSL_SPAWNS.load(Ordering::Relaxed);
        let repo = state.open_repository(fixture.path()).unwrap().repo;
        let work = || {
            state.refresh_repository(repo, false).unwrap();
            let generation = state.begin_graph();
            state
                .build_graph(
                    repo,
                    &git_engine::CommitQuery::default(),
                    generation,
                    1,
                    |_| true,
                )
                .unwrap();
            assert!(state.graph_window(repo, generation, 0, 3).unwrap().complete);
            assert_eq!(state.overviews().len(), 1);
            assert!(!state.pulse(fixture.path()).missing);
        };
        work();
        assert_eq!(WSL_SPAWNS.load(Ordering::Relaxed), before);
        let reason = state.pull_probe(far).unwrap_err().to_string();
        assert!(reason.contains("WSL: Ubuntu"));
        assert_eq!(WSL_SPAWNS.load(Ordering::Relaxed), before + 1);
        for n in 0..20 {
            let path = far.join(n.to_string());
            let began = Instant::now();
            if n % 2 == 0 {
                assert!(!state.pulse(&path).missing);
            } else {
                assert!(
                    matches!(state.pull_probe(&path), Err(GitError::Unavailable(text)) if text == reason)
                );
            }
            assert!(began.elapsed() < Duration::from_millis(50));
        }
        work();
        assert_eq!(WSL_SPAWNS.load(Ordering::Relaxed), before + 1);
        let start = Instant::now();
        assert!(
            matches!(state.open_repository(far), Err(GitError::Unavailable(text)) if text == reason)
        );
        assert!(start.elapsed() < Duration::from_secs(3));
        assert_eq!(WSL_SPAWNS.load(Ordering::Relaxed), before + 2);
    }

    static COUNTER_TEST: Mutex<()> = Mutex::new(());

    #[test]
    fn failed_prewarm_is_remembered_until_the_host_can_be_tried_again() {
        let _counter = COUNTER_TEST.lock();
        provide_agent_binary(fixture_agent());
        let home = test_fixtures::tempdir().unwrap();
        let file = home.path().join("wsl-used.json");
        std::fs::write(&file, br#"["Ubuntu"]"#).unwrap();
        let state = AppState::new();
        let before = WSL_SPAWNS.load(Ordering::Relaxed);
        let started = Instant::now();
        state.start_agents_of_last_run(file);
        assert!(started.elapsed() < Duration::from_secs(3));
        let root = Path::new(r"\\wsl.localhost\Ubuntu\home\repo");
        let mut events = state.subscribe();
        assert!(!state.pulse(root).missing);
        assert!(matches!(
            events.try_recv(),
            Ok(crate::AppEvent::Backend { host, state: BackendState::Failed }) if host == "WSL: Ubuntu"
        ));
        assert!(
            matches!(state.pull_probe(root), Err(GitError::Unavailable(text)) if text.contains("WSL: Ubuntu"))
        );
        assert_eq!(WSL_SPAWNS.load(Ordering::Relaxed), before + 1);
        let host = Host::of(root).unwrap();
        state.agent_failures.lock().get_mut(&host).unwrap().0 -= START_FAILURE_TTL;
        assert!(state.pull_probe(root).is_err());
        assert_eq!(WSL_SPAWNS.load(Ordering::Relaxed), before + 2);
    }
}
