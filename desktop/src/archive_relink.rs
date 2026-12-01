//! The missing videos of the open archive found again by name in a folder,
//! from its page (`archive_list`): which they are said first, then what
//! would be found there (`Scout4All::relink_plan`), done once confirmed
//! and, at the end, what is still missing.

use {
    crate::{
        collect::{banners, dialog, users_said},
        notice::Level,
        strings::Strings,
        theme::{self, Colors},
        ui,
    },
    iced::{Element, widget::column},
    scout4all_core::video::resolved_path,
    scout4all_keys::{BACK_KEY, KeyCombination, key},
    scout4all_mobile::{
        Scout4All,
        relink::{MissingVideo, RelinkFound, RelinkPlan},
    },
    std::path::Path,
};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Answer {
    /// the folder to choose
    Folder,
    /// what was shown done
    Confirm,
    /// left, or read
    Close,
}

/// Where the finding is.
pub enum ArchiveRelink {
    /// the folder to choose, or only to tell that nothing is missing
    Asked(Vec<MissingVideo>),
    /// what would be found in the folder chosen, to confirm
    Planned {
        plan: RelinkPlan,
        /// where the saved paths start from
        archive: std::path::PathBuf,
    },
    Over {
        linked: usize,
        left: Vec<MissingVideo>,
        failed: Option<String>,
    },
}

/// The files, each with the matches it is of.
fn missing_listed(missing: &[MissingVideo], s: &Strings) -> String {
    missing
        .iter()
        .map(|file| format!("\n{} — {}", file.name, users_said(&file.users, s)))
        .collect()
}

/// The files still missing, as the user knows them.
fn left_said(left: &[MissingVideo], s: &Strings) -> Option<(Level, String)> {
    let files: Vec<String> = left
        .iter()
        .map(|f| format!("{} — {}", f.name, users_said(&f.users, s)))
        .collect();
    (!files.is_empty()).then(|| (Level::Warning, ui::fill(s.relink_left, &[files.join("; ")])))
}

/// Each file, where it would be found and the matches that would use it.
fn found_listed(found: &[RelinkFound], archive: &Path, s: &Strings) -> String {
    found
        .iter()
        .map(|one| {
            format!(
                "\n\n{} → {}\n{}",
                one.missing.name,
                resolved_path(archive, &one.file.path).display(),
                users_said(&one.missing.users, s)
            )
        })
        .collect()
}

impl ArchiveRelink {
    pub fn ask(core: &Scout4All) -> Result<ArchiveRelink, String> {
        core.missing_videos()
            .map(ArchiveRelink::Asked)
            .map_err(|e| e.to_string())
    }

    /// Something to find.
    pub fn choosing(&self) -> bool {
        matches!(self, ArchiveRelink::Asked(missing) if !missing.is_empty())
    }

    /// Something found, to confirm.
    fn confirmable(&self) -> bool {
        matches!(self, ArchiveRelink::Planned { plan, .. } if !plan.found.is_empty())
    }

    /// What would be found in `folder`: nothing changed.
    pub fn look_in(&mut self, core: &Scout4All, folder: &Path) -> Result<(), String> {
        let ArchiveRelink::Asked(missing) = self else {
            return Ok(());
        };
        let plan = core
            .video_candidates(folder)
            .and_then(|candidates| core.relink_plan(missing.clone(), candidates))
            .map_err(|e| e.to_string())?;
        *self = ArchiveRelink::Planned {
            plan,
            archive: core.archive_folder().to_path_buf(),
        };
        Ok(())
    }

    /// What was shown done. Whether any match may point elsewhere now.
    pub fn confirm(&mut self, core: &Scout4All) -> bool {
        if !self.confirmable() {
            return false;
        }
        let ArchiveRelink::Planned { plan, .. } = self else {
            return false;
        };
        let (found, left) = (plan.found.clone(), plan.left.clone());
        let count = found.len();
        let failed = core.relink_videos(found).err().map(|e| e.to_string());
        *self = ArchiveRelink::Over {
            linked: if failed.is_some() { 0 } else { count },
            left,
            failed,
        };
        true
    }

    fn enter(&self) -> Option<Answer> {
        match self {
            _ if self.choosing() => Some(Answer::Folder),
            _ if self.confirmable() => Some(Answer::Confirm),
            ArchiveRelink::Over { .. } => Some(Answer::Close),
            _ => None,
        }
    }

    /// What Enter does here, in words.
    fn yes<'a>(&self, s: &'a Strings) -> Option<(Answer, &'a str)> {
        self.enter().map(|answer| {
            let what = match answer {
                Answer::Folder => s.relink_choose_folder,
                Answer::Confirm => s.relink_yes,
                Answer::Close => s.close,
            };
            (answer, what)
        })
    }

    /// Whether there's something to cancel, or only to close.
    fn cancellable(&self) -> bool {
        self.choosing() || self.confirmable()
    }

    pub fn key(&self, ck: KeyCombination) -> Option<Answer> {
        match ck {
            k if k == BACK_KEY => Some(Answer::Close),
            k if k == key!(enter) => self.enter(),
            _ => None,
        }
    }

    pub fn hints(&self, s: &Strings) -> Vec<(String, String)> {
        let back = match self.cancellable() {
            true => s.cancel,
            false => s.close,
        };
        self.yes(s)
            .map(|(_, what)| ("Enter", what))
            .into_iter()
            .chain([("Esc", back)])
            .map(|(key, what)| (key.to_string(), what.to_string()))
            .collect()
    }

    /// What is told here, and how serious each part is.
    pub fn said(&self, s: &Strings) -> Vec<(Level, String)> {
        match self {
            ArchiveRelink::Asked(missing) if missing.is_empty() => {
                vec![(Level::Info, s.relink_nothing.to_string())]
            }
            ArchiveRelink::Asked(missing) => vec![(
                Level::Info,
                ui::fill(s.relink_archive_ask, &[missing_listed(missing, s)]),
            )],
            ArchiveRelink::Planned { plan, archive } => {
                let found = (!plan.found.is_empty()).then(|| {
                    let listed = found_listed(&plan.found, archive, s);
                    (Level::Info, ui::fill(s.relink_preview, &[listed]))
                });
                found.into_iter().chain(left_said(&plan.left, s)).collect()
            }
            ArchiveRelink::Over {
                linked,
                left,
                failed,
            } => {
                let outcome = match failed {
                    Some(why) => (Level::Error, why.clone()),
                    None => (Level::Info, s.count(s.relinked_files, *linked)),
                };
                [outcome].into_iter().chain(left_said(left, s)).collect()
            }
        }
    }

    pub fn view<'a>(&self, s: &'static Strings, c: Colors) -> Element<'a, Answer> {
        let answers = match (self.cancellable(), self.yes(s)) {
            (true, Some((answer, what))) => ui::answers(
                Some((theme::icons::CLOSE, s.cancel, Answer::Close)),
                theme::icons::VIDEO,
                what,
                Some(answer),
                c,
            ),
            _ => ui::pill(s.close, false, Some(Answer::Close), c),
        };
        dialog(
            s.relink_archive,
            column![banners(self.said(s), c), answers],
            c,
        )
    }
}
