#![allow(unsafe_code)]

use git_engine::{OriginKind, OriginQuery, RepoHandle};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

struct Counting;

thread_local! {
    static SIZE: Cell<usize> = const { Cell::new(0) };
    static COUNT: Cell<usize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if SIZE.get() == layout.size() {
            COUNT.set(COUNT.get() + 1);
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

#[test]
#[ignore]
fn copy_keeps_only_the_matched_lines() {
    let fixture = test_fixtures::linear(1).unwrap();
    let block = "function first(value)\nreturn value.increment()\nend function\n";
    let padding = format!("{}\n", "z".repeat(257)).repeat(1000);
    fixture
        .write_file("source", &format!("{padding}{block}"))
        .unwrap();
    fixture.git(&["add", "source"]).unwrap();
    fixture.commit_staged(2, "donor").unwrap();
    fixture.write_file("target", block).unwrap();
    fixture.git(&["add", "target"]).unwrap();
    let commit = fixture.commit_staged(3, "copy").unwrap();
    let repo = RepoHandle::open(fixture.path()).unwrap();
    let query = OriginQuery {
        commit,
        path: "target".into(),
        from: 1,
        to: 3,
        line: 2,
        previous: None,
    };
    COUNT.set(0);
    SIZE.set(257);
    let report = repo.origin_candidates(&query, &|| false).unwrap().unwrap();
    SIZE.set(0);
    let hit = report
        .candidates
        .iter()
        .find(|c| c.kind == OriginKind::Copied)
        .unwrap();
    assert_eq!((hit.from, hit.to), (1001, 1003));
    assert_eq!(hit.source[0].text, "function first(value)");
    assert_eq!(COUNT.get(), 1000);
}
