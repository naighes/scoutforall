//! The settings of the app, beside its keys (F2): the language, the
//! country a new team starts with, the statistics sent, the seconds of the
//! video, how the digits choose a player while scouting; the terms of use,
//! the licenses of the parts of others and what the app is, with how to
//! report a problem. Each change is saved
//! as it's made: the language in `config.json` as the TUI keeps it, the
//! rest as the app saves it (`mobile`).

use {
    crate::{
        countries,
        form::{self, Field, Form},
        strings::Strings,
        theme::{self, Colors, SIZE_BODY, SIZE_SMALL, icons::CLOSE},
        ui,
    },
    iced::{
        Element, Length, Task,
        widget::{
            Column, Id, column, container,
            operation::{self, AbsoluteOffset, RelativeOffset},
            row, scrollable, space, text,
        },
    },
    scout4all_core::{
        settings::{LEAD_SECONDS, STEP_SECONDS, VideoSeconds},
        shapes::enums::LanguageEnum,
    },
    scout4all_keys::{KeyCombination, PlayerKeysEnum, key},
    scout4all_mobile::{Licenses, ProjectLinks, Scout4All, Terms},
    std::{path::Path, sync::Arc},
};

// the fields
const LANGUAGE: usize = 0;
const COUNTRY: usize = 1;
const STATISTICS: usize = 2;
const STEP: usize = 3;
const LEAD: usize = 4;
const PLAYER_KEYS: usize = 5;

fn player_keys_name(keys: PlayerKeysEnum, s: &Strings) -> &'static str {
    match keys {
        PlayerKeysEnum::Number => s.player_keys_number,
        PlayerKeysEnum::Role => s.player_keys_role,
    }
}

/// The seconds a field of the video offers, as its menu shows them.
fn seconds_options(bounds: &std::ops::RangeInclusive<u32>) -> Vec<String> {
    bounds.clone().map(|s| format!("{s} s")).collect()
}

/// The seconds chosen in a field offering `bounds`.
fn chosen_seconds(bounds: &std::ops::RangeInclusive<u32>, index: usize) -> u32 {
    bounds
        .start()
        .saturating_add(u32::try_from(index).unwrap_or(u32::MAX))
        .min(*bounds.end())
}

/// Where `seconds` is in the menu of a field offering `bounds`.
fn seconds_index(bounds: &std::ops::RangeInclusive<u32>, seconds: u32) -> usize {
    usize::try_from(seconds.saturating_sub(*bounds.start())).unwrap_or(0)
}

#[derive(Debug, Clone, Copy)]
pub enum Link {
    License,
    Privacy,
    Source,
    Report,
}

#[derive(Debug, Clone)]
pub enum Message {
    Form(form::Message),
    Open(Link),
    Terms,
    Licenses,
    /// the terms or the licenses closed, back to the settings
    Close,
}

/// The text read on its own, as the keys scroll it.
const READING: &str = "reading";
/// What a line of the keys scrolls, and a page: less than the text in
/// sight at the smallest window, a few lines still in view.
const LINE: f32 = 40.0;
const PAGE: f32 = 400.0;

/// How the keys move a text read on its own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scroll {
    By(f32),
    Start,
    End,
}

/// The scroll a key asks of a text read on its own: ↑ ↓ a line, PgUp PgDn
/// a page, Home End to its ends.
pub fn scrolling(ck: KeyCombination) -> Option<Scroll> {
    match ck {
        k if k == key!(up) => Some(Scroll::By(-LINE)),
        k if k == key!(down) => Some(Scroll::By(LINE)),
        k if k == key!(pageup) => Some(Scroll::By(-PAGE)),
        k if k == key!(pagedown) => Some(Scroll::By(PAGE)),
        k if k == key!(home) => Some(Scroll::Start),
        k if k == key!(end) => Some(Scroll::End),
        _ => None,
    }
}

/// The scrollable of the text read on its own.
pub fn reading_id() -> Id {
    Id::new(READING)
}

/// The text read on its own, scrolled.
pub fn scrolled<M: Send + 'static>(scroll: Scroll) -> Task<M> {
    let id = Id::new(READING);
    match scroll {
        Scroll::By(y) => operation::scroll_by(id, AbsoluteOffset { x: 0.0, y }),
        Scroll::Start => operation::snap_to(
            id,
            RelativeOffset {
                x: None,
                y: Some(0.0),
            },
        ),
        Scroll::End => operation::snap_to_end(id),
    }
}

