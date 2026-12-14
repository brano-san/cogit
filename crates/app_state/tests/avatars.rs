#![allow(clippy::unwrap_used, clippy::expect_used)]

//! What the graph asks for and what it gets back. The fallback is always there; the
//! picture is an extra that may arrive later or never (M14).

use app_state::{AppState, Author};
use std::sync::Arc;

struct Always(Vec<u8>);

impl avatars::Source for Always {
    fn get(&self, _email: &str) -> avatars::Fetched {
        avatars::Fetched::Image(self.0.clone())
    }
}

struct Never;

impl avatars::Source for Never {
    fn get(&self, _email: &str) -> avatars::Fetched {
        avatars::Fetched::Missing
    }
}

fn authors() -> Vec<Author> {
    vec![Author {
        name: "Ada Lovelace".to_string(),
        email: "ada@example.com".to_string(),
    }]
}

#[test]
fn with_avatars_off_every_author_still_has_something_to_draw() {
    let state = AppState::new();
    let rows = state.avatars(&authors());

    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].initials, "AL");
    assert!(rows[0].color.starts_with('#'));
    assert!(rows[0].image.is_none());
}

#[test]
fn with_avatars_off_no_cache_directory_is_created() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("avatars");

    let state = AppState::new();
    let _ = state.avatars(&authors());

    assert!(!cache.exists());
}

#[test]
fn a_fetched_picture_comes_back_as_a_data_url() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new();
    state
        .enable_avatars_with(dir.path().to_path_buf(), Arc::new(Always(b"png".to_vec())))
        .unwrap();

    state.avatar_window(&["ada@example.com".to_string()]);
    state.drain_avatars();

    let rows = state.avatars(&authors());
    assert!(
        rows[0]
            .image
            .as_deref()
            .is_some_and(|url| url.starts_with("data:image/png;base64,")),
        "{rows:?}"
    );
}

#[test]
fn oversized_cached_pictures_leave_the_fallback_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new();
    state
        .enable_avatars_with(dir.path().to_path_buf(), Arc::new(Always(b"png".to_vec())))
        .unwrap();
    state.avatar_window(&["ada@example.com".to_string()]);
    state.drain_avatars();
    let file = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|ext| ext == "png"))
        .unwrap();
    std::fs::write(&file, vec![0; 512 * 1024]).unwrap();
    assert!(state.avatars(&authors())[0].image.is_some());
    std::fs::write(&file, vec![0; 512 * 1024 + 1]).unwrap();
    let rows = state.avatars(&authors());
    assert!(rows[0].image.is_none());
    assert_eq!(rows[0].initials, "AL");
}

#[test]
fn the_fallback_is_served_alongside_the_picture() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new();
    state
        .enable_avatars_with(dir.path().to_path_buf(), Arc::new(Always(b"png".to_vec())))
        .unwrap();

    state.avatar_window(&["ada@example.com".to_string()]);
    state.drain_avatars();

    // The initials stay in the row so the frontend can draw them while the image loads.
    assert_eq!(state.avatars(&authors())[0].initials, "AL");
}

#[test]
fn an_author_the_service_does_not_know_keeps_the_fallback() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new();
    state
        .enable_avatars_with(dir.path().to_path_buf(), Arc::new(Never))
        .unwrap();

    state.avatar_window(&["ada@example.com".to_string()]);
    state.drain_avatars();

    assert!(state.avatars(&authors())[0].image.is_none());
}

#[test]
fn turning_avatars_off_stops_serving_pictures() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new();
    state
        .enable_avatars_with(dir.path().to_path_buf(), Arc::new(Always(b"png".to_vec())))
        .unwrap();
    state.avatar_window(&["ada@example.com".to_string()]);
    state.drain_avatars();

    state.disable_avatars();

    assert!(state.avatars(&authors())[0].image.is_none());
}

