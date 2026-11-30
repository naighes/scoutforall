//! The page of the settings for the archives: the one the app works on,
//! chosen among them, new ones and their names. The default one keeps its
//! own.

use {
    crate::{
        form::{self, Field, Form},
        strings::Strings,
        theme::{self, Colors, SIZE_BODY, SIZE_SMALL},
        ui,
    },
    iced::{
        Alignment, Element, Length,
        widget::{Column, Id, container, row, scrollable, text},
    },
    scout4all_keys::{BACK_KEY, KeyCombination, key},
    scout4all_mobile::{LocalArchiveEntry, MobileError, Scout4All},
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

pub struct ArchiveList {
    core: Arc<Scout4All>,
    listed: Vec<LocalArchiveEntry>,
    selected: usize,
    editor: Option<Editor>,
    pub error: Option<String>,
}

impl ArchiveList {
    pub fn new(core: Arc<Scout4All>) -> ArchiveList {
        let mut list = ArchiveList {
            core,
            listed: vec![],
            selected: 0,
            editor: None,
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

    /// The name left as it was.
    pub fn leave(&mut self) {
        self.editor = None;
    }

    /// The language changed: the names the app gives, in its words.
    pub fn relabel(&mut self) {
        self.editor = None;
        self.reload();
    }

    pub fn focus_id(&self) -> Option<Id> {
        self.editor.as_ref().map(|editor| editor.form.focus_id())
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

    pub fn update(&mut self, s: &Strings, message: Message) -> Outcome {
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
            (_, _) => Outcome::Stay,
        }
    }

    pub fn key(&mut self, s: &Strings, ck: KeyCombination) -> Outcome {
        if let Some(editor) = &mut self.editor {
            let outcome = editor.form.key(ck);
            self.form_outcome(outcome);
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
            _ => {}
        }
        Outcome::Stay
    }

    pub fn hints(&self, s: &Strings) -> Vec<(String, String)> {
        if let Some(editor) = &self.editor {
            return editor.form.on_field(s, Form::hints(s));
        }
        let created = self
            .listed
            .get(self.selected)
            .is_some_and(|a| a.id.is_some());
        [
            ("⇧⇥ ⇥", s.page),
            ("↑ ↓", ""),
            ("Enter", s.open),
            ("n", s.new_archive),
            ("e", s.rename_archive),
            ("Esc", s.back),
        ]
        .into_iter()
        // the default one keeps its name
        .filter(|(key, _)| *key != "e" || created)
        .map(|(key, what)| (key.to_string(), what.to_string()))
        .collect()
    }

    pub fn view<'a>(&'a self, s: &'static Strings, c: Colors) -> Element<'a, Message> {
        if let Some(editor) = &self.editor {
            return editor.form.view(s, c, Message::Form, None);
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
            .push(rename)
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
