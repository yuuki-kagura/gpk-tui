#![no_main]

use gpk_tui::git::{graph_rows, CommitInfo, GraphCommit, GraphLaneCell};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if data.is_empty() {
        return;
    }
    let n = 1 + (data[0] as usize % 24);
    let mut commits = Vec::new();
    for i in 0..n {
        let mut parents = Vec::new();
        for k in 0..3 {
            let idx = 1 + i * 3 + k;
            if idx >= data.len() || data[idx] % 4 == 0 {
                continue;
            }
            let p = (data[idx] as usize) % (n + 2);
            let pid = if p < n {
                format!("c{p}")
            } else if p == n {
                format!("c{i}") // self-parent
            } else {
                format!("missing{p}") // shallow/missing parent
            };
            parents.push(pid); // duplicates allowed on purpose
        }
        commits.push(GraphCommit {
            info: CommitInfo {
                id: format!("c{i}"),
                short_id: format!("c{i}"),
                subject: format!("s{i}"),
                parents,
            },
            decorations: Vec::new(),
            is_head: false,
        });
    }
    // Include the commits in reverse (newest-first) as a walk produces.
    commits.reverse();
    let rows = graph_rows(&commits);
    assert_eq!(rows.len(), commits.len());
    for row in &rows {
        let special = row
            .lanes
            .iter()
            .filter(|c| matches!(c, GraphLaneCell::Commit | GraphLaneCell::Merge))
            .count();
        assert_eq!(
            special, 1,
            "row must have exactly one commit cell: {:?}",
            row.lanes
        );
    }
});