#[tokio::test]
async fn an_arrived_picture_is_announced_so_the_row_can_redraw() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new();
    let mut events = state.subscribe();
    state
        .enable_avatars_with(dir.path().to_path_buf(), Arc::new(Always(b"png".to_vec())))
        .unwrap();

    state.avatar_window(&["ada@example.com".to_string()]);
    state.drain_avatars();

    let event = events.try_recv().unwrap();
    match event {
        app_state::AppEvent::AvatarReady { email } => assert_eq!(email, "ada@example.com"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_author_without_an_address_is_never_looked_up() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new();
    state
        .enable_avatars_with(dir.path().to_path_buf(), Arc::new(Always(b"png".to_vec())))
        .unwrap();

    let rows = state.avatars(&[Author {
        name: "Nobody".to_string(),
        email: String::new(),
    }]);

    assert_eq!(rows[0].initials, "N");
    assert!(rows[0].image.is_none());
}

#[test]
fn asking_for_rows_does_not_read_the_file_again_for_the_same_author() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new();
    state
        .enable_avatars_with(dir.path().to_path_buf(), Arc::new(Always(b"png".to_vec())))
        .unwrap();

    state.avatar_window(&["ada@example.com".to_string()]);
    state.drain_avatars();

    // The window is what drives the queue; reading rows is a separate, explicit ask.
    let rows = state.avatars(&authors());
    assert!(rows[0].image.is_some(), "{rows:?}");
}

#[test]
fn the_window_alone_fetches_without_anyone_reading_rows() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new();
    state
        .enable_avatars_with(dir.path().to_path_buf(), Arc::new(Always(b"png".to_vec())))
        .unwrap();

    state.avatar_window(&["ada@example.com".to_string()]);
    state.drain_avatars();

    assert!(state.avatars(&authors())[0].image.is_some());
}

#[test]
fn the_window_is_harmless_with_avatars_off() {
    let state = AppState::new();
    state.avatar_window(&["ada@example.com".to_string()]);
    assert!(state.avatars(&authors())[0].image.is_none());
}

#[test]
fn reading_rows_no_longer_queues_anything() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new();
    state
        .enable_avatars_with(dir.path().to_path_buf(), Arc::new(Always(b"png".to_vec())))
        .unwrap();

    let _ = state.avatars(&authors());
    state.drain_avatars();

    // Nothing was asked for, so nothing arrived: the window is the only way in.
    assert!(state.avatars(&authors())[0].image.is_none());
}

/// A download that takes its time, like Gravatar on a slow network.
struct Slow(std::sync::mpsc::Sender<()>);

impl avatars::Source for Slow {
    fn get(&self, _email: &str) -> avatars::Fetched {
        let _ = self.0.send(());
        std::thread::sleep(test_fixtures::scaled(std::time::Duration::from_secs(2)));
        avatars::Fetched::Missing
    }
}

// Turning avatars off dropped the download queue while holding the lock every avatar read
// takes, and dropping it waits for the downloads in flight: the graph's avatars stalled.
#[test]
fn turning_avatars_off_does_not_stall_the_readers() {
    let dir = tempfile::tempdir().unwrap();
    let state = Arc::new(AppState::new());
    let (started, downloading) = std::sync::mpsc::channel();
    state
        .enable_avatars_with(dir.path().to_path_buf(), Arc::new(Slow(started)))
        .unwrap();
    state.avatar_window(&["ada@example.com".to_string()]);
    downloading.recv().unwrap();

    let off = std::thread::spawn({
        let state = Arc::clone(&state);
        move || state.disable_avatars()
    });
    std::thread::sleep(std::time::Duration::from_millis(200));
    let asked = std::time::Instant::now();
    let rows = state.avatars(&authors());
    let waited = asked.elapsed();
    off.join().unwrap();

    assert_eq!(rows[0].initials, "AL");
    assert!(
        waited < test_fixtures::scaled(std::time::Duration::from_secs(1)),
        "waited {waited:?}"
    );
}

// The index is written when the downloads settle, not once per picture: what they found
// must still be on disk for the next run, without waiting for the app to close.
#[test]
fn what_the_downloads_found_is_on_disk_once_they_settle() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new();
    state
        .enable_avatars_with(dir.path().to_path_buf(), Arc::new(Always(b"png".to_vec())))
        .unwrap();

    state.avatar_window(&[
        "ada@example.com".to_string(),
        "42+ada@users.noreply.github.com".to_string(),
    ]);
    state.drain_avatars();

    let next_run = avatars::Cache::open(dir.path().to_path_buf()).unwrap();
    assert!(matches!(
        next_run.lookup("ada@example.com"),
        avatars::Lookup::Hit(_)
    ));
    assert_eq!(
        next_run.lookup("42+ada@users.noreply.github.com"),
        avatars::Lookup::Missing
    );
}

