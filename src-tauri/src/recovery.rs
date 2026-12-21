use std::sync::{Arc, Weak};

#[derive(Default)]
pub struct Controller {
    active: parking_lot::Mutex<Weak<()>>,
}

pub struct Permit {
    controller: Weak<Controller>,
    generation: Arc<()>,
}

impl Controller {
    pub fn reserve(self: &Arc<Self>, exit: bool) -> Option<Permit> {
        let mut active = self.active.lock();
        if !exit && active.strong_count() != 0 {
            return None;
        }
        let generation = Arc::new(());
        *active = Arc::downgrade(&generation);
        Some(Permit {
            controller: Arc::downgrade(self),
            generation,
        })
    }
}

impl Permit {
    pub fn current(&self) -> bool {
        self.controller.upgrade().is_some_and(|controller| {
            controller
                .active
                .lock()
                .ptr_eq(&Arc::downgrade(&self.generation))
        })
    }
}

#[test]
fn repeated_hangs_share_one_answer() {
    let controller = Arc::new(Controller::default());
    let first = controller.reserve(false).unwrap();
    assert!(controller.reserve(false).is_none());
    drop(first);
    let stale = controller.reserve(false).unwrap();
    let exit = controller.reserve(true).unwrap();
    assert!(!stale.current());
    drop(stale);
    assert!(exit.current());
    drop(exit);
    let wait = controller.reserve(false).unwrap();
    drop(controller);
    assert!(!wait.current());
}

#[test]
fn queued_recovery_expires_on_renderer_exit() {
    let controller = Arc::new(Controller::default());
    let old = controller.reserve(true).unwrap();
    let new = controller.reserve(true).unwrap();
    assert!(!old.current());
    assert!(new.current());
}
