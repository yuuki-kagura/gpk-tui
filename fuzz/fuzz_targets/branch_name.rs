#![no_main]

use gpk_tui::git::is_valid_branch_name;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let s = String::from_utf8_lossy(data);
    if is_valid_branch_name(&s) {
        // Accepted names must satisfy the core git refname rules; the
        // exact equivalence with `git check-ref-format` is covered by the
        // seeded oracle test in the main suite.
        assert!(!s.is_empty() && s != "@" && !s.starts_with('-'));
        assert!(!s.starts_with('/') && !s.ends_with('/') && !s.ends_with('.'));
        assert!(!s.contains("..") && !s.contains("@{") && !s.contains("//") && !s.contains('\\'));
        assert!(!s
            .chars()
            .any(|c| c.is_control() || matches!(c, ' ' | '~' | '^' | ':' | '?' | '*' | '[')));
        assert!(s
            .split('/')
            .all(|c| !c.is_empty() && !c.starts_with('.') && !c.ends_with(".lock")));
    }
});