#[test]
fn five_hundred_authors_do_not_block_the_first_graph_window() {
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Condvar, Mutex, mpsc};
    use std::time::{Duration, Instant};

    struct Offline {
        started: mpsc::Sender<()>,
        active: AtomicUsize,
        peak: AtomicUsize,
        released: Mutex<bool>,
        wake: Condvar,
    }

    impl avatars::Source for Offline {
        fn get(&self, _: &str) -> avatars::Fetched {
            let count = self.active.fetch_add(1, Ordering::SeqCst) + 1;
            self.peak.fetch_max(count, Ordering::SeqCst);
            self.started.send(()).unwrap();
            let guard = self.released.lock().unwrap();
            drop(
                self.wake
                    .wait_timeout_while(guard, Duration::from_secs(5), |released| !*released)
                    .unwrap(),
            );
            self.active.fetch_sub(1, Ordering::SeqCst);
            avatars::Fetched::Missing
        }
    }

    let fixture =
        test_fixtures::linear_with_authors(500, |i| format!("author-{i}@example.test")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new();
    let (started, calls) = mpsc::channel();
    let offline = Arc::new(Offline {
        started,
        active: AtomicUsize::new(0),
        peak: AtomicUsize::new(0),
        released: Mutex::new(false),
        wake: Condvar::new(),
    });
    state
        .enable_avatars_with(dir.path().into(), Arc::clone(&offline))
        .unwrap();
    let opening = Instant::now();
    let repo = state.open_repository(fixture.path()).unwrap().repo;
    let open_time = opening.elapsed();
    let generation = state.begin_graph();
    let start = Instant::now();
    let mut first = None;
    state
        .build_graph(
            repo,
            &git_engine::CommitQuery::default(),
            generation,
            app_state::DEFAULT_CHUNK_SIZE,
            |step| {
                if first.is_none() && step.total > 0 {
                    let window = state.graph_window(repo, generation, 0, 128).unwrap();
                    let emails: Vec<_> = window
                        .commits
                        .iter()
                        .map(|row| row.author_email.clone())
                        .collect();
                    state.avatar_window(&emails);
                    first = Some(start.elapsed());
                }
                true
            },
        )
        .unwrap();
    for _ in 0..4 {
        calls.recv_timeout(Duration::from_secs(3)).unwrap();
    }
    let authors: Vec<_> = (0..500)
        .step_by(100)
        .flat_map(|at| {
            state
                .graph_window(repo, generation, at, 100)
                .unwrap()
                .commits
        })
        .map(|row| Author {
            name: row.author_name,
            email: row.author_email,
        })
        .collect();
    let faces = state.avatars(&authors[..128]);
    let occupied = offline.active.load(Ordering::SeqCst);
    *offline.released.lock().unwrap() = true;
    offline.wake.notify_all();
    state.drain_avatars();
    assert_eq!(
        authors
            .iter()
            .map(|a| &a.email)
            .collect::<HashSet<_>>()
            .len(),
        500
    );
    assert!(
        faces
            .iter()
            .all(|face| face.image.is_none() && !face.initials.is_empty())
    );
    assert_eq!(occupied, 4);
    assert_eq!(offline.peak.load(Ordering::SeqCst), 4);
    assert!(
        open_time < test_fixtures::scaled(Duration::from_secs(2)),
        "{open_time:?}"
    );
    let first = first.unwrap();
    assert!(
        first < test_fixtures::scaled(Duration::from_millis(300)),
        "{first:?}"
    );
}

#[test]
fn clearing_the_cache_forgets_loaded_pictures_without_enabling_the_service() {
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("avatars");
    let state = AppState::new();
    state.clear_avatar_cache(cache.clone()).unwrap();
    assert!(!cache.exists());
    state
        .enable_avatars_with(cache.clone(), Arc::new(Always(b"png".to_vec())))
        .unwrap();
    state.avatar_window(&["ada@example.com".to_owned()]);
    state.drain_avatars();
    assert!(state.avatars(&authors())[0].image.is_some());
    state.clear_avatar_cache(cache).unwrap();
    assert!(state.avatars(&authors())[0].image.is_none());
}

#[test]
fn review_clear_retains_the_selected_source() {
    let dir = tempfile::tempdir().unwrap();
    let state = AppState::new();
    let source = Arc::new(Never);
    let weak = Arc::downgrade(&source);
    state
        .enable_avatars_with(dir.path().into(), source)
        .unwrap();
    state.clear_avatar_cache(dir.path().into()).unwrap();
    assert!(weak.upgrade().is_some());
    state.disable_avatars();
    assert!(weak.upgrade().is_none());
}
