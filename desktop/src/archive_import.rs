//! A whole archive imported as a new one, from the page of the archives
//! (`archive_list`): the file chosen checked first, the terms of use shown
//! again, then the name of the new archive. The file is read and written on
//! a thread.

use {
    crate::{
        form::{self, Field, Form},
        general::{self, Scroll},
        strings::Strings,
        theme::{self, Colors, SIZE_BODY},
        ui,
    },
    iced::{
        Alignment, Element, Length,
        widget::{container, text},
    },
    scout4all_keys::{BACK_KEY, KeyCombination, key},
    scout4all_mobile::{MobileError, Scout4All, Terms, whole_archive::CheckedArchive},
    std::{
        sync::{
            Arc,
            mpsc::{self, Receiver, TryRecvError},
        },
        thread,
    },
};

/// The field of the name in its form.
const NAME: usize = 0;

#[derive(Debug, Clone)]
pub enum Answer {
    /// the terms accepted
    Accept,
    Form(form::Message),
    Cancel,
}

/// Where the import is.
enum Step {
    /// whether the file can be imported
    Checking(Receiver<Result<Arc<CheckedArchive>, String>>),
    Terms(Terms),
    Naming,
    Importing(Receiver<Result<String, MobileError>>),
}

/// How the import ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Done {
    /// the id of the new archive
    Imported(String),
    /// the file refused, or the import left
    Over(Option<String>),
}

pub struct ArchiveImport {
    /// the file read and checked once, when it has been
    checked: Option<Arc<CheckedArchive>>,
    step: Step,
    /// the name of the new archive: nothing proposed
    form: Form,
    /// what a key asks of the terms
    scroll: Option<Scroll>,
}

/// `work` done on a thread, its result awaited; a thread not started is a
/// result never sent.
fn on_thread<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<Receiver<T>, String> {
    let (sender, done) = mpsc::channel();
    thread::Builder::new()
        .name("archive-import".into())
        .spawn(move || {
            // nobody waiting, the app is closing
            let _ = sender.send(work());
        })
        .map(|_| done)
        .map_err(|e| e.to_string())
}

impl ArchiveImport {
    /// The file chosen, being checked.
    pub fn check(
        core: &Arc<Scout4All>,
        s: &Strings,
        bytes: Arc<Vec<u8>>,
    ) -> Result<ArchiveImport, String> {
        let checking = core.clone();
        let checked = on_thread(move || {
            // the file once in memory: copied only if someone else holds it
            let bytes = Arc::try_unwrap(bytes).unwrap_or_else(|shared| shared.to_vec());
            checking
                .check_local_archive(bytes)
                .map_err(|e| e.to_string())
        })?;
        Ok(ArchiveImport {
            checked: None,
            step: Step::Checking(checked),
            form: Form::new(s.import_local_archive, vec![Field::text(s.name, "")]),
            scroll: None,
        })
    }

    /// Being read or written: not to be left behind.
    pub fn running(&self) -> bool {
        matches!(self.step, Step::Checking(_) | Step::Importing(_))
    }

    /// The name being written: it takes all the keys.
    pub fn naming(&self) -> bool {
        matches!(self.step, Step::Naming)
    }

    pub fn focus_id(&self) -> Option<iced::widget::Id> {
        self.naming().then(|| self.form.focus_id())
    }

    pub fn take_scroll(&mut self) -> Option<Scroll> {
        self.scroll.take()
    }

    fn start(&mut self) {
        let Some(checked) = self.checked.clone() else {
            return;
        };
        let name = self.form.text(NAME);
        match on_thread(move || checked.import(name)) {
            Ok(done) => self.step = Step::Importing(done),
            Err(e) => self.form.fail(e),
        }
    }

    fn form_outcome(&mut self, outcome: form::Outcome) -> Option<Done> {
        match outcome {
            form::Outcome::Cancel => Some(Done::Over(None)),
            form::Outcome::Save => {
                self.start();
                None
            }
            form::Outcome::Stay | form::Outcome::Changed(_) => None,
        }
    }

    /// Nothing taken while the file is being read or written.
    pub fn answer(&mut self, answer: Answer) -> Option<Done> {
        match (&self.step, answer) {
            (Step::Terms(_), Answer::Accept) => {
                self.step = Step::Naming;
                None
            }
            (Step::Terms(_), Answer::Cancel) => Some(Done::Over(None)),
            (Step::Naming, Answer::Form(m)) => {
                let outcome = self.form.update(m);
                self.form_outcome(outcome)
            }
            (_, _) => None,
        }
    }

    pub fn key(&mut self, ck: KeyCombination) -> Option<Done> {
        match &self.step {
            Step::Terms(_) if ck == key!(enter) => self.answer(Answer::Accept),
            Step::Terms(_) if ck == BACK_KEY => self.answer(Answer::Cancel),
            Step::Terms(_) => {
                self.scroll = general::scrolling(ck);
                None
            }
            Step::Naming => {
                let outcome = self.form.key(ck);
                self.form_outcome(outcome)
            }
            Step::Checking(_) | Step::Importing(_) => None,
        }
    }

    /// How far the thread is; some once the import is over.
    pub fn tick(&mut self, core: &Scout4All) -> Option<Done> {
        match &self.step {
            Step::Checking(checked) => match checked.try_recv() {
                Ok(Ok(checked)) => {
                    self.checked = Some(checked);
                    self.step = Step::Terms(core.terms());
                    None
                }
                Ok(Err(e)) => Some(Done::Over(Some(e))),
                Err(TryRecvError::Empty) => None,
                Err(e @ TryRecvError::Disconnected) => Some(Done::Over(Some(e.to_string()))),
            },
            Step::Importing(done) => match done.try_recv() {
                Ok(Ok(id)) => Some(Done::Imported(id)),
                // the name refused is told under it, to write another
                Ok(Err(MobileError::InvalidArchiveName { reason })) => {
                    self.step = Step::Naming;
                    self.form.reject(NAME, reason);
                    None
                }
                Ok(Err(e)) => Some(Done::Over(Some(e.to_string()))),
                Err(TryRecvError::Empty) => None,
                Err(e @ TryRecvError::Disconnected) => Some(Done::Over(Some(e.to_string()))),
            },
            Step::Terms(_) | Step::Naming => None,
        }
    }

    pub fn hints(&self, s: &Strings) -> Vec<(String, String)> {
        match &self.step {
            Step::Terms(_) => general::scrolling_hints()
                .into_iter()
                .chain(
                    [("Enter", s.accept_terms), ("Esc", s.cancel)]
                        .map(|(key, what)| (key.to_string(), what.to_string())),
                )
                .collect(),
            Step::Naming => self.form.on_field(s, Form::hints(s)),
            Step::Checking(_) | Step::Importing(_) => vec![],
        }
    }

    pub fn view<'a>(&'a self, s: &'static Strings, c: Colors) -> Element<'a, Answer> {
        match &self.step {
            Step::Terms(terms) => {
                let below = ui::answers(
                    Some((theme::icons::CLOSE, s.cancel, Answer::Cancel)),
                    theme::icons::CHECK,
                    s.accept_terms,
                    Some(Answer::Accept),
                    c,
                );
                general::terms_view(terms, Some(below), c)
            }
            Step::Naming => self.form.view(s, c, Answer::Form, None),
            Step::Checking(_) | Step::Importing(_) => container(
                container(ui::panel_with(
                    s.import_local_archive,
                    vec![],
                    text(s.import_in_progress).size(SIZE_BODY),
                    c,
                ))
                .max_width(720),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .into(),
        }
    }
}
