//! The archives, as the app and the CLI make them: a team or a match
//! exported to a zip saved where the user chooses; a zip chosen to import,
//! shown before it's imported. A DataVolley file goes to its own screen
//! (`dvw`). The files are chosen with the dialogs of the system.

use {
    crate::{
        share,
        strings::Strings,
        theme::{self, Colors, SIZE_BODY, SIZE_SMALL},
        ui,
    },
    iced::{
        Alignment, Element, Length,
        widget::{Column, column, container, text},
    },
    scout4all_keys::{BACK_KEY, KeyCombination, key},
    scout4all_mobile::{ArchivePreview, MobileError, Scout4All},
    std::{path::PathBuf, sync::Arc},
};

/// What is exported.
#[derive(Debug, Clone)]
pub enum Export {
    Team(String),
    /// the team, the match
    Match(String, String),
    /// the report of the match as a PDF, as the TUI prints it
    Report(String, String),
    /// the training of a team
    Training(String),
    /// the sheet of a session as a PDF: with the participants, with the notes
    SessionSheet(String, bool, bool),
    /// the plan of a microcycle as a PDF
    Microcycle(String),
}

impl Export {
    /// Whether the file made carries the persons, with their contacts when
    /// chosen.
    pub fn is_archive(&self) -> bool {
        match self {
            Export::Team(_) | Export::Match(..) | Export::Training(_) => true,
            Export::Report(..) | Export::SessionSheet(..) | Export::Microcycle(_) => false,
        }
    }
}

/// What goes in an archive: what it was made of, to make it again once a
/// choice changes.
pub struct ArchiveChoice {
    pub export: Export,
    pub contacts: bool,
    /// whether it carries the matches: the archive of a team only
    pub matches: Option<bool>,
}

/// A file made to share (an archive, a report, a video): shared with the
/// sheet of the system or saved where the user chooses, as on Android.
pub struct Sharing {
    /// what it is, as the button that made it says
    pub heading: String,
    pub name: String,
    pub content: Content,
    /// an archive: what goes in it
    pub archive: Option<ArchiveChoice>,
}

/// What is shared: made in memory (an archive, a report), or a file
/// already on disk (a video).
#[derive(Debug, Clone)]
pub enum Content {
    Bytes(Arc<Vec<u8>>),
    File(PathBuf),
}

impl Content {
    /// Written at `path`.
    pub fn write(&self, path: &std::path::Path) -> std::io::Result<()> {
        match self {
            Content::Bytes(bytes) => std::fs::write(path, bytes.as_slice()),
            Content::File(from) => std::fs::copy(from, path).map(|_| ()),
        }
    }
}

#[derive(Debug, Clone)]
pub enum ShareMessage {
    Share,
    Save,
    /// the contacts taken in or left out
    Contacts,
    /// the matches of a team taken in or left out
    Matches,
    Cancel,
}

impl Sharing {
    pub fn key(&self, ck: KeyCombination) -> Option<ShareMessage> {
        match ck {
            k if k == BACK_KEY => Some(ShareMessage::Cancel),
            k if k == key!(enter) && share::NATIVE => Some(ShareMessage::Share),
            k if k == key!(enter) => Some(ShareMessage::Save),
            k if k == key!(space) && self.archive.is_some() => Some(ShareMessage::Contacts),
            k if k == key!(m) && self.matches().is_some() => Some(ShareMessage::Matches),
            k if k == key!(s) => Some(ShareMessage::Save),
            _ => None,
        }
    }

    /// Whether the matches go in, where that can be chosen.
    fn matches(&self) -> Option<bool> {
        self.archive.as_ref().and_then(|choice| choice.matches)
    }

