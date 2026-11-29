//! What a build of the app points to, for who builds their own: each value
//! comes from a variable of the environment of the build (never read when the
//! app runs), or is the one of the scout4all project. The services of a
//! server are not here: without their variable there are none
//! (`server_addons`). The variables are listed in the README.

/// The source code, with the license and the releases.
pub const REPOSITORY_URL: &str = or(
    option_env!("SCOUT4ALL_REPOSITORY_URL"),
    "https://github.com/naighes/scoutforall",
);

/// The privacy notice, the text of DATA-PRIVACY.
pub const PRIVACY_URL: &str = or(
    option_env!("SCOUT4ALL_PRIVACY_URL"),
    "https://scout4all.com/privacy/",
);

/// Whom the users write to, in the terms.
pub const SUPPORT_EMAIL: &str = or(
    option_env!("SCOUT4ALL_SUPPORT_EMAIL"),
    "support@scout4all.com",
);

/// Where the reports of problems are sent by e-mail: it opens an issue on
/// the tracker of the project.
pub const REPORTS_EMAIL: &str = or(
    option_env!("SCOUT4ALL_REPORTS_EMAIL"),
    "scout4all-0fd59357fbe3@intake.linear.app",
);

/// Who answers for the data, in the terms.
pub const DATA_CONTROLLER: &str = or(option_env!("SCOUT4ALL_DATA_CONTROLLER"), "Nicola Baldi");

/// The site, at the foot of the printed reports.
pub const WEBSITE: &str = or(option_env!("SCOUT4ALL_WEBSITE"), "scout4all.com");

/// A variable left empty, as the CI does with those not set, is not set.
const fn or(built: Option<&'static str>, ours: &'static str) -> &'static str {
    match built {
        Some(value) if !value.is_empty() => value,
        _ => ours,
    }
}

/// A text of the labels with the values of the build in its places.
pub fn filled(text: &str) -> String {
    text.replace("{repository}", REPOSITORY_URL)
        .replace("{email}", SUPPORT_EMAIL)
        .replace("{controller}", DATA_CONTROLLER)
}

/// The owner and the name of a repository on GitHub, `None` anywhere else.
pub fn github_repository(url: &str) -> Option<(&str, &str)> {
    let path = url.strip_prefix("https://github.com/")?;
    let path = path.trim_end_matches('/').trim_end_matches(".git");
    path.split_once('/')
        .filter(|(owner, name)| !owner.is_empty() && !name.is_empty() && !name.contains('/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_variable_missing_or_empty_leaves_ours() {
        assert_eq!(or(None, "ours"), "ours");
        assert_eq!(or(Some(""), "ours"), "ours");
        assert_eq!(or(Some("theirs"), "ours"), "theirs");
    }

    #[test]
    fn only_a_repository_on_github_has_an_owner_and_a_name() {
        let theirs = Some(("them", "scout"));
        assert_eq!(github_repository("https://github.com/them/scout"), theirs);
        assert_eq!(github_repository("https://github.com/them/scout/"), theirs);
        assert_eq!(
            github_repository("https://github.com/them/scout.git"),
            theirs
        );
        assert_eq!(github_repository("https://gitlab.com/them/scout"), None);
        assert_eq!(github_repository("https://github.com/them"), None);
        assert_eq!(github_repository("https://github.com/them/scout/x"), None);
    }

    #[test]
    fn the_terms_of_every_language_leave_no_place_empty() {
        use crate::{localization::labels, shapes::enums::LanguageEnum};
        for language in LanguageEnum::ALL {
            let l = labels(language);
            let texts = [l.terms_upload, l.terms_full].map(filled);
            assert!(texts.iter().all(|t| !t.contains('{')), "{language}");
            assert!(texts[0].contains(DATA_CONTROLLER), "{language}");
            assert!(texts[1].contains(SUPPORT_EMAIL), "{language}");
        }
    }
}
