#![no_main]

use gpk_tui::ui::{styled_template, truncate_width};
use libfuzzer_sys::fuzz_target;
use ratatui::style::Style;
use unicode_width::UnicodeWidthStr;

fuzz_target!(|data: &[u8]| {
    let s = String::from_utf8_lossy(data);
    for max in [0usize, 1, 2, 5, 40] {
        let out = truncate_width(&s, max);
        assert!(
            UnicodeWidthStr::width(out.as_str()) <= max,
            "truncate_width({s:?}, {max}) = {out:?} too wide"
        );
        let body = out.strip_suffix('…').unwrap_or(&out);
        assert!(
            s.starts_with(body),
            "truncated output is not a prefix of input"
        );
    }

    let spans = styled_template(
        &s,
        &[
            ("{new}", "NN".to_string(), Style::default()),
            ("{base}", "BB".to_string(), Style::default()),
            ("{base_tip}", "TT".to_string(), Style::default()),
            ("{source}", "SS".to_string(), Style::default()),
        ],
    );
    let joined: String = spans.iter().map(|sp| sp.content.as_ref()).collect();
    for (token, value) in [
        ("{new}", "NN"),
        ("{base}", "BB"),
        ("{base_tip}", "TT"),
        ("{source}", "SS"),
    ] {
        if s.contains(token) {
            assert!(joined.contains(value), "token {token} was not substituted");
            assert!(
                !joined.contains(token),
                "token {token} survived substitution"
            );
        }
    }
});
