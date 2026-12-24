// clippy.toml's allow-unwrap-in-tests does not reach helpers beside `#[test]` fns.
#![allow(clippy::unwrap_used, clippy::expect_used)]

//! What a progress report of an agent from before the working tree row reads as.

use app_state::GraphProgress;

fn step(total: u32, is_last: bool) -> GraphProgress {
    GraphProgress {
        generation: 1,
        total,
        is_last,
        base: None,
        kept: 0,
    }
}

#[test]
fn legacy_graph_progress_does_not_invent_an_absent_tree() {
    let legacy = serde_json::to_value(step(7, true)).unwrap();
    let report: app_state::GraphReport = serde_json::from_value(legacy.clone()).unwrap();
    assert_eq!(serde_json::to_value(report).unwrap(), legacy);
    let mut current = legacy;
    current["workingTree"] = serde_json::Value::Null;
    let report: app_state::GraphReport = serde_json::from_value(current.clone()).unwrap();
    assert_eq!(serde_json::to_value(report).unwrap(), current);
}