/// A text read on its own over the settings, closed with Esc or its button.
#[derive(Debug, Clone)]
pub enum Reading {
    Terms(Terms),
    Licenses(Licenses),
}

/// The languages, each in its own words, after the flag of where it's
/// spoken (Brazilian Portuguese).
fn language_name(language: LanguageEnum) -> &'static str {
    match language {
        LanguageEnum::En => "🇬🇧  English",
        LanguageEnum::It => "🇮🇹  Italiano",
        LanguageEnum::Pt => "🇧🇷  Português",
        LanguageEnum::Pl => "🇵🇱  Polski",
        LanguageEnum::Ja => "🇯🇵  日本語",
    }
}

/// What helps to reproduce a problem, at the end of a report.
fn device() -> String {
    format!(
        "scout4all {} · {} {}",
        scout4all_mobile::version(),
        std::env::consts::OS,
        std::env::consts::ARCH
    )
}

/// The text as a URL takes it: the letters and digits as they are, the
/// rest as bytes.
fn encoded(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(b).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// An e-mail ready to send to `to`.
pub fn report_url(s: &Strings, to: &str) -> String {
    let subject = format!(
        "scout4all {}: {}",
        scout4all_mobile::version(),
        s.report_title
    );
    let body = ui::fill(s.report_body, &[device()]);
    format!(
        "mailto:{to}?subject={}&body={}",
        encoded(&subject),
        encoded(&body)
    )
}

/// Writes the language in `config.json`, as the TUI keeps it.
fn save_language(dir: &Path, language: LanguageEnum) -> Result<(), String> {
    // the code, as serde writes it and the TUI reads it
    crate::settings::merge(dir, serde_json::json!({ "language": language }), language)
}

/// Writes how the digits choose a player in `config.json`, with the keys.
fn save_player_keys(
    dir: &Path,
    keys: PlayerKeysEnum,
    language: LanguageEnum,
) -> Result<(), String> {
    crate::settings::merge(dir, serde_json::json!({ "player_keys": keys }), language)
}

pub struct General {
    core: Arc<Scout4All>,
    pub language: LanguageEnum,
    /// how the digits choose a player while scouting: kept with the keys
    pub player_keys: PlayerKeysEnum,
    pub form: Form,
    /// the terms of use or the licenses, being read
    pub reading: Option<Reading>,
    /// the scroll the keys asked of it, not done yet
    scroll: Option<Scroll>,
    pub error: Option<String>,
    /// the addresses of the build
    links: ProjectLinks,
}

impl General {
    pub fn new(
        core: Arc<Scout4All>,
        language: LanguageEnum,
        player_keys: PlayerKeysEnum,
        s: &Strings,
    ) -> General {
        let mut general = General {
            language,
            player_keys,
            form: Form::new(s.general, vec![]),
            reading: None,
            scroll: None,
            error: None,
            links: scout4all_mobile::project_links(),
            core,
        };
        general.build(s);
        general
    }

    /// The form, in the words of the language, with the country chosen.
    fn build(&mut self, s: &Strings) {
        let country = self
            .core
            .default_country()
            .map(|c| c.name)
            .unwrap_or_default();
        let seconds = self.core.video_seconds();
        let focused = self.form.focused;
        let offered = self.core.offers_statistics_upload();
        let mut form = Form::new(
            s.general,
            [
                Field::choice(
                    s.language,
                    LanguageEnum::ALL
                        .iter()
                        .map(|l| language_name(*l).to_string())
                        .collect(),
                    LanguageEnum::ALL
                        .iter()
                        .position(|l| *l == self.language)
                        .unwrap_or(0),
                ),
                Field::dropdown(s.default_country, country),
                Field::check(s.send_statistics, self.core.analytics_enabled(), false)
                    .hint(s.send_statistics_detail),
                Field::choice(
                    s.video_step,
                    seconds_options(&STEP_SECONDS),
                    seconds_index(&STEP_SECONDS, seconds.step_s),
                )
                .hint(s.video_step_detail),
                Field::choice(
                    s.video_lead,
                    seconds_options(&LEAD_SECONDS),
                    seconds_index(&LEAD_SECONDS, seconds.lead_s),
                )
                .hint(s.video_lead_detail),
                Field::choice(
                    s.player_keys,
                    PlayerKeysEnum::ALL
                        .iter()
                        .map(|k| player_keys_name(*k, s).to_string())
                        .collect(),
                    PlayerKeysEnum::ALL
                        .iter()
                        .position(|k| *k == self.player_keys)
                        .unwrap_or(0),
                )
                .hint(s.player_keys_detail),
            ]
            .into_iter()
            .enumerate()
            // without a server for them, no choice about the statistics
            .filter(|(i, _)| offered || *i != STATISTICS)
            .map(|(_, field)| field)
            .collect(),
        );
        form.plain = true;
        form.focused = focused;
        self.form = form;
    }

    pub fn focus_id(&self) -> Option<Id> {
        match self.reading {
            Some(_) => None,
            None => Some(self.form.focus_id()),
        }
    }

    /// Where the field of a setting is in the form: those after the
    /// statistics move up when there's no choice about them.
    fn position(&self, setting: usize) -> usize {
        match !self.core.offers_statistics_upload() && setting > STATISTICS {
            true => setting - 1,
            false => setting,
        }
    }

    /// The setting of the field of the form: the other way of `position`.
    fn setting(&self, field: usize) -> usize {
        match !self.core.offers_statistics_upload() && field >= STATISTICS {
            true => field + 1,
            false => field,
        }
    }

    /// A field changed: saved at once.
    fn changed(&mut self, dir: &Path, s: &Strings, field: usize) {
        let saved = match self.setting(field) {
            LANGUAGE => {
                let language = LanguageEnum::ALL
                    .get(self.form.index(LANGUAGE))
                    .copied()
                    .unwrap_or(LanguageEnum::En);
                save_language(dir, language).map(|()| {
                    self.language = language;
                    self.core.set_language(language.to_string());
                })
            }
            COUNTRY => {
                let (written, all) = (self.form.text(COUNTRY), self.form.browsing(COUNTRY));
                self.form
                    .suggest(COUNTRY, countries::offered(&self.core, &written, all));
                // saved once it's a country written whole (or chosen among
                // the ones offered: their names); while written, not yet,
                // not even as a code ("Ge" on the way to "Germania")
                // nothing written: no country for new teams
                match (
                    written.trim().is_empty(),
                    countries::named(&self.core, &written),
                ) {
                    (true, _) => self.core.clear_default_country().map_err(|e| e.to_string()),
                    (false, Some(country)) => self
                        .core
                        .set_default_country(country)
                        .map_err(|e| e.to_string()),
                    (false, None) => Ok(()),
                }
            }
            STATISTICS => {
                let on = matches!(
                    self.form.fields.get(STATISTICS).map(|f| &f.value),
                    Some(form::Value::Check { on: true, .. })
                );
                self.core
                    .set_analytics_enabled(on)
                    .map(|()| {
                        if on {
                            self.core.send_uploads();
                        }
                    })
                    .map_err(|e| e.to_string())
            }
            STEP | LEAD => {
                let seconds = VideoSeconds {
                    step_s: chosen_seconds(&STEP_SECONDS, self.form.index(self.position(STEP))),
                    lead_s: chosen_seconds(&LEAD_SECONDS, self.form.index(self.position(LEAD))),
                };
                self.core
                    .set_video_seconds(seconds)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            }
            PLAYER_KEYS => {
                let keys = PlayerKeysEnum::ALL
                    .get(self.form.index(self.position(PLAYER_KEYS)))
                    .copied()
                    .unwrap_or_default();
                save_player_keys(dir, keys, self.language).map(|()| self.player_keys = keys)
            }
            _ => Ok(()),
        };
        self.error = saved.err().map(|e| s.not_saved.replace("{}", &e));
    }

    fn open(&mut self, s: &Strings, link: Link) {
        let ProjectLinks {
            repository,
            privacy,
            reports,
        } = &self.links;
        let url = match link {
            Link::License => format!("{repository}/blob/master/LICENSE"),
            Link::Privacy => privacy.clone(),
            Link::Source => repository.clone(),
            Link::Report => report_url(s, reports),
        };
        self.error = open::that_detached(url)
            .err()
            .map(|_| s.no_app_to_open.to_string());
    }

    /// After a key or a click: false to leave the settings.
    fn outcome(&mut self, dir: &Path, s: &Strings, outcome: form::Outcome) -> bool {
        match outcome {
            form::Outcome::Changed(field) => {
                self.changed(dir, s, field);
                true
            }
            form::Outcome::Cancel => false,
            form::Outcome::Stay | form::Outcome::Save => true,
        }
    }

    /// The language changed: the form in its words, the country too.
    pub fn relabel(&mut self, s: &Strings) {
        self.build(s);
    }

    pub fn key(&mut self, dir: &Path, s: &Strings, ck: KeyCombination) -> bool {
        match (&self.reading, ck) {
            (Some(_), k) if k == scout4all_keys::BACK_KEY => {
                self.reading = None;
                true
            }
            (Some(_), k) => {
                self.scroll = scrolling(k);
                true
            }
            (None, k) if k == key!(t) => {
                self.reading = Some(Reading::Terms(self.core.terms()));
                true
            }
            (None, k) if k == key!(l) => {
                self.reading = Some(Reading::Licenses(self.core.licenses()));
                true
            }
            (None, k) if k == key!(r) && !self.links.reports.is_empty() => {
                self.open(s, Link::Report);
                true
            }
            (None, ck) => {
                let outcome = self.form.key(ck);
                self.outcome(dir, s, outcome)
            }
        }
    }

    /// The scroll the keys asked of the text being read, once.
    pub fn take_scroll(&mut self) -> Option<Scroll> {
        self.scroll.take()
    }

    pub fn update(&mut self, dir: &Path, s: &Strings, message: Message) -> bool {
        match message {
            Message::Form(m) => {
                let outcome = self.form.update(m);
                self.outcome(dir, s, outcome)
            }
            Message::Open(link) => {
                self.open(s, link);
                true
            }
            Message::Terms => {
                self.reading = Some(Reading::Terms(self.core.terms()));
                true
            }
            Message::Licenses => {
                self.reading = Some(Reading::Licenses(self.core.licenses()));
                true
            }
            Message::Close => {
                self.reading = None;
                true
            }
        }
    }

    pub fn hints(&self, s: &Strings) -> Vec<(String, String)> {
        match self.reading {
            Some(_) => reading_hints(s),
            None => [
                ("⇧⇥ ⇥".to_string(), s.page.to_string()),
                ("↑ ↓".to_string(), String::new()),
                (format!("← → {}", s.space), s.change.to_string()),
                ("t".to_string(), s.terms_of_use.to_string()),
                ("l".to_string(), licenses_title(self.language)),
                ("r".to_string(), s.report_problem.to_string()),
                ("Esc".to_string(), s.back.to_string()),
            ]
            .into_iter()
            // no address for the reports, no key to send one
            .filter(|(key, _)| key != "r" || !self.links.reports.is_empty())
            .collect(),
        }
    }

    pub fn view<'a>(&'a self, s: &'static Strings, c: Colors) -> Element<'a, Message> {
        let close = || Some(ui::answers(None, CLOSE, s.close, Some(Message::Close), c));
        match &self.reading {
            Some(Reading::Terms(terms)) => return terms_view(terms, close(), c),
            Some(Reading::Licenses(licenses)) => return licenses_view(licenses, close(), c),
            None => {}
        }
        self.form.view(
            s,
            c,
            Message::Form,
            Some(about(s, self.language, &self.links, c)),
        )
    }
}

/// The keys that scroll a text read on its own.
pub fn scrolling_hints() -> Vec<(String, String)> {
    vec![
        ("↑ ↓ PgUp PgDn".to_string(), String::new()),
        ("Home End".to_string(), String::new()),
    ]
}

/// The keys of a text read on its own, and how to close it.
fn reading_hints(s: &Strings) -> Vec<(String, String)> {
    let mut hints = scrolling_hints();
    hints.push(("Esc".to_string(), s.close.to_string()));
    hints
}

/// The licenses of the parts of others, as the settings name them.
fn licenses_title(language: LanguageEnum) -> String {
    ui::capitalized(scout4all_core::localization::labels(language).third_party_licenses)
}

/// What the app is: its version, license, data and code; the terms and how
/// to report a problem.
fn about<'a>(
    s: &'static Strings,
    language: LanguageEnum,
    links: &ProjectLinks,
    c: Colors,
) -> Element<'a, Message> {
    let licenses = licenses_title(language);
    let line = |label: &str, value: Element<'a, Message>| {
        column![
            text(label.to_string()).size(SIZE_SMALL).color(c.muted),
            value
        ]
        .spacing(4)
    };
    let license = (!links.repository.is_empty()).then(|| {
        line(
            s.license,
            ui::pill(s.license_name, false, Some(Message::Open(Link::License)), c),
        )
    });
    let privacy = (!links.privacy.is_empty()).then(|| {
        line(
            s.data_privacy,
            ui::pill(&links.privacy, false, Some(Message::Open(Link::Privacy)), c),
        )
    });
    let source = (!links.repository.is_empty()).then(|| {
        line(
            s.source_code,
            ui::pill(
                links.repository.trim_start_matches("https://"),
                false,
                Some(Message::Open(Link::Source)),
                c,
            ),
        )
    });
    let terms = line(
        s.terms_of_use,
        ui::pill(
            &format!("t  {}", s.terms_of_use),
            false,
            Some(Message::Terms),
            c,
        ),
    );
    let third_party = line(
        &licenses,
        ui::pill(&format!("l  {licenses}"), false, Some(Message::Licenses), c),
    );
    let report = (!links.reports.is_empty()).then(|| {
        line(
            s.report_problem_detail,
            ui::pill(
                &format!("r  {}", s.report_problem),
                true,
                Some(Message::Open(Link::Report)),
                c,
            ),
        )
    });
    ui::panel(
        Some(s.about),
        Column::new()
            .push(line(
                s.version,
                ui::body(scout4all_mobile::version()).into(),
            ))
            .extend(license.map(Element::from))
            .extend(privacy.map(Element::from))
            .extend(source.map(Element::from))
            .push(terms)
            .push(third_party)
            .extend(report.map(Element::from))
            .spacing(14)
            .width(Length::Fill),
        c,
    )
}

