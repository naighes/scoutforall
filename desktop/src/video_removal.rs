//! The files of videos deleted removing a match, a team or a file of a
//! match, when asked: the core says which can go (`mobile::video_removal`),
//! the choice is off every time, a second warning tells each of them, and
//! they go to the Trash. A disk without one is said before, and only there
//! they go for good: a file the Trash doesn't take stays where it is.

use {
    crate::{
        archive_list::size,
        strings::Strings,
        theme::{self, Colors, SIZE_BODY, SIZE_SMALL},
        ui,
    },
    iced::{
        Alignment, Color, Element, Length,
        widget::{Column, column, container, row, scrollable, text},
    },
    scout4all_mobile::video_removal::RemovableVideo,
    std::path::{Path, PathBuf},
};

/// A file that can go, and whether its disk has a Trash.
#[derive(Debug, Clone)]
pub struct Doomed {
    pub video: RemovableVideo,
    pub trash: bool,
}

/// What of videos is asked along a removal.
#[derive(Debug, Default)]
pub struct Removal {
    pub files: Vec<Doomed>,
    /// delete them too: off every time
    pub also: bool,
    /// the second warning shown
    pub warned: bool,
    /// the loss for good understood, asked on the warning when a file has
    /// no Trash: off every time
    pub understood: bool,
}

impl Removal {
    /// Of the files told by the core; the documents of Android, which this
    /// computer can't reach, left out.
    pub fn of(files: Vec<RemovableVideo>) -> Removal {
        let files = files
            .into_iter()
            .filter(|video| !video.document)
            .map(|video| Doomed {
                trash: has_trash(Path::new(&video.source)),
                video,
            })
            .collect();
        Removal {
            files,
            also: false,
            warned: false,
            understood: false,
        }
    }

    /// Whether the files can still be chosen: some, before the warning.
    pub fn choosing(&self) -> bool {
        !self.files.is_empty() && !self.warned
    }

    /// Whether some file goes for good: its disk has no Trash.
    pub fn for_good(&self) -> bool {
        self.files.iter().any(|f| !f.trash)
    }

    /// Whether the warning asks to understand before the answer.
    pub fn asks_to_understand(&self) -> bool {
        self.warned && self.for_good()
    }

    /// Whether the answer of the warning can be given.
    pub fn can_delete(&self) -> bool {
        !self.asks_to_understand() || self.understood
    }

    /// The choice of the files before the warning, the understanding on it.
    pub fn toggle(&mut self) {
        match (self.choosing(), self.asks_to_understand()) {
            (true, _) => self.also = !self.also,
            (false, true) => self.understood = !self.understood,
            (false, false) => {}
        }
    }

    /// The removal confirmed: the files to delete after it, or `None` when
    /// the second warning is to be answered first.
    pub fn confirm(&mut self) -> Option<Vec<Doomed>> {
        match (self.also, self.warned) {
            (true, false) => {
                self.warned = true;
                None
            }
            (true, true) if self.can_delete() => Some(self.files.clone()),
            (true, true) => None,
            (false, _) => Some(vec![]),
        }
    }

    fn bytes(&self) -> u64 {
        self.files
            .iter()
            .filter_map(|f| f.video.size)
            .fold(0, u64::saturating_add)
    }
}

/// Deletes `files`, after their removal from the app: the ones that
/// couldn't go, and why.
pub fn delete(files: Vec<Doomed>) -> Vec<String> {
    files
        .iter()
        .filter_map(|file| {
            let path = PathBuf::from(&file.video.source);
            let gone = match file.trash {
                true => to_trash(&path),
                false => std::fs::remove_file(&path).map_err(|e| e.to_string()),
            };
            gone.err().map(|why| format!("{} ({why})", path.display()))
        })
        .collect()
}

/// What to tell of the files `left` by `delete`: nothing once all gone.
pub fn not_deleted(left: &[String], s: &Strings) -> Option<String> {
    (!left.is_empty()).then(|| ui::fill(s.video_not_deleted, &[left.join(", ")]))
}

#[cfg(all(not(test), target_os = "macos"))]
fn to_trash(path: &Path) -> Result<(), String> {
    use trash::macos::{DeleteMethod, TrashContextExtMacos};
    let mut context = trash::TrashContext::new();
    // not through the Finder, which asks the permission to drive it
    context.set_delete_method(DeleteMethod::NsFileManager);
    context.delete(path).map_err(|e| e.to_string())
}

