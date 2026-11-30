//! The page of the settings for the archives: the one the app works on,
//! chosen among them, new ones, their names and their deletion. The default
//! one keeps its name and is never deleted, nor is the open one.

use {
    crate::{
        collect::Collect,
        form::{self, Field, Form},
        live::space,
        strings::Strings,
        theme::{self, Colors, SIZE_BODY, SIZE_SMALL},
        ui,
    },
    iced::{
        Alignment, Element, Length,
        widget::{Column, Id, container, row, scrollable, text},
    },
    scout4all_keys::{BACK_KEY, KeyCombination, key},
    scout4all_mobile::{LocalArchiveEntry, LocalArchiveVideos, MobileError, Scout4All},
    std::sync::Arc,
};

/// The field of the name in its form.
const NAME: usize = 0;

/// How wide the list is at most.
const WIDTH: f32 = 900.0;

#[derive(Debug, Clone)]
pub enum Message {
    /// the archive of the row to work on
    Choose(usize),
    New,
    Rename(usize),
    Form(form::Message),
    /// asked first
    Delete(usize),
    Confirm,
    Cancel,
    /// the videos of the open archive: what there is, to confirm
    Collect,
    StartCollect,
    /// what's said closed, or the copies stopped
    CloseCollect,
    /// how far the copies are
    Tick,
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Stay,
    /// the settings left
    Close,
    /// the app to work on this archive, none for the default one
    Choose(Option<String>),
}

/// The name being written, of a new archive or of the one with the id.
struct Editor {
    renamed: Option<String>,
    form: Form,
}

/// The archive to delete, once its name is written.
struct Deletion {
    id: String,
    name: String,
    videos: LocalArchiveVideos,
    form: Form,
}

impl Deletion {
    /// The name written, as names are told apart: whatever the case and
    /// the spaces around.
    fn named(&self) -> bool {
        self.form.text(NAME).trim().to_lowercase() == self.name.trim().to_lowercase()
    }
}

/// Neither the default one nor the open one.
fn deletable(archive: &LocalArchiveEntry) -> Option<&String> {
    archive.id.as_ref().filter(|_| !archive.open)
}

/// The size of the videos: MB under a GB, which would read as 0.
pub(crate) fn size(bytes: u64) -> String {
    match bytes {
        0..1_000_000_000 => format!("{} MB", bytes.div_ceil(1_000_000)),
        _ => format!("{} GB", space::gb(bytes)),
    }
}

/// What is deleted, in words.
fn what_goes(s: &Strings, deletion: &Deletion) -> String {
    let count = usize::try_from(deletion.videos.count).unwrap_or(usize::MAX);
    let videos = s
        .count(s.archive_videos_of, count)
        .replace("{2}", &size(deletion.videos.bytes));
    let all = ui::fill(s.delete_archive_text, std::slice::from_ref(&deletion.name));
    format!("{all}\n\n{videos}")
}

pub struct ArchiveList {
    core: Arc<Scout4All>,
    listed: Vec<LocalArchiveEntry>,
    selected: usize,
    editor: Option<Editor>,
    deletion: Option<Deletion>,
    collect: Option<Collect>,
    /// why the videos can't be collected now
    held: Option<&'static str>,
    /// matches point to copies made here: what's open has the paths of
    /// before
    pub repointed: bool,
    pub error: Option<String>,
}

impl ArchiveList {
    pub fn new(core: Arc<Scout4All>) -> ArchiveList {
        let mut list = ArchiveList {
            core,
            listed: vec![],
            selected: 0,
            editor: None,
            deletion: None,
            collect: None,
            held: None,
            repointed: false,
            error: None,
        };
        list.reload();
        list.selected = list.listed.iter().position(|a| a.open).unwrap_or(0);
        list
    }

