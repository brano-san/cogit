use std::cell::RefCell;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Comparison,
    Status,
    Branches,
    Tags,
    Direct,
    Matcher,
    Predicate,
    Tips,
    Disk,
    Blob,
}

type Observer = Box<dyn Fn(Operation)>;
thread_local! {
    static OBSERVER: RefCell<Option<Observer>> = const { RefCell::new(None) };
}

pub(crate) fn hit(op: Operation) {
    OBSERVER.with_borrow(|observer| {
        if let Some(record) = observer {
            record(op);
        }
    });
}

pub fn observe<T>(record: impl Fn(Operation) + 'static, run: impl FnOnce() -> T) -> T {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            OBSERVER.take();
        }
    }
    assert!(OBSERVER.replace(Some(Box::new(record))).is_none());
    let _reset = Reset;
    run()
}

pub fn trace<T>(run: impl FnOnce() -> T) -> (T, Vec<Operation>) {
    let events = std::rc::Rc::new(RefCell::new(Vec::new()));
    let record = events.clone();
    let result = observe(move |op| record.borrow_mut().push(op), run);
    (result, events.take())
}