#[cfg(all(not(test), not(target_os = "macos")))]
fn to_trash(path: &Path) -> Result<(), String> {
    trash::delete(path).map_err(|e| e.to_string())
}

/// In the tests nothing goes to the Trash of who runs them: the file is
/// renamed beside itself.
#[cfg(test)]
fn to_trash(path: &Path) -> Result<(), String> {
    let mut trashed = path.as_os_str().to_owned();
    trashed.push(".trashed");
    std::fs::rename(path, trashed).map_err(|e| e.to_string())
}

/// The local disks have a Trash, created at the first use (asking the
/// system for its folder says no on a disk just plugged in); a share of
/// the network has none.
#[cfg(target_os = "macos")]
fn has_trash(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return true;
    };
    // SAFETY: `statfs` is plain data, all zeros included, filled by the
    // call from a path ended by a zero
    let local = unsafe {
        let mut disk: libc::statfs = std::mem::zeroed();
        match libc::statfs(path.as_ptr(), &mut disk) {
            0 => Some(disk.f_flags & libc::MNT_LOCAL as u32 != 0),
            _ => None,
        }
    };
    // not known: the Trash tried, and the file kept if it can't take it
    local.unwrap_or(true)
}

/// Only the fixed disks have a Recycle Bin: not the shares of the network,
/// nor the removable ones, where Windows would delete for good.
#[cfg(windows)]
fn has_trash(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumePathNameW},
        core::PCWSTR,
    };
    /// `DRIVE_FIXED`
    const FIXED: u32 = 3;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut root = [0u16; 1024];
    // SAFETY: both strings end with a zero, and `root` is written within
    // its length
    unsafe {
        GetVolumePathNameW(PCWSTR(wide.as_ptr()), &mut root).is_ok()
            && GetDriveTypeW(PCWSTR(root.as_ptr())) == FIXED
    }
}

/// The Trash of the desktops of Linux: a file it can't take stays.
#[cfg(not(any(target_os = "macos", windows)))]
fn has_trash(_path: &Path) -> bool {
    true
}

/// Under the question of a removal, the files to delete with it, or not.
pub fn choice<'a, M: Clone + 'a>(
    removal: &Removal,
    label: &str,
    toggle: M,
    s: &Strings,
    c: Colors,
) -> Element<'a, M> {
    let count = s.count(s.collect_files, removal.files.len());
    let label = ui::fill(label, &[count, size(removal.bytes())]);
    row![
        ui::mark_box(removal.also, toggle, c),
        text(label).size(SIZE_BODY),
    ]
    .spacing(8)
    .align_y(Alignment::Center)
    .into()
}

/// The question of the removal of a match or of a team, `what` goes: the
/// videos to delete with it under it, then the second warning on them.
pub fn question<'a, M: Clone + 'a>(
    removal: &Removal,
    what: &str,
    toggle: M,
    on_yes: M,
    on_no: M,
    s: &Strings,
    c: Colors,
) -> Element<'a, M> {
    match (removal.warned, removal.files.is_empty()) {
        (true, _) => warning(removal, s, toggle, on_yes, on_no, c),
        (false, true) => ui::confirm_deletion(s, what, on_yes, on_no, c),
        (false, false) => ui::confirm_deletion_typed(
            s,
            what,
            choice(removal, s.video_delete_too, toggle, s, c),
            s.delete,
            Some(on_yes),
            on_no,
            c,
        ),
    }
}

/// The keys of the question.
pub fn hints(removal: &Removal, s: &Strings) -> Vec<(String, String)> {
    let yes = match removal.warned {
        true => s.video_delete_yes,
        false => s.delete,
    };
    [
        removal
            .can_delete()
            .then(|| ("Enter".to_string(), yes.to_string())),
        removal
            .choosing()
            .then(|| ("v".to_string(), s.video_also.to_string())),
        removal
            .asks_to_understand()
            .then(|| ("v".to_string(), s.video_understood_key.to_string())),
        Some(("Esc".to_string(), s.cancel.to_string())),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// What the answer of the question on a file is called: delete only when
/// the file goes, otherwise it is only taken off the match.
pub fn file_yes<'a>(removal: &Removal, s: &'a Strings) -> &'a str {
    match removal.also {
        true => s.delete,
        false => s.video_take_off,
    }
}

