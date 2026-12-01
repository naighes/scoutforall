//! The open archive exported whole, from its page (`archive_list`): what
//! goes in the file and what stays out said first, with the contacts to
//! choose; then the file made on a thread, to share or to save.

use {
    crate::{
        notice::{self, Level},
        share,
        strings::Strings,
        theme::{self, Colors, SIZE_BODY, SIZE_SMALL},
        ui,
    },
    iced::{
        Alignment, Element, Length,
        widget::{Column, column, container, scrollable, text},
    },
    scout4all_keys::{BACK_KEY, KeyCombination, key},
    scout4all_mobile::{ExportedArchive, Scout4All, whole_archive::LocalArchiveContents},
    std::{
        sync::{
            Arc,
            mpsc::{self, Receiver, TryRecvError},
        },
        thread,
    },
};

/// The answers to the export asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// the contacts taken in or left out
    Contacts,
    Share,
    Save,
    Cancel,
}

type Made = Result<ExportedArchive, String>;

/// Where the export is.
pub enum ArchiveExport {
    /// to confirm
    Asked {
        held: LocalArchiveContents,
        contacts: bool,
        /// whether there's a choice about the statistics, to say it stays out
        statistics: bool,
    },
    Making {
        made: Receiver<Made>,
        /// then to share, not to save
        share: bool,
    },
}

impl ArchiveExport {
    /// What the open archive holds, to confirm.
    pub fn ask(core: &Scout4All) -> Result<ArchiveExport, String> {
        let held = core.local_archive_contents().map_err(|e| e.to_string())?;
        Ok(ArchiveExport::Asked {
            held,
            contacts: core.archive_contacts(),
            statistics: core.offers_statistics_upload(),
        })
    }

    pub fn running(&self) -> bool {
        matches!(self, ArchiveExport::Making { .. })
    }

    /// The choice remembered, as for the other exports.
    pub fn toggle_contacts(&mut self, core: &Scout4All) -> Result<(), String> {
        let ArchiveExport::Asked { contacts, .. } = self else {
            return Ok(());
        };
        core.set_archive_contacts(!*contacts)
            .map_err(|e| e.to_string())?;
        *contacts = !*contacts;
        Ok(())
    }

    /// The file made on a thread, then shared or saved.
    pub fn make(&mut self, core: &Arc<Scout4All>, share: bool) {
        let (sender, made) = mpsc::channel();
        let core = core.clone();
        let failed = sender.clone();
        let spawned = thread::Builder::new()
            .name("archive-export".into())
            .spawn(move || {
                // nobody waiting, the app is closing
                let _ = sender.send(core.export_local_archive().map_err(|e| e.to_string()));
            });
        if let Err(e) = spawned {
            let _ = failed.send(Err(e.to_string()));
        }
        *self = ArchiveExport::Making { made, share };
    }

    /// The file, or why there's none, once the thread is over; with whether
    /// it's to share.
    pub fn finished(&mut self) -> Option<(Made, bool)> {
        let ArchiveExport::Making { made, share } = self else {
            return None;
        };
        match made.try_recv() {
            Ok(made) => Some((made, *share)),
            Err(TryRecvError::Empty) => None,
            Err(e @ TryRecvError::Disconnected) => Some((Err(e.to_string()), *share)),
        }
    }

    /// Enter shares (or saves, without a sheet of the system), as for the
    /// other files made.
    pub fn key(&self, ck: KeyCombination) -> Option<Answer> {
        match ck {
            _ if self.running() => None,
            k if k == BACK_KEY => Some(Answer::Cancel),
            k if k == key!(enter) && share::NATIVE => Some(Answer::Share),
            k if k == key!(enter) || k == key!(s) => Some(Answer::Save),
            k if k == key!(space) => Some(Answer::Contacts),
            _ => None,
        }
    }

    pub fn hints(&self, s: &Strings) -> Vec<(String, String)> {
        if self.running() {
            return vec![];
        }
        let share = share::NATIVE.then_some(("Enter", s.share));
        let save = match share::NATIVE {
            true => "s",
            false => "Enter / s",
        };
        share
            .into_iter()
            .chain([(save, s.save_to_file), ("␣", s.contacts), ("Esc", s.cancel)])
            .map(|(key, what)| (key.to_string(), what.to_string()))
            .collect()
    }

    /// What goes in the file and what stays out, in words; nothing once
    /// it's being made.
    pub fn said(&self, s: &Strings) -> Vec<String> {
        let ArchiveExport::Asked {
            held,
            contacts,
            statistics,
        } = self
        else {
            return vec![];
        };
        let counts = [
            (s.teams, held.teams),
            (s.persons, held.persons),
            (s.matches, held.matches),
            (s.sessions, held.sessions),
        ]
        .map(|(what, n)| format!("{what}: {n}"))
        .join(" · ");
        let also = ui::fill(s.export_also, &[held.videos.to_string()]);
        let without = (!contacts).then(|| s.export_without_contacts.to_string());
        let left_out = match statistics {
            true => s.export_left_out,
            false => s.export_left_out_without_statistics,
        };
        [counts, also, left_out.to_string()]
            .into_iter()
            .chain(without)
            .collect()
    }

    pub fn view<'a>(&'a self, s: &'static Strings, c: Colors) -> Element<'a, Answer> {
        let content: Column<'a, Answer> = match self {
            ArchiveExport::Asked { held, contacts, .. } => {
                let mut said = self.said(s).into_iter();
                let line = |words: String| text(words).size(SIZE_BODY);
                let goes = column![ui::section(s.export_holds, c)]
                    .extend(said.by_ref().take(2).map(|l| line(l).into()))
                    .spacing(6);
                let stays = column![ui::section(s.export_leaves, c)]
                    .extend(said.by_ref().take(1).map(|l| line(l).into()))
                    .spacing(6);
                let without = said.next().map(|l| text(l).size(SIZE_SMALL).color(c.muted));
                let inside = (held.videos_inside > 0).then(|| {
                    let count = usize::try_from(held.videos_inside).unwrap_or(usize::MAX);
                    notice::banner(Level::Warning, &s.count(s.export_videos_inside, count), c)
                });
                let told = Column::new()
                    .push(goes)
                    .push(stays)
                    .push(inside)
                    .push(ui::tick(*contacts, s.include_contacts, Answer::Contacts, c))
                    .push(without)
                    .spacing(18)
                    .padding(iced::Padding {
                        right: 14.0,
                        ..iced::Padding::ZERO
                    });
                let cancel = Some((theme::icons::CLOSE, s.cancel, Answer::Cancel));
                let answers = match share::NATIVE {
                    true => ui::answers_with(
                        cancel,
                        vec![(theme::icons::SAVE, s.save_to_file, Answer::Save)],
                        theme::icons::SHARE,
                        s.share,
                        Some(Answer::Share),
                        c,
                    ),
                    false => ui::answers(
                        cancel,
                        theme::icons::SAVE,
                        s.save_to_file,
                        Some(Answer::Save),
                        c,
                    ),
                };
                column![container(scrollable(told)).max_height(480), answers]
            }
            ArchiveExport::Making { .. } => {
                column![text(s.export_in_progress).size(SIZE_BODY)].align_x(Alignment::Center)
            }
        };
        container(
            container(ui::panel_with(
                s.export_local_archive,
                vec![],
                content.spacing(18),
                c,
            ))
            .max_width(720),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
    }
}