    pub fn hints(&self, s: &Strings) -> Vec<(String, String)> {
        let matches = self
            .matches()
            .map(|_| ("m".to_string(), s.include_matches.to_string()));
        let share = share::NATIVE.then(|| ("Enter".to_string(), s.share.to_string()));
        let save = match share::NATIVE {
            true => "s",
            false => "Enter / s",
        };
        let contacts = self
            .archive
            .as_ref()
            .map(|_| ("␣".to_string(), s.contacts.to_string()));
        share
            .into_iter()
            .chain([(save.to_string(), s.save_to_file.to_string())])
            .chain(matches)
            .chain(contacts)
            .chain([("Esc".to_string(), s.cancel.to_string())])
            .collect()
    }

    pub fn view<'a>(&'a self, s: &'static Strings, c: Colors) -> Element<'a, ShareMessage> {
        let heading = column![
            text(self.heading.clone())
                .size(22)
                .font(theme::fonts().bold),
            text(self.name.clone()).size(SIZE_SMALL).color(c.muted),
        ]
        .spacing(4);
        let matches = self
            .matches()
            .map(|ticked| ui::tick(ticked, s.include_matches, ShareMessage::Matches, c));
        // what the matches bring, told once they're in
        let note = (self.matches() == Some(true))
            .then(|| text(s.include_matches_note).size(SIZE_SMALL).color(c.muted));
        let contacts = self.archive.as_ref().map(|choice| {
            ui::tick(
                choice.contacts,
                s.include_contacts,
                ShareMessage::Contacts,
                c,
            )
        });
        let cancel = Some((theme::icons::CLOSE, s.cancel, ShareMessage::Cancel));
        let buttons = match share::NATIVE {
            true => ui::answers_with(
                cancel,
                vec![(theme::icons::SAVE, s.save_to_file, ShareMessage::Save)],
                theme::icons::SHARE,
                s.share,
                Some(ShareMessage::Share),
                c,
            ),
            false => ui::answers(
                cancel,
                theme::icons::SAVE,
                s.save_to_file,
                Some(ShareMessage::Save),
                c,
            ),
        };
        let body = ui::panel(
            None,
            Column::new()
                .push(heading)
                .push(matches)
                .push(note)
                .push(contacts)
                .push(buttons)
                .spacing(18),
            c,
        );
        container(container(body).max_width(640))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .into()
    }
}

/// A file chosen to import: its name and what it holds.
#[derive(Clone)]
pub struct Picked {
    pub name: String,
    pub bytes: Arc<Vec<u8>>,
}

impl std::fmt::Debug for Picked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picked({}, {} bytes)", self.name, self.bytes.len())
    }
}

/// Whether the file is a DataVolley one: by its name, as the TUI and the
/// app.
pub fn is_dvw(name: &str) -> bool {
    name.to_lowercase().ends_with(".dvw")
}

/// The file of `export` (a zip, or the PDF of the report) and the name to
/// give it.
pub fn archive(core: &Scout4All, export: &Export) -> Result<(String, Vec<u8>), MobileError> {
    let archive = match export {
        Export::Team(team) => core.export_team(team.clone())?,
        Export::Match(team, m) => core.export_match(team.clone(), m.clone())?,
        Export::Report(team, m) => {
            return Ok((format!("{m}.pdf"), core.match_pdf(team.clone(), m.clone())?));
        }
        Export::Training(team) => core.export_training(team.clone())?,
        Export::SessionSheet(id, participants, notes) => {
            let pdf = core.session_pdf(id.clone(), *participants, *notes)?;
            return Ok((format!("{id}.pdf"), pdf));
        }
        Export::Microcycle(id) => {
            return Ok((format!("{id}.pdf"), core.microcycle_pdf(id.clone())?));
        }
    };
    Ok((archive.file_name, archive.bytes))
}

/// Where to save the file named `name`, of its kind (zip, pdf): none when
/// the user changes their mind.
pub async fn save_to(name: String) -> Option<PathBuf> {
    let extension = name.rsplit_once('.').map_or("zip", |(_, e)| e).to_string();
    rfd::AsyncFileDialog::new()
        .set_file_name(name)
        .add_filter(&extension, &[&extension])
        .save_file()
        .await
        .map(|f| f.path().to_path_buf())
}