/// The terms of use, a paragraph each; `below` after them (the choice
/// about the statistics and the button, at the first start).
pub fn terms_view<'a, M: 'a>(
    terms: &Terms,
    below: Option<Element<'a, M>>,
    c: Colors,
) -> Element<'a, M> {
    let paragraphs = terms
        .paragraphs
        .iter()
        .map(|p| text(p.clone()).size(SIZE_BODY).into());
    document(
        &terms.title,
        Column::with_children(paragraphs).spacing(12).into(),
        below,
        c,
    )
}

/// The licenses of the parts of others: what each is, then its text as
/// written (monospaced, as its lines are laid out); `below` after them.
pub fn licenses_view<'a, M: 'a>(
    licenses: &Licenses,
    below: Option<Element<'a, M>>,
    c: Colors,
) -> Element<'a, M> {
    let parts = licenses.parts.iter().map(|p| {
        column![
            text(p.name.clone())
                .size(SIZE_BODY)
                .font(theme::fonts().bold)
                .color(c.text),
            text(ui::capitalized(&p.purpose))
                .size(SIZE_SMALL)
                .color(c.muted),
            text(match p.source.is_empty() {
                true => p.license.clone(),
                false => format!("{} · {}", p.license, p.source),
            })
            .size(SIZE_SMALL)
            .color(c.accent),
            container(
                text(p.text.clone())
                    .size(SIZE_SMALL)
                    .font(iced::Font::MONOSPACE)
                    .color(c.text)
            )
            .padding([8, 0]),
        ]
        .spacing(4)
        .into()
    });
    document(
        &licenses.title,
        column![
            ui::body(licenses.intro.clone()),
            Column::with_children(parts).spacing(24),
        ]
        .spacing(16)
        .into(),
        below,
        c,
    )
}

