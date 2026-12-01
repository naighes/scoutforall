//! What a build of the app points to. Each value comes from a variable of the
//! environment of the build (never read when the app runs) and is empty
//! without it: the app then shows nothing in its place. None is built in, who
//! builds the app sets their own (docs/your-own-build.md). The services of a
//! server are not here: see `server_addons`.

use crate::localization::Labels;

/// The source code, with the license and the releases.
pub const REPOSITORY_URL: &str = built(option_env!("SCOUT4ALL_REPOSITORY_URL"));

/// The privacy notice.
pub const PRIVACY_URL: &str = built(option_env!("SCOUT4ALL_PRIVACY_URL"));

/// Whom the users write to, in the terms.
pub const SUPPORT_EMAIL: &str = built(option_env!("SCOUT4ALL_SUPPORT_EMAIL"));

/// Where the reports of problems are sent by e-mail.
pub const REPORTS_EMAIL: &str = built(option_env!("SCOUT4ALL_REPORTS_EMAIL"));

/// Who answers for the data, in the terms.
pub const DATA_CONTROLLER: &str = built(option_env!("SCOUT4ALL_DATA_CONTROLLER"));

/// The site, at the foot of the printed reports.
pub const WEBSITE: &str = built(option_env!("SCOUT4ALL_WEBSITE"));

const fn built(variable: Option<&'static str>) -> &'static str {
    match variable {
        Some(value) => value,
        None => "",
    }
}

/// The values the terms of use name; an empty one leaves its sentence out.
#[derive(Debug, Clone, Copy)]
pub struct Contacts<'a> {
    pub repository: &'a str,
    pub email: &'a str,
    pub controller: &'a str,
}

/// Those of this build.
pub const CONTACTS: Contacts<'static> = Contacts {
    repository: REPOSITORY_URL,
    email: SUPPORT_EMAIL,
    controller: DATA_CONTROLLER,
};

/// The terms of use, a paragraph each. Without `statistics`, in an app with
/// no server for them, nothing about sending them, about who answers for
/// what is sent, nor about the notice of the data.
pub fn terms(labels: &Labels, contacts: Contacts, statistics: bool) -> Vec<String> {
    let sentence = |text: &str, place: &str, value: &str| match value {
        "" => String::new(),
        value => text.replace(place, value),
    };
    let upload = statistics.then(|| {
        let controller = sentence(labels.terms_controller, "{controller}", contacts.controller);
        labels
            .terms_upload
            .replace("{controller_sentence}", &controller)
    });
    let texts = match statistics {
        true => labels.terms_full,
        false => labels.terms_full_license,
    };
    let full = [
        sentence(texts, "{repository}", contacts.repository),
        sentence(labels.terms_contact, "{email}", contacts.email),
    ]
    .concat();
    [
        Some(labels.terms_free.to_string()),
        Some(labels.terms_license.to_string()),
        upload,
        Some(full.trim_end().to_string()),
    ]
    .into_iter()
    .flatten()
    .filter(|paragraph| !paragraph.is_empty())
    .collect()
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
    use crate::{localization::labels, shapes::enums::LanguageEnum};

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
        assert_eq!(github_repository(""), None);
    }

    #[test]
    fn the_terms_of_every_language_name_the_values_of_the_build() {
        let contacts = Contacts {
            repository: "https://example.org/scout",
            email: "help@example.org",
            controller: "Someone",
        };
        for language in LanguageEnum::ALL {
            let paragraphs = terms(labels(language), contacts, true);
            assert_eq!(paragraphs.len(), 4, "{language}");
            assert!(paragraphs.iter().all(|p| !p.contains('{')), "{language}");
            assert!(paragraphs[2].contains(contacts.controller), "{language}");
            assert!(paragraphs[3].contains(contacts.repository), "{language}");
            assert!(paragraphs[3].contains(contacts.email), "{language}");
        }
    }

    #[test]
    fn without_values_the_terms_leave_their_sentences_out() {
        let nothing = Contacts {
            repository: "",
            email: "",
            controller: "",
        };
        for language in LanguageEnum::ALL {
            let l = labels(language);
            let paragraphs = terms(l, nothing, true);
            assert_eq!(paragraphs.len(), 3, "{language}");
            assert!(paragraphs.iter().all(|p| !p.contains('{')), "{language}");
            assert_eq!(
                paragraphs[2],
                l.terms_upload.replace("{controller_sentence}", ""),
                "{language}"
            );
        }
    }

    #[test]
    fn without_a_server_the_terms_tell_nothing_about_the_statistics() {
        let contacts = Contacts {
            repository: "https://example.org/scout",
            email: "help@example.org",
            controller: "Someone",
        };
        for language in LanguageEnum::ALL {
            let l = labels(language);
            let paragraphs = terms(l, contacts, false);
            assert_eq!(paragraphs.len(), 3, "{language}");
            assert_eq!(paragraphs[..2], [l.terms_free, l.terms_license]);
            assert!(paragraphs[2].contains(contacts.repository), "{language}");
            assert!(paragraphs[2].contains(contacts.email), "{language}");
            let told = paragraphs.concat();
            assert!(!told.contains(contacts.controller), "{language}");
            assert!(!told.contains("DATA-PRIVACY"), "{language}");
        }
    }
}