    fn reload(&mut self) {
        match self.core.local_archives() {
            Ok(listed) => {
                self.listed = listed;
                self.selected = self.selected.min(self.listed.len().saturating_sub(1));
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    /// A name being written: it takes all the keys, Tab too.
    pub fn editing(&self) -> bool {
        self.editor.is_some()
    }

    /// A deletion asked or the videos being collected: Tab does nothing.
    pub fn confirming(&self) -> bool {
        self.deletion.is_some() || self.collect.is_some()
    }

    /// The videos being copied: not to be left behind.
    pub fn collecting(&self) -> bool {
        self.collect.as_ref().is_some_and(Collect::running)
    }

    /// The videos can't be collected for as long as the page is open, and
    /// why.
    pub fn hold(&mut self, why: Option<&'static str>) {
        self.held = why;
    }

    /// The name left as it was, nothing deleted, nothing collected.
    pub fn leave(&mut self) {
        self.editor = None;
        self.deletion = None;
        self.collect.take_if(|c| !c.running());
    }

    /// The language changed: the names the app gives, in its words.
    pub fn relabel(&mut self) {
        self.leave();
        self.reload();
    }

    pub fn focus_id(&self) -> Option<Id> {
        let editor = self.editor.as_ref().map(|editor| &editor.form);
        let deletion = self.deletion.as_ref().map(|deletion| &deletion.form);
        editor.or(deletion).map(Form::focus_id)
    }

    fn choose(&mut self, index: usize) -> Outcome {
        match self.listed.get(index) {
            Some(archive) => {
                self.selected = index;
                Outcome::Choose(archive.id.clone())
            }
            None => Outcome::Stay,
        }
    }

    fn write(&mut self, title: &str, s: &Strings, renamed: Option<String>, name: String) {
        self.editor = Some(Editor {
            renamed,
            form: Form::new(title, vec![Field::text(s.name, name)]),
        });
    }

    fn create(&mut self, s: &Strings) {
        self.write(s.new_archive, s, None, String::new());
    }

    /// Only the archives created: the default one has no id.
    fn rename(&mut self, s: &Strings, index: usize) {
        let chosen = self
            .listed
            .get(index)
            .and_then(|a| a.id.clone().map(|id| (id, a.name.clone())));
        if let Some((id, name)) = chosen {
            self.selected = index;
            self.write(s.rename_archive, s, Some(id), name);
        }
    }

    fn ask_deletion(&mut self, s: &Strings, index: usize) {
        let chosen = self
            .listed
            .get(index)
            .and_then(|a| deletable(a).map(|id| (id.clone(), a.name.clone())));
        if let Some((id, name)) = chosen {
            self.selected = index;
            match self.core.local_archive_videos(id.clone()) {
                Ok(videos) => {
                    let label = ui::fill(s.delete_archive_name, std::slice::from_ref(&name));
                    let form = Form::new(s.delete_archive, vec![Field::text(&label, "")]);
                    self.deletion = Some(Deletion {
                        id,
                        name,
                        videos,
                        form,
                    });
                }
                Err(e) => self.error = Some(e.to_string()),
            }
        }
    }

    /// Only with its name written.
    fn delete(&mut self) {
        if let Some(deletion) = self.deletion.take_if(|d| d.named()) {
            self.error = self
                .core
                .delete_local_archive(deletion.id)
                .err()
                .map(|e| e.to_string());
            self.reload();
        }
    }

    fn ask_collect(&mut self) {
        match self.held {
            Some(why) => self.error = Some(why.to_string()),
            None => match Collect::ask(&self.core) {
                Ok(collect) => self.collect = Some(collect),
                Err(e) => self.error = Some(e),
            },
        }
    }

    fn start_collect(&mut self) {
        if let Some(collect) = &mut self.collect {
            collect.start(&self.core);
        }
    }

    /// Running, only stopped: how it ended is still to be said.
    fn close_collect(&mut self) {
        match &self.collect {
            Some(collect) if collect.running() => collect.cancel(),
            _ => self.collect = None,
        }
    }

    fn tick(&mut self) {
        if let Some(collect) = &mut self.collect {
            self.repointed |= collect.finished();
        }
    }

    /// Saved, the row of the archive chosen; a name refused is told under
    /// it.
    fn save(&mut self) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let name = editor.form.text(NAME);
        let saved = match &editor.renamed {
            Some(id) => self
                .core
                .rename_local_archive(id.clone(), name)
                .map(|()| id.clone()),
            None => self.core.create_local_archive(name),
        };
        match saved {
            Ok(id) => {
                self.editor = None;
                self.reload();
                self.selected = self
                    .listed
                    .iter()
                    .position(|a| a.id.as_ref() == Some(&id))
                    .unwrap_or(0);
            }
            Err(MobileError::InvalidArchiveName { reason }) => editor.form.reject(NAME, reason),
            Err(e) => editor.form.fail(e.to_string()),
        }
    }

    fn form_outcome(&mut self, outcome: form::Outcome) {
        match outcome {
            form::Outcome::Cancel => self.editor = None,
            form::Outcome::Save => self.save(),
            form::Outcome::Stay | form::Outcome::Changed(_) => {}
        }
    }

    fn deletion_outcome(&mut self, outcome: form::Outcome) {
        match outcome {
            form::Outcome::Cancel => self.deletion = None,
            form::Outcome::Save => self.delete(),
            form::Outcome::Stay | form::Outcome::Changed(_) => {}
        }
    }

    pub fn update(&mut self, s: &Strings, message: Message) -> Outcome {
        // the videos collected take only their answers
        if self.collect.is_some() {
            match message {
                Message::StartCollect => self.start_collect(),
                Message::CloseCollect => self.close_collect(),
                Message::Tick => self.tick(),
                _ => {}
            }
            return Outcome::Stay;
        }
        // a deletion asked takes only its answer
        if let Some(deletion) = &mut self.deletion {
            match message {
                Message::Form(m) => {
                    let outcome = deletion.form.update(m);
                    self.deletion_outcome(outcome);
                }
                Message::Confirm => self.delete(),
                Message::Cancel => self.deletion = None,
                _ => {}
            }
            return Outcome::Stay;
        }
        match (message, &mut self.editor) {
            (Message::Form(m), Some(editor)) => {
                let outcome = editor.form.update(m);
                self.form_outcome(outcome);
                Outcome::Stay
            }
            (Message::Choose(i), None) => self.choose(i),
            (Message::New, None) => {
                self.create(s);
                Outcome::Stay
            }
            (Message::Rename(i), None) => {
                self.rename(s, i);
                Outcome::Stay
            }
            (Message::Collect, None) => {
                self.ask_collect();
                Outcome::Stay
            }
            (Message::Delete(i), None) => {
                self.ask_deletion(s, i);
                Outcome::Stay
            }
            (_, _) => Outcome::Stay,
        }
    }

    pub fn key(&mut self, s: &Strings, ck: KeyCombination) -> Outcome {
        if let Some(editor) = &mut self.editor {
            let outcome = editor.form.key(ck);
            self.form_outcome(outcome);
            return Outcome::Stay;
        }
        if let Some(deletion) = &mut self.deletion {
            let outcome = deletion.form.key(ck);
            self.deletion_outcome(outcome);
            return Outcome::Stay;
        }
        if let Some(collect) = &self.collect {
            match (ck, collect) {
                (k, Collect::Asked { .. }) if k == key!(enter) && collect.startable() => {
                    self.start_collect()
                }
                (k, Collect::Over { .. }) if k == key!(enter) => self.close_collect(),
                (k, _) if k == BACK_KEY => self.close_collect(),
                _ => {}
            }
            return Outcome::Stay;
        }
        let count = self.listed.len();
        match ck {
            k if k == BACK_KEY => return Outcome::Close,
            k if k == key!(down) && count > 0 => self.selected = (self.selected + 1) % count,
            k if k == key!(up) && count > 0 => {
                self.selected = self.selected.checked_sub(1).unwrap_or(count - 1)
            }
            k if k == key!(enter) => return self.choose(self.selected),
            k if k == key!(n) => self.create(s),
            k if k == key!(e) => self.rename(s, self.selected),
            k if k == key!(v) => self.ask_collect(),
            k if k == key!(backspace) || k == key!(delete) => self.ask_deletion(s, self.selected),
            _ => {}
        }
        Outcome::Stay
    }

    pub fn hints(&self, s: &Strings) -> Vec<(String, String)> {
        if let Some(editor) = &self.editor {
            return editor.form.on_field(s, Form::hints(s));
        }
        if let Some(deletion) = &self.deletion {
            return [("Enter", s.delete_archive), ("Esc", s.cancel)]
                .into_iter()
                .filter(|(key, _)| *key != "Enter" || deletion.named())
                .map(|(key, what)| (key.to_string(), what.to_string()))
                .collect();
        }
        if let Some(collect) = &self.collect {
            let enter = match collect {
                Collect::Asked { .. } if collect.startable() => Some(s.collect_yes),
                Collect::Over { .. } => Some(s.close),
                _ => None,
            };
            let back = match collect {
                Collect::Over { .. } => s.close,
                _ => s.cancel,
            };
            return enter
                .map(|what| ("Enter", what))
                .into_iter()
                .chain([("Esc", back)])
                .map(|(key, what)| (key.to_string(), what.to_string()))
                .collect();
        }
        let selected = self.listed.get(self.selected);
        let created = selected.is_some_and(|a| a.id.is_some());
        let removable = selected.and_then(deletable).is_some();
        [
            ("⇧⇥ ⇥", s.page),
            ("↑ ↓", ""),
            ("Enter", s.open),
            ("n", s.new_archive),
            ("e", s.rename_archive),
            ("⌫", s.delete_archive),
            // of the open one, whatever the row
            ("v", s.collect_videos),
            ("Esc", s.back),
        ]
        .into_iter()
        // the default one keeps its name
        .filter(|(key, _)| *key != "e" || created)
        .filter(|(key, _)| *key != "⌫" || removable)
        .map(|(key, what)| (key.to_string(), what.to_string()))
        .collect()
    }

    pub fn view<'a>(&'a self, s: &'static Strings, c: Colors) -> Element<'a, Message> {
        if let Some(editor) = &self.editor {
            return editor.form.view(s, c, Message::Form, None);
        }
        if let Some(deletion) = &self.deletion {
            return ui::confirm_deletion_typed(
                s,
                &what_goes(s, deletion),
                deletion.form.only(NAME, s, c, Message::Form),
                s.delete_archive,
                deletion.named().then_some(Message::Confirm),
                Message::Cancel,
                c,
            );
        }
        if let Some(collect) = &self.collect {
            return collect.view(s, c, Message::StartCollect, Message::CloseCollect);
        }
        let rows = self.listed.iter().enumerate().map(|(i, archive)| {
            let in_use = archive
                .open
                .then(|| text(s.archive_in_use).size(SIZE_SMALL).color(c.accent));
            let rename = archive.id.is_some().then(|| {
                ui::tip(
                    ui::icon_button(
                        theme::icons::EDIT,
                        s.rename_archive,
                        Message::Rename(i),
                        false,
                        c,
                    ),
                    s.rename_archive,
                    c,
                )
            });
            let delete = deletable(archive).map(|_| {
                ui::tip(
                    ui::icon_button(
                        theme::icons::DELETE,
                        s.delete_archive,
                        Message::Delete(i),
                        false,
                        c,
                    ),
                    s.delete_archive,
                    c,
                )
            });
            let collect = archive
                .open
                .then(|| ui::pill(s.collect_videos, false, Some(Message::Collect), c));
            row![ui::box_row(
                ui::initials(
                    archive
                        .name
                        .chars()
                        .take(1)
                        .collect::<String>()
                        .to_uppercase(),
                    c
                ),
                row![
                    text(archive.name.clone())
                        .size(SIZE_BODY)
                        .font(theme::fonts().bold)
                        .width(Length::Fill),
                ]
                .push(in_use)
                .spacing(10)
                .align_y(Alignment::Center),
                i == self.selected,
                Message::Choose(i),
                c,
            ),]
            .push(collect)
            .push(rename)
            .push(delete)
            .spacing(4)
            .align_y(Alignment::Center)
            .into()
        });
        let list = scrollable(
            Column::with_children(rows)
                .spacing(4)
                .padding(iced::Padding {
                    right: 14.0,
                    ..iced::Padding::ZERO
                }),
        )
        .height(Length::Fill);
        container(
            container(ui::panel_with(
                s.archives_page,
                vec![ui::pill(s.new_archive, false, Some(Message::New), c)],
                container(list).height(Length::Fill),
                c,
            ))
            .max_width(WIDTH),
        )
        .center_x(Length::Fill)
        .height(Length::Fill)
        .into()
    }
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        crate::strings::strings,
        scout4all_core::{localization::labels, shapes::enums::LanguageEnum},
        scout4all_mobile::{MatchSide, video::NewVideoFile},
    };

    fn list(dir: &tempfile::TempDir) -> ArchiveList {
        let core = Scout4All::for_tests_without_server(
            dir.path().to_string_lossy().into_owned(),
            "it".into(),
        )
        .unwrap();
        ArchiveList::new(core)
    }

    fn names(list: &ArchiveList) -> Vec<&str> {
        list.listed.iter().map(|a| a.name.as_str()).collect()
    }

    fn write(list: &mut ArchiveList, name: &str) {
        let message = Message::Form(form::Message::Input(NAME, name.into()));
        list.update(strings(LanguageEnum::It), message);
    }

    #[test]
    fn an_archive_created_renamed_and_chosen() {
        let s = strings(LanguageEnum::It);
        let main = labels(LanguageEnum::It).main_archive;
        let dir = tempfile::tempdir().unwrap();
        let mut list = list(&dir);
        assert_eq!(names(&list), [main]);

        list.key(s, key!(n));
        write(&mut list, "Beach");
        list.key(s, key!(enter));
        assert_eq!(names(&list), [main, "Beach"]);
        // the new one selected, the app still on the default one
        assert_eq!(list.selected, 1);
        assert!(!list.listed[1].open);

        list.key(s, key!(e));
        write(&mut list, "Under 16");
        list.key(s, key!(enter));
        assert_eq!(names(&list), [main, "Under 16"]);

        let id = list.listed[1].id.clone();
        assert!(id.is_some());
        assert_eq!(list.key(s, key!(enter)), Outcome::Choose(id));
        list.key(s, key!(up));
        assert_eq!(list.key(s, key!(enter)), Outcome::Choose(None));
    }

    #[test]
    fn a_name_refused_told_under_it() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let mut list = list(&dir);

        list.key(s, key!(n));
        write(&mut list, labels(LanguageEnum::It).main_archive);
        list.key(s, key!(enter));

        let told = list.editor.as_ref().and_then(|e| e.form.told());
        assert_eq!(
            told.as_deref(),
            Some(labels(LanguageEnum::It).archive_name_taken)
        );
        assert_eq!(list.listed.len(), 1);
        // Esc leaves the name, then the settings
        assert_eq!(list.key(s, BACK_KEY), Outcome::Stay);
        assert!(!list.editing());
        assert_eq!(list.key(s, BACK_KEY), Outcome::Close);
    }