/// A text read on its own, in the middle: the title, the body that
/// scrolls, `below` at its end.
fn document<'a, M: 'a>(
    title: &str,
    content: Element<'a, M>,
    below: Option<Element<'a, M>>,
    c: Colors,
) -> Element<'a, M> {
    let body = column![
        content,
        below.unwrap_or_else(|| space::vertical().height(0).into()),
    ]
    .spacing(20)
    // the bar of the scroll beside the text, not over it
    .padding(iced::Padding::ZERO.right(18))
    .width(Length::Fill);
    let panel = ui::panel(
        Some(&ui::capitalized(title)),
        scrollable(body).id(Id::new(READING)).height(Length::Fill),
        c,
    );
    row![
        space::horizontal().width(Length::FillPortion(1)),
        container(panel)
            .width(Length::FillPortion(4))
            .height(Length::Fill),
        space::horizontal().width(Length::FillPortion(1)),
    ]
    .height(Length::Fill)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    // the settings are what reads the keys

    #[test]
    fn each_change_is_saved_as_it_is_made() {
        let s = crate::strings::strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let core =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "it".into()).unwrap();
        core.accept_terms().unwrap();
        let mut settings = crate::settings::SettingsScreen::new(
            core.clone(),
            dir.path().to_path_buf(),
            scout4all_keys::ScoutingKeys::default().normalized(),
            LanguageEnum::It,
            s,
        );
        // the language: in config.json, as the TUI reads it
        settings.key(key!(right), s);
        assert_eq!(settings.language(), LanguageEnum::Pt);
        let config = || -> serde_json::Value {
            serde_json::from_str(&std::fs::read_to_string(dir.path().join("config.json")).unwrap())
                .unwrap()
        };
        assert_eq!(config()["language"], "pt");
        // the country of new teams, searched: saved once written whole, or
        // chosen among the ones offered (their names), in the language of
        // the app ("Itália" in Portuguese)
        settings.key(key!(down), s);
        let write = |settings: &mut crate::settings::SettingsScreen, text: &str| {
            settings.update(
                crate::settings::Message::General(Message::Form(form::Message::Input(
                    COUNTRY,
                    text.into(),
                ))),
                s,
            );
        };
        let saved = || core.default_country().map(|c| c.value.to_string());
        write(&mut settings, "Itália");
        assert_eq!(saved().as_deref(), Some("IT"));
        // while written, a code is no country chosen: "Ge" isn't Georgia
        // on the way to Germany
        for text in ["A", "Al", "Ge", "IT", "Alem"] {
            write(&mut settings, text);
            assert_eq!(saved().as_deref(), Some("IT"), "{text}");
        }
        write(&mut settings, "Alemanha");
        assert_eq!(saved().as_deref(), Some("DE"));
        // emptied: no country, new teams start without one
        write(&mut settings, "");
        assert_eq!(saved(), None);
        assert_eq!(core.new_team_form(2026).country, None);
        write(&mut settings, "Alemanha");
        // the countries offered close with Esc, the settings stay
        write(&mut settings, "Alem");
        assert!(settings.general.form.offering());
        assert!(matches!(
            settings.key(scout4all_keys::BACK_KEY, s),
            crate::settings::Outcome::Stay
        ));
        // the statistics: off, then on again
        assert!(core.analytics_enabled());
        settings.key(key!(down), s);
        settings.key(key!(space), s);
        assert!(!core.analytics_enabled());
        settings.key(key!(space), s);
        assert!(core.analytics_enabled());
        // the seconds of the video: the jump, then the lead
        assert_eq!(core.video_seconds(), VideoSeconds::default());
        settings.key(key!(down), s);
        settings.key(key!(right), s);
        settings.key(key!(down), s);
        settings.key(key!(left), s);
        assert_eq!(
            core.video_seconds(),
            VideoSeconds {
                step_s: 6,
                lead_s: 1
            }
        );
        assert_eq!(
            (config()["step_s"].clone(), config()["lead_s"].clone()),
            (6.into(), 1.into())
        );
        // past the start, the end, as every menu
        settings.key(key!(left), s);
        assert_eq!(core.video_seconds().lead_s, 0);
        settings.key(key!(left), s);
        assert_eq!(core.video_seconds().lead_s, *LEAD_SECONDS.end());
        // the terms, read and left with Esc; Esc again leaves the settings
        settings.key(key!(t), s);
        assert!(matches!(settings.general.reading, Some(Reading::Terms(_))));
        assert!(matches!(
            settings.key(scout4all_keys::BACK_KEY, s),
            crate::settings::Outcome::Stay
        ));
        assert!(settings.general.reading.is_none());
        // the licenses of the parts of others, scrolled by the keys and
        // closed with their button
        settings.key(key!(l), s);
        assert!(matches!(
            settings.key(key!(pagedown), s),
            crate::settings::Outcome::Stay
        ));
        assert_eq!(settings.general.take_scroll(), Some(Scroll::By(PAGE)));
        assert_eq!(settings.general.take_scroll(), None);
        settings.key(key!(end), s);
        assert_eq!(settings.general.take_scroll(), Some(Scroll::End));
        settings.key(key!(up), s);
        assert_eq!(settings.general.take_scroll(), Some(Scroll::By(-LINE)));
        assert!(matches!(
            &settings.general.reading,
            Some(Reading::Licenses(l)) if l.parts.len() == 4
        ));
        settings.update(crate::settings::Message::General(Message::Close), s);
        assert!(settings.general.reading.is_none());
        // the terms closed with it too
        settings.update(crate::settings::Message::General(Message::Terms), s);
        assert!(settings.general.reading.is_some());
        settings.update(crate::settings::Message::General(Message::Close), s);
        assert!(settings.general.reading.is_none());
        // Tab: the keys, the archives, and round; ⇧Tab the other way
        settings.key(key!(tab), s);
        assert!(settings.focus_id().is_none());
        settings.key(key!(tab), s);
        assert!(settings.hints(s).iter().any(|(key, _)| key == "n"));
        settings.key(key!(tab), s);
        assert!(settings.focus_id().is_some());
        settings.key(key!(shift - tab), s);
        assert!(settings.hints(s).iter().any(|(key, _)| key == "n"));
        settings.key(key!(tab), s);
        assert!(matches!(
            settings.key(scout4all_keys::BACK_KEY, s),
            crate::settings::Outcome::Close
        ));
    }

    #[test]
    fn without_a_server_no_choice_about_the_statistics() {
        let s = crate::strings::strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let core = Scout4All::for_tests_without_server(
            dir.path().to_string_lossy().into_owned(),
            "it".into(),
        )
        .unwrap();
        core.accept_terms().unwrap();
        let mut settings = crate::settings::SettingsScreen::new(
            core.clone(),
            dir.path().to_path_buf(),
            scout4all_keys::ScoutingKeys::default().normalized(),
            LanguageEnum::It,
            s,
        );
        let labels = |settings: &crate::settings::SettingsScreen| {
            let fields = &settings.general.form.fields;
            fields.iter().map(|f| f.label.clone()).collect::<Vec<_>>()
        };
        assert!(!labels(&settings).iter().any(|l| l == s.send_statistics));
        // the settings after it still save theirs: the jump, then the lead
        settings.key(key!(down), s);
        settings.key(key!(down), s);
        settings.key(key!(right), s);
        settings.key(key!(down), s);
        settings.key(key!(left), s);
        assert_eq!(
            core.video_seconds(),
            VideoSeconds {
                step_s: 6,
                lead_s: 1
            }
        );
        // the consent, untouched
        assert!(core.analytics_enabled());
    }

    #[test]
    fn what_the_build_points_nowhere_is_not_offered() {
        let s = crate::strings::strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let core =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "it".into()).unwrap();
        let mut general = General::new(core, LanguageEnum::It, Default::default(), s);
        let offers_a_report = |general: &General| general.hints(s).iter().any(|(k, _)| k == "r");
        general.links = ProjectLinks::default();
        assert!(!offers_a_report(&general));
        general.links.reports = "help@example.org".into();
        assert!(offers_a_report(&general));
    }

    #[test]
    fn the_report_is_an_e_mail_ready_to_send() {
        let s = crate::strings::strings(LanguageEnum::It);
        let url = report_url(s, "help@example.org");
        assert!(url.starts_with("mailto:help@example.org?subject=scout4all%20"));
        assert!(url.contains("Problema%20nell%27app%20desktop"));
        assert!(!url.contains(' '));
        assert!(!url.contains('\n'));
        assert_eq!(encoded("a b/è"), "a%20b%2F%C3%A8");
    }
}
