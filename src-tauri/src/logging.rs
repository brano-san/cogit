use app_state::logging::{SessionLog, log_filter, read_log_level, start_label};
use std::path::{Path, PathBuf};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::EnvFilter;

/// The writer's guard, held until the last line of the run. `App::run` ends the process
/// with `process::exit`, which drops no managed state: without an explicit `finish` the
/// queue still waiting in the writer thread — `cogit stopped` among it — raced the exit.
#[derive(Debug)]
pub struct LogGuard(parking_lot::Mutex<Option<WorkerGuard>>);

impl LogGuard {
    pub fn new(guard: WorkerGuard) -> Self {
        Self(parking_lot::Mutex::new(Some(guard)))
    }

    /// Flushes what is queued and waits for the writer; nothing logged after this is kept.
    pub fn finish(&self) {
        drop(self.0.lock().take());
    }
}

/// A panic in a windowed process has nowhere to go: there is no console for stderr, and
/// the non-blocking writer loses whatever it still holds when the process dies. Its own
/// file, written and flushed inline, survives an abort.
pub fn install_panic_hook(log_dir: &Path) {
    let path: PathBuf = log_dir.join("panic.log");
    let previous = std::panic::take_hook();

    std::panic::set_hook(Box::new(move |info| {
        let backtrace = std::backtrace::Backtrace::force_capture().to_string();
        let mut frames = Vec::new();
        backtrace::trace(|frame| {
            let base = frame.module_base_address().map_or(0, |base| base as usize);
            frames.push((frame.ip() as usize, base));
            true
        });
        let modules = module_files(&frames);
        let thread = std::thread::current();
        let report = app_state::logging::panic_report(&app_state::logging::PanicContext {
            at: &app_state::logging::utc_now(),
            version: env!("CARGO_PKG_VERSION"),
            thread: thread.name().unwrap_or("unnamed"),
            message: &info.to_string(),
            backtrace: &backtrace,
            frames: &frames,
            modules: &modules,
        });
        write_panic(&path, &report);
        tracing::error!(panic = %info, "panic");
        previous(info);
    }));
}

/// SAFETY: a base taken from a live frame is a loaded module's `HMODULE`; the buffer is ours.
#[cfg(windows)]
#[allow(unsafe_code)]
fn module_files(frames: &[(usize, usize)]) -> Vec<(usize, String)> {
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::System::LibraryLoader::GetModuleFileNameW;
    let mut bases: Vec<usize> = frames
        .iter()
        .map(|&(_, base)| base)
        .filter(|&base| base != 0)
        .collect();
    bases.sort_unstable();
    bases.dedup();
    bases
        .into_iter()
        .filter_map(|base| {
            let mut name = [0u16; 512];
            let len =
                unsafe { GetModuleFileNameW(Some(HMODULE(base as *mut _)), &mut name) } as usize;
            (len > 0).then(|| (base, String::from_utf16_lossy(&name[..len])))
        })
        .collect()
}

#[cfg(not(windows))]
fn module_files(_: &[(usize, usize)]) -> Vec<(usize, String)> {
    Vec::new()
}

fn write_panic(path: &Path, report: &str) {
    use std::io::Write as _;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = write!(file, "{report}");
        let _ = file.flush();
    }
}

/// The returned guard must outlive the process or the tail of the log is lost. The path
/// is this run's first file, which the About window names and Open log reveals.
pub fn init(log_dir: &Path, config_dir: &Path) -> anyhow::Result<(WorkerGuard, PathBuf)> {
    let log = SessionLog::start(log_dir, &start_label())?;
    let path = log.path();
    let (writer, guard) = tracing_appender::non_blocking(log);

    // `RUST_LOG` wins: a developer overriding the level should not have to open the app.
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(log_filter(read_log_level(config_dir).as_deref())))
        .add_directive("ureq=off".parse()?)
        .add_directive("ureq_proto=off".parse()?);

    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(writer)
        .with_ansi(false)
        .with_target(true)
        .init();

    Ok((guard, path))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_panic_leaves_its_time_version_thread_and_offsets() {
        let dir = tempfile::tempdir().unwrap();
        let before = std::panic::take_hook();
        super::install_panic_hook(dir.path());
        let _ = std::thread::Builder::new()
            .name("doomed".into())
            .spawn(|| panic!("on purpose"))
            .unwrap()
            .join();
        let _ours = std::panic::take_hook();
        std::panic::set_hook(before);
        let text = std::fs::read_to_string(dir.path().join("panic.log")).unwrap();
        assert!(text.starts_with("--- 20"), "{text}");
        assert!(
            text.contains(concat!(
                " cogit ",
                env!("CARGO_PKG_VERSION"),
                ", thread doomed\n"
            )),
            "{text}"
        );
        assert!(text.contains("on purpose"), "{text}");
        let exe = std::env::current_exe().unwrap();
        let exe = exe.file_name().unwrap().to_string_lossy();
        if cfg!(windows) {
            assert!(text.contains(&format!("{exe}+0x")), "{text}");
        }
    }
}