/// The file to import: an archive or a DataVolley file, from the home as
/// from a team.
pub async fn pick(filter: &'static str) -> Option<Picked> {
    read(rfd::AsyncFileDialog::new().add_filter(filter, &["zip", "dvw", "DVW"])).await
}

/// The file chosen with `dialog`, read.
async fn read(dialog: rfd::AsyncFileDialog) -> Option<Picked> {
    let file = dialog.pick_file().await?;
    Some(Picked {
        name: file.file_name(),
        bytes: Arc::new(file.read().await),
    })
}

/// The file of a whole archive to import: a zip only.
pub async fn pick_archive(filter: &'static str) -> Option<Picked> {
    read(rfd::AsyncFileDialog::new().add_filter(filter, &["zip"])).await
}

#[derive(Debug, Clone)]
pub enum Message {
    Team(usize),
    Import,
    Cancel,
}

pub enum Outcome {
    Stay,
    Cancel,
    Import,
}

/// What was imported: the team, or the match and its team, with what to
/// tell of what was here already.
pub enum Imported {
    Team(String, Option<String>),
    Match(String, String, Option<String>),
}

/// An archive chosen, shown before it's imported: the team a match goes
/// into is chosen among those of its players.
pub struct Importing {
    picked: Picked,
    /// the team the match goes into, when imported from one
    team_id: Option<String>,
    preview: ArchivePreview,
    team: usize,
    /// the pictures of the teams of the preview: the one of a team or of
    /// its training, the ones to choose of a match, in their order
    pictures: Vec<ui::TeamPicture>,
}

impl Importing {
    pub fn new(
        core: &Scout4All,
        picked: Picked,
        team_id: Option<String>,
    ) -> Result<Importing, MobileError> {
        let preview = core.preview_archive(
            picked.bytes.to_vec(),
            Some(picked.name.clone()),
            team_id.clone(),
        )?;
        let pictures = match &preview {
            ArchivePreview::Match { teams, .. } => teams
                .iter()
                .map(|t| ui::TeamPicture::from_png(t.logo.as_deref(), &t.name))
                .collect(),
            ArchivePreview::Team { name, logo, .. }
            | ArchivePreview::Training { name, logo, .. } => {
                vec![ui::TeamPicture::from_png(logo.as_deref(), name)]
            }
        };
        Ok(Importing {
            picked,
            team_id,
            preview,
            team: 0,
            pictures,
        })
    }

    fn teams(&self) -> &[scout4all_mobile::TeamChoice] {
        match &self.preview {
            ArchivePreview::Match { teams, .. } => teams,
            ArchivePreview::Team { .. } | ArchivePreview::Training { .. } => &[],
        }
    }

    #[cfg(test)]
    pub fn pictures(&self) -> &[ui::TeamPicture] {
        &self.pictures
    }