    #[test]
    fn an_archive_deleted_once_confirmed() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let mut list = list(&dir);
        list.key(s, key!(n));
        write(&mut list, "Beach");
        list.key(s, key!(enter));
        let id = list.listed[1].id.clone().unwrap();
        let folder = dir.path().join(".archives").join(&id);
        std::fs::create_dir_all(folder.join(".videos")).unwrap();
        std::fs::write(folder.join(".videos/a.mp4"), b"mp4").unwrap();

        // Esc leaves it there
        list.key(s, key!(backspace));
        assert!(list.confirming());
        let told = list.deletion.as_ref().map(|d| what_goes(s, d)).unwrap();
        assert!(told.contains("Beach"), "{told}");
        assert!(told.contains("1 video nella sua cartella (1 MB)"), "{told}");
        assert_eq!(list.key(s, BACK_KEY), Outcome::Stay);
        assert!(!list.confirming());
        assert!(folder.exists());

        list.update(s, Message::Delete(1));
        // nothing else while it's asked
        assert_eq!(list.update(s, Message::Choose(0)), Outcome::Stay);
        assert!(list.focus_id().is_some());
        // neither Enter nor the button without the name
        for written in ["", "Beac"] {
            write(&mut list, written);
            list.key(s, key!(enter));
            list.update(s, Message::Confirm);
            assert!(list.confirming(), "{written}");
            assert!(list.hints(s).iter().all(|(key, _)| key != "Enter"));
        }
        assert!(folder.exists());

