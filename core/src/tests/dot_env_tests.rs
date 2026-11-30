//! The `.env` of a local build, as `build.rs` reads it.

#[path = "../../dot_env.rs"]
mod dot_env;

#[cfg(test)]
mod tests {
    use super::dot_env::value_in;

    const FILE: &str = r#"
# from the variables of the repository
SCOUT4ALL_REPOSITORY_URL="https://example.org/scout"
  SCOUT4ALL_WEBSITE = 'example.org'
SCOUT4ALL_SUPPORT_EMAIL=help@example.org
SCOUT4ALL_PRIVACY_URL=https://example.org/privacy?lang=it
SCOUT4ALL_DATA_CONTROLLER=
#ANALYTICS_UPLOAD_URL="https://example.org/upload"
"#;

    #[test]
    fn a_value_is_read_with_or_without_quotes_and_spaces() {
        let value = |name| value_in(FILE, name);
        assert_eq!(
            value("SCOUT4ALL_REPOSITORY_URL").as_deref(),
            Some("https://example.org/scout")
        );
        assert_eq!(value("SCOUT4ALL_WEBSITE").as_deref(), Some("example.org"));
        assert_eq!(
            value("SCOUT4ALL_SUPPORT_EMAIL").as_deref(),
            Some("help@example.org")
        );
        // only the first `=` divides
        assert_eq!(
            value("SCOUT4ALL_PRIVACY_URL").as_deref(),
            Some("https://example.org/privacy?lang=it")
        );
    }

    #[test]
    fn an_empty_value_is_a_value_a_comment_is_none() {
        assert_eq!(
            value_in(FILE, "SCOUT4ALL_DATA_CONTROLLER").as_deref(),
            Some("")
        );
        assert_eq!(value_in(FILE, "ANALYTICS_UPLOAD_URL"), None);
        assert_eq!(value_in(FILE, "SCOUT4ALL_REPORTS_EMAIL"), None);
        assert_eq!(value_in("", "SCOUT4ALL_WEBSITE"), None);
    }
}