    /// The `i`th team to choose: its picture and its name.
    fn team_line<'a, M: 'a>(
        &self,
        i: usize,
        team: &scout4all_mobile::TeamChoice,
        c: Colors,
    ) -> Element<'a, M> {
        let picture = self.pictures.get(i);
        iced::widget::Row::new()
            .push(picture.map(|p| ui::team_picture(p, 24.0, c)))
            .push(ui::body(team.name.clone()))
            .spacing(8)
            .align_y(iced::Alignment::Center)
            .into()
    }

    /// Imports it, once confirmed.
    pub fn import(&self, core: &Scout4All) -> Result<Imported, MobileError> {
        let bytes = self.picked.bytes.to_vec();
        match &self.preview {
            // the training of a team goes in as the team does: the archive
            // says what it holds
            ArchivePreview::Team { .. } | ArchivePreview::Training { .. } => core
                .import_team(bytes, Some(self.picked.name.clone()))
                .map(|team| Imported::Team(team.id, team.summary)),
            ArchivePreview::Match { .. } => {
                // the team chosen, the one of the screen it's imported
                // from, or the one of a match that brings its own
                let team = self
                    .teams()
                    .get(self.team)
                    .map(|t| t.id.clone())
                    .or_else(|| self.team_id.clone())
                    .ok_or_else(|| MobileError::Failed {
                        reason: self.picked.name.clone(),
                    })?;
                core.import_match(bytes, team.clone())
                    .map(|m| Imported::Match(team, m.id, m.summary))
            }
        }
    }

    /// Whether the team is to choose: a match outside of a team, of the
    /// players of more than one.
    fn choosing(&self) -> bool {
        self.team_id.is_none() && self.teams().len() > 1
    }

    pub fn key(&mut self, ck: KeyCombination) -> Outcome {
        let count = self.teams().len();
        match ck {
            k if k == BACK_KEY => Outcome::Cancel,
            k if k == key!(enter) => Outcome::Import,
            k if k == key!(down) && count > 0 => {
                self.team = (self.team + 1) % count;
                Outcome::Stay
            }
            k if k == key!(up) && count > 0 => {
                self.team = (self.team + count - 1) % count;
                Outcome::Stay
            }
            _ => Outcome::Stay,
        }
    }

    pub fn update(&mut self, message: Message) -> Outcome {
        match message {
            Message::Team(i) => {
                self.team = i.min(self.teams().len().saturating_sub(1));
                Outcome::Stay
            }
            Message::Import => Outcome::Import,
            Message::Cancel => Outcome::Cancel,
        }
    }

    pub fn hints(&self, s: &Strings) -> Vec<(String, String)> {
        let choose = match self.choosing() {
            true => vec![("↑ ↓".to_string(), s.into_team.to_string())],
            false => vec![],
        };
        [
            choose,
            vec![
                ("Enter".to_string(), s.import_archive.to_string()),
                ("Esc".to_string(), s.cancel.to_string()),
            ],
        ]
        .concat()
    }

    pub fn view<'a>(&'a self, s: &'static Strings, c: Colors) -> Element<'a, Message> {
        let bold = theme::fonts().bold;
        let (title, name, line) = match &self.preview {
            ArchivePreview::Team {
                name,
                year,
                players,
                matches,
                ..
            } => (
                s.import_team_title,
                name.clone(),
                match matches {
                    0 => format!("{year} · {players} {}", s.players),
                    _ => format!(
                        "{year} · {players} {} · {}",
                        s.players,
                        ui::fill(s.matches_count, &[matches.to_string()])
                    ),
                },
            ),
            ArchivePreview::Training {
                name,
                year,
                sessions,
                cycles,
                ..
            } => (
                s.import_team_title,
                name.clone(),
                format!(
                    "{year} · {sessions} {} · {cycles} {}",
                    s.sessions.to_lowercase(),
                    s.cycles.to_lowercase()
                ),
            ),
            ArchivePreview::Match {
                opponent,
                home,
                date,
                won,
                lost,
                ..
            } => (
                s.import_match_title,
                opponent.clone(),
                format!(
                    "{} · {} · {won}–{lost}",
                    s.day(date),
                    match home {
                        true => s.home_game,
                        false => s.away_game,
                    }
                ),
            ),
        };
        let teams: Element<'a, Message> = match (&self.team_id, self.teams()) {
            (Some(_), _) | (None, []) => column![].into(),
            (None, [team]) => column![ui::section(s.into_team, c), self.team_line(0, team, c)]
                .spacing(6)
                .into(),
            (None, teams) => column![
                ui::section(s.into_team, c),
                Column::with_children(teams.iter().enumerate().map(|(i, t)| {
                    ui::list_row(
                        self.team_line(i, t, c),
                        i == self.team,
                        Some(Message::Team(i)),
                        c,
                    )
                }))
                .spacing(3)
            ]
            .spacing(6)
            .into(),
        };
        // of a match the picture is the one of the team it goes into
        let head = match &self.preview {
            ArchivePreview::Match { .. } => None,
            ArchivePreview::Team { .. } | ArchivePreview::Training { .. } => {
                self.pictures.first().map(|p| ui::team_head(p, 48.0, c))
            }
        };
        let body = ui::panel(
            Some(title),
            column![
                column![
                    iced::widget::Row::new()
                        .push(head)
                        .push(text(name).size(22).font(bold))
                        .spacing(10)
                        .align_y(Alignment::Center),
                    text(line).size(SIZE_BODY).color(c.muted),
                    text(self.picked.name.clone())
                        .size(SIZE_SMALL)
                        .color(c.muted),
                ]
                .spacing(4),
                teams,
                ui::answers(
                    Some((theme::icons::CLOSE, s.cancel, Message::Cancel)),
                    theme::icons::IMPORT,
                    s.import_archive,
                    Some(Message::Import),
                    c
                ),
            ]
            .spacing(18),
            c,
        );
        container(container(body).max_width(560))
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .into()
    }
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        scout4all_core::{localization::labels, shapes::enums::LanguageEnum},
    };

    /// The file to share: Enter shares it, `s` saves it, Esc leaves it;
    /// the other keys do nothing.
    #[test]
    fn the_keys_of_the_file_to_share() {
        let sharing = Sharing {
            heading: "Condividi squadra".into(),
            name: "team.zip".into(),
            content: Content::Bytes(Arc::new(vec![1, 2, 3])),
            archive: None,
        };
        // without a sheet of the system Enter saves
        assert_eq!(
            matches!(sharing.key(key!(enter)), Some(ShareMessage::Share)),
            share::NATIVE
        );
        // nothing to choose but for an archive
        assert!(sharing.key(key!(space)).is_none());
        assert!(matches!(sharing.key(key!(s)), Some(ShareMessage::Save)));
        assert!(matches!(sharing.key(BACK_KEY), Some(ShareMessage::Cancel)));
        assert!(sharing.key(key!(x)).is_none());
        let archive = Sharing {
            archive: Some(ArchiveChoice {
                export: Export::Match("t".into(), "m".into()),
                contacts: false,
                matches: None,
            }),
            ..sharing
        };
        assert!(matches!(
            archive.key(key!(space)),
            Some(ShareMessage::Contacts)
        ));
        // the matches are chosen for a team only
        assert!(archive.key(key!(m)).is_none());
        let team = Sharing {
            archive: Some(ArchiveChoice {
                export: Export::Team("t".into()),
                contacts: false,
                matches: Some(false),
            }),
            ..archive
        };
        assert!(matches!(team.key(key!(m)), Some(ShareMessage::Matches)));
    }

    /// The file of a whole archive chosen where teams and matches are
    /// imported: refused, saying where to import it.
    #[test]
    fn a_whole_archive_sent_to_the_page_of_the_archives() {
        let dir = tempfile::tempdir().unwrap();
        let core =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "it".into()).unwrap();
        let picked = Picked {
            name: "archive.zip".into(),
            bytes: Arc::new(core.export_local_archive().unwrap().bytes),
        };

        let refused = Importing::new(&core, picked, None)
            .err()
            .map(|e| e.to_string());

        assert_eq!(
            refused.as_deref(),
            Some(labels(LanguageEnum::It).whole_archive_file)
        );
    }

    /// Saved where chosen: the bytes made, or a copy of the file.
    #[test]
    fn the_file_shared_saved() {
        let dir = tempfile::tempdir().unwrap();
        let to = dir.path().join("saved");
        Content::Bytes(Arc::new(b"zip".to_vec()))
            .write(&to)
            .unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"zip");
        let from = dir.path().join("video.mp4");
        std::fs::write(&from, b"mp4").unwrap();
        Content::File(from).write(&to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"mp4");
    }
}