/// The question on a file the archive holds taken off a match: whether to
/// delete it too, then the second warning on it.
pub fn file_question<'a, M: Clone + 'a>(
    removal: &Removal,
    toggle: M,
    on_yes: M,
    on_no: M,
    s: &Strings,
    c: Colors,
) -> Element<'a, M> {
    if removal.warned {
        return warning(removal, s, toggle, on_yes, on_no, c);
    }
    let name = removal
        .files
        .first()
        .map(|f| f.video.name.clone())
        .unwrap_or_default();
    let question = ui::panel(
        None,
        column![
            text(s.video_remove_title)
                .size(22)
                .font(theme::fonts().bold),
            ui::body(ui::fill(s.video_remove_text, &[name])),
            choice(removal, s.video_delete_file_too, toggle, s, c),
            ui::answers_with(
                Some((theme::icons::CLOSE, s.cancel, on_no)),
                vec![],
                theme::icons::CLOSE,
                file_yes(removal, s),
                Some(on_yes),
                c,
            ),
        ]
        .spacing(18),
        c,
    );
    container(container(question).max_width(560))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
}

/// What the second warning says of a file: its name and weight, where it
/// is, and what to know.
fn told(file: &Doomed, s: &Strings) -> (String, String, Vec<String>) {
    let video = &file.video;
    let head = match video.size {
        Some(bytes) => format!("{} · {}", video.name, size(bytes)),
        None => video.name.clone(),
    };
    let users: Vec<String> = video
        .left_without
        .iter()
        .map(|u| format!("{} – {} ({})", u.team, u.opponent, s.day(&u.day)))
        .collect();
    let notes = [
        (!video.in_archive).then(|| s.video_outside_archive.to_string()),
        (!users.is_empty()).then(|| ui::fill(s.video_left_without, &[users.join(", ")])),
        (!file.trash).then(|| s.video_no_trash.to_string()),
    ]
    .into_iter()
    .flatten()
    .collect();
    (head, video.source.clone(), notes)
}

