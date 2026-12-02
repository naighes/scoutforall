//! The page of the settings for the archives: the one the app works on,
//! chosen among them, new ones, their names and their deletion. The default
//! one keeps its name and is never deleted, nor is the open one.

use {
    crate::{
        archive_copy_out::{self, CopyOut},
        archive_export::{self, ArchiveExport},
        archive_import::{self, ArchiveImport},
        archive_relink::{self, ArchiveRelink},
        collect::Collect,
        form::{self, Field, Form},
        general::{self, Scroll},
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
    scout4all_mobile::{
        ExportedArchive, LocalArchiveEntry, LocalArchiveVideos, MobileError, Scout4All,
    },
    std::{path::PathBuf, sync::Arc},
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
    /// what's said closed, or the copies asked to stop
    CloseCollect,
    StopCollect,
    KeepCollect,
    /// the missing videos of the open archive: which they are, then what
    /// would be found, to confirm
    Relink,
    RelinkAnswer(archive_relink::Answer),
    /// the videos copied out of the open archive: what there is, to confirm
    CopyOut,
    CopyOutAnswer(archive_copy_out::Answer),
    /// the open archive exported: what goes in the file, to confirm
    Export,
    ExportAnswer(archive_export::Answer),
    /// a whole archive to import: its file to choose
    Import,
    ImportAnswer(archive_import::Answer),
    /// how far the copies, the export or the import are
    Tick,
}

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Stay,
    /// the settings left
    Close,
    /// the app to work on this archive, none for the default one
    Choose(Option<String>),
    /// the file of a whole archive to choose
    PickArchive,
    /// the folder of the missing videos to choose
    PickRelinkFolder,
    /// the folder to copy the videos out to
    PickCopyFolder,
    /// the file of the open archive made: to share, or to save
    Exported {
        file: ExportedArchive,
        share: bool,
    },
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
    relink: Option<ArchiveRelink>,
    copy_out: Option<CopyOut>,
    export: Option<ArchiveExport>,
    import: Option<ArchiveImport>,
    /// what a key asks of the text of a dialog about the videos
    scroll: Option<Scroll>,
    /// why the videos can't be collected or found again now
    held: Option<&'static str>,
    /// matches point to copies made or files found here: what's open has
    /// the paths of before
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
            relink: None,
            copy_out: None,
            export: None,
            import: None,
            scroll: None,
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
        self.editor.is_some() || self.import.as_ref().is_some_and(ArchiveImport::naming)
    }

    /// A deletion, an export or an import asked, or the videos being
    /// collected or found again: Tab does nothing.
    pub fn confirming(&self) -> bool {
        self.deletion.is_some()
            || self.collect.is_some()
            || self.relink.is_some()
            || self.copy_out.is_some()
            || self.export.is_some()
            || self.import.is_some()
    }

    /// The videos being copied or an archive being exported or imported:
    /// not to be left behind. Which, in words.
    pub fn busy(&self, s: &Strings) -> Option<&'static str> {
        let collecting = self.collect.as_ref().is_some_and(Collect::running)
            || self.copy_out.as_ref().is_some_and(CopyOut::running);
        let exporting = self.export.as_ref().is_some_and(ArchiveExport::running);
        let importing = self.import.as_ref().is_some_and(ArchiveImport::running);
        match (collecting, exporting, importing) {
            (true, _, _) => Some(s.copy_in_progress),
            (false, true, _) => Some(s.export_in_progress),
            (false, false, true) => Some(s.import_in_progress),
            (false, false, false) => None,
        }
    }

    /// The videos can't be collected or found again for as long as the
    /// page is open, and why.
    pub fn hold(&mut self, why: Option<&'static str>) {
        self.held = why;
    }

    /// The name left as it was, nothing deleted, collected, exported or
    /// imported.
    pub fn leave(&mut self) {
        self.editor = None;
        self.deletion = None;
        self.collect.take_if(|c| !c.running());
        self.relink = None;
        self.copy_out.take_if(|c| !c.running());
        self.export.take_if(|e| !e.running());
        self.import.take_if(|i| !i.running());
    }

    /// The language changed: the names the app gives, in its words.
    pub fn relabel(&mut self) {
        self.leave();
        self.reload();
    }

    pub fn focus_id(&self) -> Option<Id> {
        let editor = self.editor.as_ref().map(|editor| &editor.form);
        let deletion = self.deletion.as_ref().map(|deletion| &deletion.form);
        let import = self.import.as_ref().and_then(ArchiveImport::focus_id);
        editor.or(deletion).map(Form::focus_id).or(import)
    }

    /// What a key asks of the terms of an import.
    pub fn take_scroll(&mut self) -> Option<Scroll> {
        let import = self.import.as_mut().and_then(ArchiveImport::take_scroll);
        self.scroll.take().or(import)
    }

    /// The file chosen to import: not while something else is being asked.
    pub fn picked(&mut self, s: &Strings, bytes: Arc<Vec<u8>>) {
        if self.editing() || self.confirming() {
            return;
        }
        match ArchiveImport::check(&self.core, s, bytes) {
            Ok(import) => self.import = Some(import),
            Err(e) => self.error = Some(e),
        }
    }

    /// The import over: the new archive listed and selected, not opened.
    fn import_over(&mut self, done: Option<archive_import::Done>) {
        match done {
            None => {}
            Some(archive_import::Done::Imported(id)) => {
                self.import = None;
                self.reload();
                self.select(&id);
            }
            Some(archive_import::Done::Over(why)) => {
                self.import = None;
                self.error = why;
            }
        }
    }

    /// The row of the archive `id`.
    fn select(&mut self, id: &str) {
        self.selected = self
            .listed
            .iter()
            .position(|a| a.id.as_deref() == Some(id))
            .unwrap_or(0);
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

    fn ask_relink(&mut self) {
        match self.held {
            Some(why) => self.error = Some(why.to_string()),
            None => match ArchiveRelink::ask(&self.core) {
                Ok(relink) => self.relink = Some(relink),
                Err(e) => self.error = Some(e),
            },
        }
    }

    /// The folder chosen, none when left: what would be found in it.
    pub fn relink_folder(&mut self, folder: Option<PathBuf>) {
        if let (Some(relink), Some(folder)) = (&mut self.relink, folder) {
            self.error = relink.look_in(&self.core, &folder).err();
        }
    }

    fn answer_relink(&mut self, answer: archive_relink::Answer) -> Outcome {
        let Some(relink) = &mut self.relink else {
            return Outcome::Stay;
        };
        match answer {
            archive_relink::Answer::Close => self.relink = None,
            archive_relink::Answer::Folder if relink.choosing() => {
                return Outcome::PickRelinkFolder;
            }
            archive_relink::Answer::Folder => {}
            archive_relink::Answer::Confirm => self.repointed |= relink.confirm(&self.core),
        }
        Outcome::Stay
    }

    fn ask_copy_out(&mut self) {
        match self.held {
            Some(why) => self.error = Some(why.to_string()),
            None => match CopyOut::ask(&self.core) {
                Ok(copy) => self.copy_out = Some(copy),
                Err(e) => self.error = Some(e),
            },
        }
    }

    /// The folder chosen, none when left: the videos copied into it.
    pub fn copy_folder(&mut self, folder: Option<PathBuf>) {
        if let (Some(copy), Some(folder)) = (&mut self.copy_out, folder) {
            copy.start(&self.core, folder);
        }
    }

    /// Running, only stopped, as `close_collect`.
    fn answer_copy_out(&mut self, answer: archive_copy_out::Answer) -> Outcome {
        let Some(copy) = &mut self.copy_out else {
            return Outcome::Stay;
        };
        match answer {
            archive_copy_out::Answer::Folder if copy.startable() => return Outcome::PickCopyFolder,
            archive_copy_out::Answer::Folder => {}
            archive_copy_out::Answer::Close if copy.running() => copy.ask_stop(true),
            archive_copy_out::Answer::Close => self.copy_out = None,
            archive_copy_out::Answer::Stop => copy.cancel(),
            archive_copy_out::Answer::Keep => copy.ask_stop(false),
        }
        Outcome::Stay
    }

    /// Running, asked first whether to stop: how it ended is still to be
    /// said.
    fn close_collect(&mut self) {
        match &mut self.collect {
            Some(collect) if collect.running() => collect.ask_stop(true),
            _ => self.collect = None,
        }
    }

    fn tick(&mut self) -> Outcome {
        if let Some(collect) = &mut self.collect {
            self.repointed |= collect.finished();
        }
        if let Some(copy) = &mut self.copy_out {
            copy.finished();
        }
        let imported = self.import.as_mut().and_then(|i| i.tick(&self.core));
        self.import_over(imported);
        match self.export.as_mut().and_then(ArchiveExport::finished) {
            Some((made, share)) => {
                self.export = None;
                match made {
                    Ok(file) => Outcome::Exported { file, share },
                    Err(e) => {
                        self.error = Some(e);
                        Outcome::Stay
                    }
                }
            }
            None => Outcome::Stay,
        }
    }

    fn ask_export(&mut self) {
        match ArchiveExport::ask(&self.core) {
            Ok(export) => self.export = Some(export),
            Err(e) => self.error = Some(e),
        }
    }

    /// Nothing of the export taken once it's being made.
    fn answer_export(&mut self, answer: archive_export::Answer) {
        let Some(export) = &mut self.export else {
            return;
        };
        match answer {
            _ if export.running() => {}
            archive_export::Answer::Cancel => self.export = None,
            archive_export::Answer::Contacts => {
                self.error = export.toggle_contacts(&self.core).err();
            }
            archive_export::Answer::Share => export.make(&self.core, true),
            archive_export::Answer::Save => export.make(&self.core, false),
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
                self.select(&id);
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
        // an import takes only its answers
        if let Some(import) = &mut self.import {
            return match message {
                Message::ImportAnswer(answer) => {
                    let done = import.answer(answer);
                    self.import_over(done);
                    Outcome::Stay
                }
                Message::Tick => self.tick(),
                _ => Outcome::Stay,
            };
        }
        // the export asked takes only its answers
        if self.export.is_some() {
            return match message {
                Message::ExportAnswer(answer) => {
                    self.answer_export(answer);
                    Outcome::Stay
                }
                Message::Tick => self.tick(),
                _ => Outcome::Stay,
            };
        }
        // the videos collected take only their answers
        if self.collect.is_some() {
            match message {
                Message::StartCollect => self.start_collect(),
                Message::CloseCollect => self.close_collect(),
                Message::StopCollect => self.collect.iter().for_each(Collect::cancel),
                Message::KeepCollect => self.collect.iter_mut().for_each(|c| c.ask_stop(false)),
                Message::Tick => return self.tick(),
                _ => {}
            }
            return Outcome::Stay;
        }
        // the videos copied out take only their answers
        if self.copy_out.is_some() {
            return match message {
                Message::CopyOutAnswer(answer) => self.answer_copy_out(answer),
                Message::Tick => self.tick(),
                _ => Outcome::Stay,
            };
        }
        // the videos found again take only their answers
        if self.relink.is_some() {
            return match message {
                Message::RelinkAnswer(answer) => self.answer_relink(answer),
                _ => Outcome::Stay,
            };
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
            (Message::CopyOut, None) => {
                self.ask_copy_out();
                Outcome::Stay
            }
            (Message::Relink, None) => {
                self.ask_relink();
                Outcome::Stay
            }
            (Message::Export, None) => {
                self.ask_export();
                Outcome::Stay
            }
            (Message::Import, None) => Outcome::PickArchive,
            (Message::Delete(i), None) => {
                self.ask_deletion(s, i);
                Outcome::Stay
            }
            (_, _) => Outcome::Stay,
        }
    }

    pub fn key(&mut self, s: &Strings, ck: KeyCombination) -> Outcome {
        if let Some(import) = &mut self.import {
            let done = import.key(ck);
            self.import_over(done);
            return Outcome::Stay;
        }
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
        if let Some(export) = &self.export {
            if let Some(answer) = export.key(ck) {
                self.answer_export(answer);
            }
            return Outcome::Stay;
        }
        if let Some(collect) = &self.collect {
            match (ck, collect) {
                (k, Collect::Asked { .. }) if k == key!(enter) && collect.startable() => {
                    self.start_collect()
                }
                (k, Collect::Over { .. }) if k == key!(enter) => self.close_collect(),
                (k, _) if k == key!(enter) && collect.asking() => {
                    self.collect.iter().for_each(Collect::cancel)
                }
                (k, _) if k == BACK_KEY && collect.asking() => {
                    self.collect.iter_mut().for_each(|c| c.ask_stop(false))
                }
                (k, _) if k == BACK_KEY => self.close_collect(),
                (k, _) => self.scroll = general::scrolling(k),
            }
            return Outcome::Stay;
        }
        if let Some(copy) = &self.copy_out {
            return match copy.key(ck) {
                Some(answer) => self.answer_copy_out(answer),
                None => {
                    self.scroll = general::scrolling(ck);
                    Outcome::Stay
                }
            };
        }
        if let Some(relink) = &self.relink {
            return match relink.key(ck) {
                Some(answer) => self.answer_relink(answer),
                None => {
                    self.scroll = general::scrolling(ck);
                    Outcome::Stay
                }
            };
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
            k if k == key!(i) => return Outcome::PickArchive,
            k if k == key!(e) => self.rename(s, self.selected),
            k if k == key!(v) => self.ask_collect(),
            k if k == key!(l) => self.ask_relink(),
            k if k == key!(o) => self.ask_copy_out(),
            k if k == key!(x) => self.ask_export(),
            k if k == key!(backspace) || k == key!(delete) => self.ask_deletion(s, self.selected),
            _ => {}
        }
        Outcome::Stay
    }

    pub fn hints(&self, s: &Strings) -> Vec<(String, String)> {
        if let Some(import) = &self.import {
            return import.hints(s);
        }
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
        if let Some(export) = &self.export {
            return export.hints(s);
        }
        if let Some(collect) = &self.collect {
            let enter = match collect {
                Collect::Running(_) if collect.asking() => Some(s.stop_copy),
                Collect::Asked { .. } if collect.startable() => Some(s.collect_yes),
                Collect::Over { .. } => Some(s.close),
                _ => None,
            };
            let back = match collect {
                Collect::Over { .. } => s.close,
                Collect::Running(_) if collect.asking() => s.keep_copying,
                _ => s.cancel,
            };
            return general::scrolling_hints()
                .into_iter()
                .chain(
                    enter
                        .map(|what| ("Enter", what))
                        .into_iter()
                        .chain([("Esc", back)])
                        .map(|(key, what)| (key.to_string(), what.to_string())),
                )
                .collect();
        }
        if let Some(copy) = &self.copy_out {
            return general::scrolling_hints()
                .into_iter()
                .chain(copy.hints(s))
                .collect();
        }
        if let Some(relink) = &self.relink {
            return general::scrolling_hints()
                .into_iter()
                .chain(relink.hints(s))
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
            ("i", s.import_local_archive),
            ("e", s.rename_archive),
            ("⌫", s.delete_archive),
            // of the open one, whatever the row
            ("v", s.collect_videos),
            ("o", s.copy_videos_out),
            ("l", s.relink_archive),
            ("x", s.export_local_archive),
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
        if let Some(import) = &self.import {
            return import.view(s, c).map(Message::ImportAnswer);
        }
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
        if let Some(export) = &self.export {
            return export.view(s, c).map(Message::ExportAnswer);
        }
        if let Some(collect) = &self.collect {
            return collect.view(
                s,
                c,
                Message::StartCollect,
                Message::CloseCollect,
                Message::StopCollect,
                Message::KeepCollect,
            );
        }
        if let Some(copy) = &self.copy_out {
            return copy.view(s, c).map(Message::CopyOutAnswer);
        }
        if let Some(relink) = &self.relink {
            return relink.view(s, c).map(Message::RelinkAnswer);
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
            // of the open one, under its row, with its name: they are not
            // for the whole page nor for the row above
            let actions = archive.open.then(|| {
                let title = ui::fill(s.archive_actions, std::slice::from_ref(&archive.name));
                Column::new()
                    .push(ui::section(&title, c))
                    .push(
                        row![
                            ui::pill(s.collect_videos, false, Some(Message::Collect), c),
                            ui::pill(s.copy_videos_out, false, Some(Message::CopyOut), c),
                            ui::pill(s.relink_archive, false, Some(Message::Relink), c),
                            ui::pill(s.export_local_archive, false, Some(Message::Export), c),
                        ]
                        .spacing(8)
                        .wrap(),
                    )
                    .spacing(6)
                    .padding(iced::Padding {
                        left: 12.0,
                        ..iced::Padding::ZERO
                    })
            });
            let line = row![ui::box_row(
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
            .push(delete)
            .spacing(4)
            .align_y(Alignment::Center);
            Column::new().push(line).push(actions).spacing(6).into()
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
                vec![
                    ui::pill(s.new_archive, false, Some(Message::New), c),
                    ui::pill(s.import_local_archive, false, Some(Message::Import), c),
                ],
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
        crate::{notice::Level, strings::strings},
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

    fn collecting(list: &ArchiveList) -> bool {
        list.busy(strings(LanguageEnum::It)).is_some()
    }

    /// Said first what there is, the folder asked, the copies made there and
    /// told; nothing to copy, nothing asked.
    #[test]
    fn the_videos_of_the_archive_copied_out_to_the_folder_chosen() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let empty = tempfile::tempdir().unwrap();
        let mut nothing = list(&empty);
        nothing.key(s, key!(o));
        let told = nothing.copy_out.as_ref().map(|c| c.said(s)).unwrap();
        assert_eq!(told, [(Level::Info, s.copy_out_nothing.to_string())]);
        assert_eq!(nothing.key(s, key!(enter)), Outcome::Stay);

        // the folder of the default archive is the one of the data
        let held = dir.path().join(".videos");
        std::fs::create_dir_all(&held).unwrap();
        std::fs::write(held.join("gara.mp4"), b"video").unwrap();
        let mut list = with_videos(&dir, &[&held.join("gara.mp4")]);
        let out = tempfile::tempdir().unwrap();

        list.key(s, key!(o));
        assert!(list.confirming() && !collecting(&list));
        assert_eq!(list.key(s, key!(enter)), Outcome::PickCopyFolder);
        list.copy_folder(None);
        assert!(!collecting(&list));
        list.copy_folder(Some(out.path().to_path_buf()));
        while collecting(&list) {
            list.update(s, Message::Tick);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }

        assert_eq!(
            std::fs::read(out.path().join("gara.mp4")).unwrap(),
            b"video"
        );
        let told = list.copy_out.as_ref().map(|c| c.said(s)).unwrap();
        assert!(
            told.iter().all(|(level, _)| *level == Level::Info),
            "{told:?}"
        );
        list.key(s, key!(enter));
        assert!(!list.confirming());
    }

    /// As for the collecting: Esc asks first, Esc goes on, Enter stops.
    #[test]
    fn esc_while_copying_out_asks_before_stopping() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let held = dir.path().join(".videos");
        std::fs::create_dir_all(&held).unwrap();
        std::fs::write(held.join("gara.mp4"), b"video").unwrap();
        let mut list = with_videos(&dir, &[&held.join("gara.mp4")]);
        let out = tempfile::tempdir().unwrap();
        let asking = |list: &ArchiveList| list.copy_out.as_ref().is_some_and(CopyOut::asking);

        list.key(s, key!(o));
        list.copy_folder(Some(out.path().to_path_buf()));
        assert!(collecting(&list) && !asking(&list));
        list.key(s, BACK_KEY);
        assert!(collecting(&list) && asking(&list));
        list.key(s, BACK_KEY);
        assert!(!asking(&list));
        list.update(s, Message::CopyOutAnswer(archive_copy_out::Answer::Close));
        assert!(asking(&list));
        list.key(s, key!(enter));
        while collecting(&list) {
            list.update(s, Message::Tick);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert!(matches!(list.copy_out, Some(CopyOut::Over { .. })));
    }

    #[test]
    fn without_a_server_the_export_names_no_choice_about_the_statistics() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let mut list = list(&dir);

        list.key(s, key!(x));

        let told = list.export.as_ref().map(|e| e.said(s)).unwrap();
        let said = |what: &str| told.iter().any(|l| l.as_str() == what);
        assert!(said(s.export_left_out_without_statistics), "{told:?}");
        assert!(!said(s.export_left_out), "{told:?}");
    }

    /// What goes in the file told first, the contacts as chosen; made, not
    /// left behind, then given to share or save.
    #[test]
    fn the_open_archive_exported_once_confirmed() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let mut list = with_videos(&dir, &[&dir.path().join("lost.mp4")]);

        list.key(s, key!(x));
        assert!(list.confirming() && !collecting(&list));
        let told = list.export.as_ref().map(|e| e.said(s)).unwrap();
        assert!(told.iter().any(|l| l.contains("Partite: 1")), "{told:?}");
        assert!(
            told.iter().any(|l| l.as_str() == s.export_left_out),
            "{told:?}"
        );
        assert!(
            told.iter().any(|l| l.as_str() == s.export_without_contacts),
            "{told:?}"
        );
        // Esc leaves it, nothing made
        assert_eq!(list.key(s, BACK_KEY), Outcome::Stay);
        assert!(!list.confirming());

        // the contacts remembered
        list.update(s, Message::Export);
        list.key(s, key!(space));
        let told = list.export.as_ref().map(|e| e.said(s)).unwrap();
        assert!(
            told.iter().all(|l| l.as_str() != s.export_without_contacts),
            "{told:?}"
        );
        assert!(list.core.archive_contacts());
        // nothing else while it's asked
        list.update(s, Message::Delete(0));
        assert_eq!(list.update(s, Message::Choose(0)), Outcome::Stay);

        list.key(s, key!(s));
        assert_eq!(list.busy(s), Some(s.export_in_progress));
        list.leave();
        assert_eq!(list.key(s, BACK_KEY), Outcome::Stay);
        assert!(collecting(&list), "not left behind");
        let made = (0..1000).find_map(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            match list.update(s, Message::Tick) {
                Outcome::Exported { file, share } => Some((file, share)),
                _ => None,
            }
        });
        let (file, share) = made.unwrap();
        assert!(!share);
        assert!(file.file_name.ends_with(".zip"), "{}", file.file_name);
        list.core.check_local_archive(file.bytes).unwrap();
        assert!(!list.confirming());
        assert_eq!(list.error, None);
    }

    /// The list ticked until what's being done is over.
    fn done(list: &mut ArchiveList, s: &Strings) {
        for _ in 0..1000 {
            if !collecting(list) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            list.update(s, Message::Tick);
        }
        panic!("still going");
    }

    /// Checked, the terms shown again, then the name written: refused, told
    /// under it; the new archive selected, not opened.
    #[test]
    fn a_whole_archive_imported_with_a_new_name() {
        let s = strings(LanguageEnum::It);
        let main = labels(LanguageEnum::It).main_archive;
        let dir = tempfile::tempdir().unwrap();
        let mut list = with_videos(&dir, &[&dir.path().join("lost.mp4")]);
        let file = Arc::new(list.core.export_local_archive().unwrap().bytes);
        let accepted = list.core.analytics_enabled();

        assert_eq!(list.key(s, key!(i)), Outcome::PickArchive);
        assert_eq!(list.update(s, Message::Import), Outcome::PickArchive);
        list.picked(s, file.clone());
        assert_eq!(list.busy(s), Some(s.import_in_progress));
        list.leave();
        assert_eq!(list.key(s, BACK_KEY), Outcome::Stay);
        assert!(collecting(&list), "not left behind");
        done(&mut list, s);

        // the terms: Esc leaves everything as it was
        assert!(list.confirming() && !list.editing());
        assert!(list.hints(s).iter().any(|(_, what)| what == s.accept_terms));
        list.key(s, key!(down));
        assert!(list.take_scroll().is_some());
        list.key(s, BACK_KEY);
        assert!(!list.confirming());
        assert_eq!((list.listed.len(), &list.error), (1, &None));

        list.picked(s, file);
        done(&mut list, s);
        list.key(s, key!(enter));
        assert!(list.editing() && list.focus_id().is_some());
        // nothing else while it's asked
        list.update(s, Message::Delete(0));
        assert_eq!(list.update(s, Message::Choose(0)), Outcome::Stay);
        // the name written in the form of the import
        let message = |text: &str| {
            Message::ImportAnswer(archive_import::Answer::Form(form::Message::Input(
                0,
                text.into(),
            )))
        };
        list.update(s, message(main));
        list.key(s, key!(enter));
        done(&mut list, s);
        assert!(list.editing(), "{:?}", list.error);
        assert_eq!(list.listed.len(), 1);

        list.update(s, message("Stagione"));
        list.key(s, key!(enter));
        done(&mut list, s);
        assert!(!list.confirming());
        assert_eq!(list.error, None);
        assert_eq!(names(&list), [main, "Stagione"]);
        assert_eq!(list.selected, 1);
        assert!(!list.listed[1].open);
        assert_eq!(list.core.analytics_enabled(), accepted);
    }

    /// A file that isn't a whole archive refused before the terms.
    #[test]
    fn a_file_not_of_a_whole_archive_refused() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let mut list = list(&dir);

        list.picked(s, Arc::new(b"not a zip".to_vec()));
        done(&mut list, s);
        assert!(!list.confirming());
        assert!(list.error.is_some());
        assert_eq!(list.listed.len(), 1);
    }

    /// The file of a team or of a match refused before the terms, saying
    /// where it is imported.
    #[test]
    fn the_file_of_a_match_sent_where_it_is_imported() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let (core, team, m) = crate::video::screen_tests::imported(&dir);
        let file = core.export_match(team, m).unwrap().bytes;
        let mut list = ArchiveList::new(core);

        list.picked(s, Arc::new(file));
        done(&mut list, s);
        assert!(!list.confirming());
        assert_eq!(
            list.error.as_deref(),
            Some(labels(LanguageEnum::It).partial_archive_file)
        );
    }

    /// A match of the default archive with a video outside it, and one
    /// gone.
    fn with_videos(dir: &tempfile::TempDir, paths: &[&std::path::Path]) -> ArchiveList {
        let (core, team, m) = crate::video::screen_tests::imported(dir);
        let files = paths
            .iter()
            .map(|p| NewVideoFile {
                sha256: None,
                size: None,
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

    /// Esc while copying doesn't stop it at once: it asks, Esc goes on,
    /// Enter stops.
    #[test]
    fn esc_while_collecting_asks_before_stopping() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let original = outside.path().join("gara.mp4");
        std::fs::write(&original, b"video").unwrap();
        let mut list = with_videos(&dir, &[&original]);
        let asking = |list: &ArchiveList| list.collect.as_ref().is_some_and(Collect::asking);

        list.key(s, key!(v));
        list.key(s, key!(enter));
        assert!(collecting(&list) && !asking(&list));
        assert!(list.hints(s).iter().all(|(_, what)| what != s.stop_copy));
        // Esc asks
        list.key(s, BACK_KEY);
        assert!(collecting(&list) && asking(&list));
        assert!(
            list.hints(s)
                .contains(&("Enter".into(), s.stop_copy.into()))
        );
        assert!(
            list.hints(s)
                .contains(&("Esc".into(), s.keep_copying.into()))
        );
        // Esc again goes on, the button of the dialog asks too
        list.key(s, BACK_KEY);
        assert!(!asking(&list));
        list.update(s, Message::CloseCollect);
        assert!(asking(&list));
        list.update(s, Message::KeepCollect);
        assert!(!asking(&list));
        // Enter stops: how it ended is said, the dialog stays
        list.key(s, BACK_KEY);
        list.key(s, key!(enter));
        done(&mut list, s);
        assert!(matches!(list.collect, Some(Collect::Over { .. })));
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
        assert!(list.confirming() && !collecting(&list));
        assert!(matches!(&list.collect, Some(c) if c.startable()));
        // Esc leaves everything as it was
        assert_eq!(list.key(s, BACK_KEY), Outcome::Stay);
        assert!(!list.confirming() && !copy.exists());

        list.update(s, Message::Collect);
        // nothing else while it's asked
        list.update(s, Message::Delete(0));
        assert_eq!(list.update(s, Message::Choose(0)), Outcome::Stay);
        list.key(s, key!(enter));
        assert!(collecting(&list));
        list.leave();
        assert!(collecting(&list), "not left behind");
        done(&mut list, s);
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
        assert!(!collecting(&list));
        assert!(list.hints(s).iter().all(|(key, _)| key != "Enter"));
    }

    /// The missing files said first, then what the folder chosen would
    /// give them: nothing changed until confirmed.
    #[test]
    fn the_missing_videos_found_again_once_confirmed() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let old = tempfile::tempdir().unwrap();
        let new = tempfile::tempdir().unwrap();
        std::fs::write(new.path().join("gara.mp4"), b"video").unwrap();
        let mut list = with_videos(
            &dir,
            &[&old.path().join("gara.mp4"), &old.path().join("lost.mp4")],
        );
        let said = |list: &ArchiveList| -> String {
            let said = list.relink.as_ref().map(|r| r.said(s)).unwrap_or_default();
            said.into_iter().map(|(_, line)| line).collect()
        };
        let missing = |list: &ArchiveList| list.core.missing_videos().unwrap().len();

        list.key(s, key!(l));
        assert!(list.confirming() && !collecting(&list));
        let told = said(&list);
        assert!(
            told.contains("gara.mp4") && told.contains("lost.mp4"),
            "{told}"
        );
        // nothing else while it's asked
        list.update(s, Message::Delete(0));
        assert_eq!(list.update(s, Message::Choose(0)), Outcome::Stay);
        assert_eq!(list.key(s, key!(enter)), Outcome::PickRelinkFolder);
        // no folder chosen: still asked
        list.relink_folder(None);
        assert_eq!(list.key(s, key!(enter)), Outcome::PickRelinkFolder);

        list.relink_folder(Some(new.path().to_path_buf()));
        let told = said(&list);
        let found = new.path().join("gara.mp4").display().to_string();
        assert!(told.contains(&found), "{told}");
        // it says which match the file is of, not only its name
        let before = s.relink_left.split("{1}").next().unwrap_or_default();
        assert!(
            told.contains(&format!("{before}lost.mp4 — Home – Visiting (")),
            "{told}"
        );
        // Esc leaves everything as it was
        assert_eq!(list.key(s, BACK_KEY), Outcome::Stay);
        assert!(!list.confirming() && !list.repointed);
        assert_eq!(missing(&list), 2);

        assert_eq!(list.update(s, Message::Relink), Outcome::Stay);
        list.relink_folder(Some(new.path().to_path_buf()));
        list.key(s, key!(enter));
        assert!(list.repointed);
        assert_eq!(missing(&list), 1);
        let told = said(&list);
        assert!(told.starts_with("1 file ricollegato"), "{told}");
        assert!(told.contains("lost.mp4"), "{told}");
        list.key(s, key!(enter));
        assert!(!list.confirming());

        // nothing in the folder: only to read
        list.key(s, key!(l));
        list.relink_folder(Some(new.path().to_path_buf()));
        assert!(list.hints(s).iter().all(|(key, _)| key != "Enter"));
        list.key(s, key!(enter));
        assert!(list.confirming());
        list.key(s, BACK_KEY);
        assert!(!list.confirming());
    }

    #[test]
    fn nothing_missing_to_find_again() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let mut list = list(&dir);

        list.key(s, key!(l));
        let said = list.relink.as_ref().map(|r| r.said(s)).unwrap();
        assert_eq!(said, [(Level::Info, s.relink_nothing.to_string())]);
        assert_eq!(list.key(s, key!(enter)), Outcome::Stay);
        assert!(list.hints(s).iter().all(|(key, _)| key != "Enter"));
        list.update(s, Message::RelinkAnswer(archive_relink::Answer::Close));
        assert!(!list.confirming());
    }

    /// The text of the dialogs about the videos is long: the keys scroll it,
    /// and the bar tells so.
    #[test]
    fn the_dialogs_about_the_videos_scroll_from_the_keyboard() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let original = outside.path().join("gara.mp4");
        std::fs::write(&original, b"video").unwrap();
        let mut list = with_videos(&dir, &[&original, &outside.path().join("lost.mp4")]);
        let scrolls = |list: &mut ArchiveList| {
            list.key(s, key!(down));
            list.take_scroll() == Some(Scroll::By(40.0))
        };

        // what is asked, and the end of the collecting
        list.key(s, key!(v));
        assert!(scrolls(&mut list));
        assert!(list.hints(s).iter().any(|(k, _)| k.contains("PgUp")));
        list.key(s, key!(enter));
        done(&mut list, s);
        assert!(matches!(list.collect, Some(Collect::Over { .. })));
        assert!(scrolls(&mut list));
        list.key(s, key!(enter));

        // the preview of the relink
        list.key(s, key!(l));
        assert!(list.relink.is_some());
        assert!(scrolls(&mut list));
        assert!(list.hints(s).iter().any(|(k, _)| k.contains("PgUp")));
    }

    #[test]
    fn the_videos_not_collected_or_found_while_held() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let mut list = list(&dir);
        list.hold(Some(s.videos_while_recording));
        for key in [key!(v), key!(l)] {
            list.error = None;
            list.key(s, key);
            assert!(!list.confirming());
            assert_eq!(list.error.as_deref(), Some(s.videos_while_recording));
        }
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