        write(&mut list, " beach ");
        list.key(s, key!(enter));
        assert!(!list.confirming());
        assert_eq!(list.error, None);
        assert_eq!(list.listed.len(), 1);
        assert_eq!(list.selected, 0);
        assert!(!folder.exists());
    }

    #[test]
    fn neither_the_default_one_nor_the_open_one_deleted() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let mut list = list(&dir);

        list.key(s, key!(backspace));
        list.update(s, Message::Delete(0));
        assert!(!list.confirming());
        assert!(list.hints(s).iter().all(|(key, _)| key != "⌫"));

        // an open one, as listed
        list.key(s, key!(n));
        write(&mut list, "Beach");
        list.key(s, key!(enter));
        list.listed[1].open = true;
        list.key(s, key!(delete));
        assert!(!list.confirming());
        assert!(list.hints(s).iter().all(|(key, _)| key != "⌫"));
    }

    /// The list ticked until the copies are over.
    fn collected(list: &mut ArchiveList, s: &Strings) {
        for _ in 0..1000 {
            if !list.collecting() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            list.update(s, Message::Tick);
        }
        panic!("still copying");
    }

    /// A match of the default archive with a video outside it, and one
    /// gone.
    fn with_videos(dir: &tempfile::TempDir, paths: &[&std::path::Path]) -> ArchiveList {
        let (core, team, m) = crate::video::screen_tests::imported(dir);
        let files = paths
            .iter()
            .map(|p| NewVideoFile {
                path: p.display().to_string(),
                name: p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            })
            .collect();
        core.clone()
            .video_review(team, m, MatchSide::A, None)
            .unwrap()
            .add_files(files, 0)
            .unwrap();
        ArchiveList::new(core)
    }

    /// Said first what there is, nothing copied until confirmed; at the end
    /// the originals still there.
    #[test]
    fn the_videos_collected_once_confirmed() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let original = outside.path().join("gara.mp4");
        std::fs::write(&original, b"video").unwrap();
        let mut list = with_videos(&dir, &[&original, &outside.path().join("lost.mp4")]);
        let copy = dir.path().join(".videos/gara.mp4");

        list.key(s, key!(v));
        assert!(list.confirming() && !list.collecting());
        assert!(matches!(&list.collect, Some(c) if c.startable()));
        // Esc leaves everything as it was
        assert_eq!(list.key(s, BACK_KEY), Outcome::Stay);
        assert!(!list.confirming() && !copy.exists());

        list.update(s, Message::Collect);
        // nothing else while it's asked
        list.update(s, Message::Delete(0));
        assert_eq!(list.update(s, Message::Choose(0)), Outcome::Stay);
        list.key(s, key!(enter));
        assert!(list.collecting());
        list.leave();
        assert!(list.collecting(), "not left behind");
        collected(&mut list, s);
        assert!(list.repointed);
        assert_eq!(std::fs::read(&copy).unwrap(), b"video");
        assert!(original.exists());
        assert!(matches!(list.collect, Some(Collect::Over { .. })));
        list.key(s, key!(enter));
        assert!(!list.confirming());

        // only the missing one left: nothing to start
        list.key(s, key!(v));
        assert!(matches!(&list.collect, Some(c) if !c.startable()));
        list.key(s, key!(enter));
        assert!(!list.collecting());
        assert!(list.hints(s).iter().all(|(key, _)| key != "Enter"));
    }

    #[test]
    fn the_videos_not_collected_while_held() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let mut list = list(&dir);
        list.hold(Some(s.collect_while_recording));
        list.key(s, key!(v));
        assert!(!list.confirming());
        assert_eq!(list.error.as_deref(), Some(s.collect_while_recording));
    }

    #[test]
    fn the_size_of_the_videos() {
        assert_eq!(size(0), "0 MB");
        assert_eq!(size(999_999_999), "1000 MB");
        assert_eq!(size(2_340_000_000), "2.3 GB");
    }

    #[test]
    fn the_default_one_keeps_its_name() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let mut list = list(&dir);

        list.key(s, key!(e));
        list.update(s, Message::Rename(0));

        assert!(!list.editing());
        assert!(list.hints(s).iter().all(|(key, _)| key != "e"));
    }
}