/// The second warning, before the files go: each of them, what may be
/// lost elsewhere, and whether they can be taken back.
pub fn warning<'a, M: Clone + 'a>(
    removal: &Removal,
    s: &Strings,
    toggle: M,
    on_yes: M,
    on_no: M,
    c: Colors,
) -> Element<'a, M> {
    let danger = Colors {
        accent: c.danger,
        on_accent: Color::WHITE,
        ..c
    };
    let lines = removal.files.iter().map(|file| {
        let (head, source, notes) = told(file, s);
        let notes = notes
            .into_iter()
            .map(|note| text(note).size(SIZE_SMALL).color(c.danger).into());
        column![
            text(head).size(SIZE_BODY).font(theme::fonts().bold),
            text(source).size(SIZE_SMALL).color(c.muted),
        ]
        .extend(notes)
        .spacing(2)
        .into()
    });
    let files = container(scrollable(
        Column::with_children(lines).spacing(10).width(Length::Fill),
    ))
    .max_height(260);
    let trash = removal
        .files
        .iter()
        .any(|f| f.trash)
        .then(|| ui::body(s.video_to_trash));
    let for_good = removal.for_good().then(|| {
        ui::body(s.irreversible)
            .font(theme::fonts().bold)
            .color(c.danger)
    });
    let understood = removal.for_good().then(|| {
        row![
            ui::mark_box(removal.understood, toggle, c),
            text(s.video_understood).size(SIZE_BODY),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
    });
    let question = ui::panel(
        None,
        column![
            row![
                ui::icon(theme::icons::WARNING_OUTLINE, 30.0, c.danger),
                text(s.video_deletion_title)
                    .size(22)
                    .font(theme::fonts().bold)
                    .color(c.danger),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            ui::body(s.video_deletion_text).font(theme::fonts().bold),
            files,
        ]
        .push(trash)
        .push(for_good)
        .push(understood)
        .push(ui::answers_with(
            Some((theme::icons::CLOSE, s.cancel, on_no)),
            vec![],
            theme::icons::DELETE,
            s.video_delete_yes,
            removal.can_delete().then_some(on_yes),
            danger,
        ))
        .spacing(14),
        c,
    );
    container(container(question).max_width(640))
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::Center)
        .align_y(Alignment::Center)
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use scout4all_core::shapes::enums::LanguageEnum;
    use scout4all_mobile::video::VideoUser;

    fn video(source: &str, document: bool) -> RemovableVideo {
        RemovableVideo {
            path: source.into(),
            source: source.into(),
            name: "gara.mp4".into(),
            document,
            in_archive: false,
            size: Some(2_000_000),
            left_without: vec![VideoUser {
                team: "Italia".into(),
                opponent: "Polonia".into(),
                day: "2026-11-26".into(),
            }],
        }
    }

    /// The answer says delete only when the file goes, in every language.
    #[test]
    fn the_answer_says_delete_only_when_the_file_goes() {
        for language in [
            LanguageEnum::En,
            LanguageEnum::It,
            LanguageEnum::Pt,
            LanguageEnum::Pl,
            LanguageEnum::Ja,
        ] {
            let s = crate::strings::strings(language);
            let mut removal = Removal::of(vec![video("/a.mp4", false)]);
            assert_eq!(file_yes(&removal, s), s.video_take_off);
            removal.toggle();
            assert_eq!(file_yes(&removal, s), s.delete);
            assert_ne!(s.video_take_off, s.delete);
        }
    }

    /// Off every time, and nothing goes without the second warning.
    #[test]
    fn the_files_go_only_after_the_second_warning() {
        let mut off = Removal::of(vec![video("/a.mp4", false)]);
        assert!(!off.also);
        assert_eq!(off.confirm().map(|f| f.len()), Some(0));

        let mut on = Removal::of(vec![video("/a.mp4", false)]);
        on.toggle();
        assert!(on.confirm().is_none() && on.warned);
        // on a disk with a Trash the warning is enough, and the key is idle
        for doomed in &mut on.files {
            doomed.trash = true;
        }
        on.toggle();
        assert!(!on.understood && on.also);
        assert_eq!(on.confirm().map(|f| f.len()), Some(1));

        // a document of Android can't be reached from here
        assert!(
            Removal::of(vec![video("content://d.mp4", true)])
                .files
                .is_empty()
        );
    }

    /// Where a file goes for good, the warning asks to understand: no
    /// answer before, and the same key says it.
    #[test]
    fn a_loss_for_good_is_understood_before_the_answer() {
        let mut removal = Removal::of(vec![video("/a.mp4", false)]);
        for doomed in &mut removal.files {
            doomed.trash = false;
        }
        removal.toggle();
        assert!(removal.confirm().is_none() && removal.warned);
        assert!(removal.asks_to_understand() && !removal.can_delete());
        // Enter does nothing yet
        assert!(removal.confirm().is_none());
        let s = crate::strings::strings(LanguageEnum::En);
        assert!(!hints(&removal, s).iter().any(|(k, _)| k == "Enter"));
        removal.toggle();
        assert!(removal.also && removal.understood && removal.can_delete());
        assert!(hints(&removal, s).iter().any(|(k, _)| k == "Enter"));
        assert_eq!(removal.confirm().map(|f| f.len()), Some(1));
        // taken back, the answer is off again
        removal.toggle();
        assert!(removal.confirm().is_none());
    }

    /// Where it is, what it weighs, the matches left without it, and
    /// whether it can be taken back.
    #[test]
    fn what_the_warning_says_of_a_file() {
        let s = crate::strings::strings(LanguageEnum::It);
        let file = Doomed {
            video: video("/disk/gara.mp4", false),
            trash: false,
        };
        let (head, source, notes) = told(&file, s);
        assert_eq!(head, "gara.mp4 · 2 MB");
        assert_eq!(source, "/disk/gara.mp4");
        assert_eq!(
            notes,
            [
                s.video_outside_archive.to_string(),
                ui::fill(
                    s.video_left_without,
                    &[format!("Italia – Polonia ({})", s.day("2026-11-26"))]
                ),
                s.video_no_trash.to_string(),
            ]
        );
    }

    /// To the Trash, or for good where there is none; what couldn't go is
    /// told and stays.
    #[test]
    fn the_files_deleted() {
        let s = crate::strings::strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let doomed = |name: &str, trash: bool| Doomed {
            video: video(&dir.path().join(name).display().to_string(), false),
            trash,
        };
        std::fs::write(dir.path().join("a.mp4"), b"a").unwrap();
        std::fs::write(dir.path().join("b.mp4"), b"b").unwrap();
        assert!(delete(vec![doomed("a.mp4", true)]).is_empty());
        assert!(delete(vec![doomed("b.mp4", false)]).is_empty());
        assert!(dir.path().join("a.mp4.trashed").is_file());
        assert!(!dir.path().join("b.mp4").exists());
        assert!(!dir.path().join("b.mp4.trashed").exists());
        let left = delete(vec![doomed("gone.mp4", true)]);
        assert!(not_deleted(&left, s).unwrap().contains("gone.mp4"));
        assert_eq!(not_deleted(&[], s), None);
    }
}
