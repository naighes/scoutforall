//! The `.env` file of a local build (docs/your-own-build.md), read by
//! `build.rs`; apart, for the tests of the core to reach it.

/// The value of `name` in lines of `NAME=value`, with or without quotes;
/// a line that starts with `#` is a comment.
pub fn value_in(file: &str, name: &str) -> Option<String> {
    file.lines()
        .filter_map(|line| line.trim().split_once('='))
        .find(|(key, _)| key.trim() == name)
        .map(|(_, value)| value.trim().trim_matches(['"', '\'']).to_string())
}
