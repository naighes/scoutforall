//! A match: its result, its sets, what comes next. Enter starts or resumes
//! the set to scout, `e` edits the match, `v` opens its video. A match the
//! team plays as B, scouted by A only, shows only its result as B sees it:
//! Enter opens it as A.

use {
    crate::{
        editors::{Edited, Editor},
        form,
        strings::Strings,
        theme::{self, Colors, SIZE_BODY, SIZE_SMALL},
        ui,
        video_removal::{self, Removal},
    },
    iced::{
        Alignment, Element, Length,
        widget::{Column, Id, column, container, row, space, text},
    },
    scout4all_keys::{BACK_KEY, KeyCombination, key},
    scout4all_mobile::{
        MatchDetails, MobileError, NextSetKind, Scout4All, ScoutedBy, venues::VenueRecord,
    },
    std::sync::Arc,
};

#[derive(Debug, Clone)]
pub enum Message {
    Next,
    Edit,
    Stats,
    Export,
    Report,
    Video,
    Record,
    /// the events of the set, to correct them
    Set(u8),
    Form(form::Message),
    /// the match seen by B: open it as A, who scouted it
    OpenAsA,
    /// the gym of the match, in the map
    Map,
    /// ask to delete the match
    Delete,
    /// the deletion confirmed
    Confirm,
    /// the deletion given up
    Cancel,
    /// the videos deleted too, or not
    ToggleVideos,
}

pub enum Outcome {
    Stay,
    Back,
    /// a set to start (`true`) or to resume
    Scout(bool),
    Stats,
    /// the archive of the match, to save
    Export,
    /// the report of the match as a PDF, to save
    Report,
    /// the video of the match
    Video,
    /// a camera to record the match with (or the recording stopped)
    Record,
    /// the events of the set, to correct them
    Events(u8),
    /// the match as this team A sees it, who scouted it
    OpenAs(String),
    /// the statistics as this team B sees them, of the match of team A
    /// scouted on both sides
    StatsOfB(String),
    /// the match deleted: back to its team
    Deleted,
}

pub struct MatchScreen {
    core: Arc<Scout4All>,
    pub team_id: String,
    pub match_id: String,
    team: String,
    details: MatchDetails,
    /// the gym it's played in, if one is set
    venue: Option<VenueRecord>,
    editor: Option<Box<Editor>>,
    /// the deletion of the match, waiting for the answer
    /// the deletion asked, with the videos of the match
    asking: Option<Removal>,
    /// the videos of the match deleted that couldn't go: the app tells it,
    /// the screen being left
    pub not_deleted: Option<String>,
    error: Option<String>,
}

impl MatchScreen {
    /// What went wrong doing something: the app tells it over the screen.
    pub fn failure(&self) -> &Option<String> {
        &self.error
    }

    pub fn failure_mut(&mut self) -> &mut Option<String> {
        &mut self.error
    }

    pub fn new(
        core: Arc<Scout4All>,
        team_id: String,
        match_id: String,
    ) -> Result<MatchScreen, MobileError> {
        let team = core.team(team_id.clone())?.name;
        let details = core.match_details(team_id.clone(), match_id.clone())?;
        let venue = venue_of(&core, &details);
        Ok(MatchScreen {
            core,
            team_id,
            match_id,
            team,
            details,
            venue,
            editor: None,
            asking: None,
            not_deleted: None,
            error: None,
        })
    }

    /// The gym in the map: its link in the browser, the page of the map of
    /// its coordinates without one; told when nothing opens it.
    fn open_map(&mut self, s: &Strings) {
        let Some(venue) = &self.venue else {
            return;
        };
        self.error = match self.core.venue_web_url(venue.id.clone()) {
            Ok(Some(url)) => open::that_detached(url)
                .err()
                .map(|_| s.no_app_to_open.to_string()),
            Ok(None) => None,
            Err(e) => Some(e.to_string()),
        };
    }

    pub fn title(&self) -> String {
        format!("{} – {}", self.team, self.details.opponent)
    }

    pub fn focus_id(&self) -> Option<Id> {
        self.editor.as_ref().map(|e| e.focus_id())
    }

    /// Team A, when the team is B of the match, scouted by A only.
    fn scouted_by(&self) -> Option<&ScoutedBy> {
        self.details.scouted_by.as_ref()
    }

    fn open_as_a(&self) -> Outcome {
        match self.scouted_by() {
            Some(a) => Outcome::OpenAs(a.team_id.clone()),
            None => Outcome::Stay,
        }
    }

    /// Seen by B, the statistics only of a match scouted on both sides.
    fn stats(&self) -> Outcome {
        match (self.scouted_by(), self.details.both_sides) {
            (None, _) => Outcome::Stats,
            (Some(a), true) => Outcome::StatsOfB(a.team_id.clone()),
            (Some(_), false) => Outcome::Stay,
        }
    }

    fn next(&self) -> Outcome {
        match self.details.next {
            NextSetKind::Start { .. } => Outcome::Scout(true),
            NextSetKind::Resume { .. } => Outcome::Scout(false),
            NextSetKind::Over => Outcome::Stay,
        }
    }

    fn edit(&mut self, s: &Strings) {
        match Editor::a_match(
            s,
            &self.core,
            self.team_id.clone(),
            Some(self.match_id.clone()),
        ) {
            Ok(editor) => self.editor = Some(Box::new(editor)),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    /// The call-ups still missing, asked before the first set.
    pub fn ask_callups(&mut self, s: &Strings) {
        self.edit(s);
        if let Some(Err(e)) = self.editor.as_mut().map(|ed| ed.ask_callups(&self.core)) {
            self.error = Some(e.to_string());
        }
    }

    fn edited(&mut self, edited: Edited) -> Outcome {
        match edited {
            Edited::Stay | Edited::Crop(_) => Outcome::Stay,
            Edited::Cancel => {
                self.editor = None;
                Outcome::Stay
            }
            Edited::Saved(_) => {
                // asked before the set, and all chosen: on to it
                let asked = self.editor.take().is_some_and(|e| e.asked_callups());
                let chosen = asked
                    && self
                        .core
                        .callups_missing(self.team_id.clone(), self.match_id.clone())
                        .is_ok_and(|missing| missing.is_none());
                match self
                    .core
                    .match_details(self.team_id.clone(), self.match_id.clone())
                {
                    Ok(details) => {
                        self.venue = venue_of(&self.core, &details);
                        self.details = details;
                    }
                    Err(e) => self.error = Some(e.to_string()),
                }
                match chosen {
                    true => Outcome::Scout(true),
                    false => Outcome::Stay,
                }
            }
        }
    }

    /// The deletion asked, with the videos of the match: known only
    /// before it goes.
    fn ask_deletion(&mut self) {
        match self.core.videos_of_removed_match(self.match_id.clone()) {
            Ok(videos) => self.asking = Some(Removal::of(videos)),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn toggle_videos(&mut self) {
        if let Some(videos) = &mut self.asking {
            videos.toggle();
        }
    }

    /// The match deleted, or the error told; the videos after, when asked
    /// and warned a second time.
    fn delete(&mut self, s: &Strings) -> Outcome {
        let Some(doomed) = self.asking.as_mut().and_then(Removal::confirm) else {
            return Outcome::Stay;
        };
        self.asking = None;
        match self
            .core
            .delete_match(self.team_id.clone(), self.match_id.clone())
        {
            Ok(()) => {
                self.not_deleted = video_removal::not_deleted(&video_removal::delete(doomed), s);
                Outcome::Deleted
            }
            Err(e) => {
                self.error = Some(e.to_string());
                Outcome::Stay
            }
        }
    }

    pub fn update(&mut self, s: &Strings, message: Message) -> Outcome {
        let seen_by_b = self.scouted_by().is_some();
        match (message, &mut self.editor) {
            (Message::Confirm, None) if self.asking.is_some() && !seen_by_b => self.delete(s),
            (Message::ToggleVideos, None) => {
                self.toggle_videos();
                Outcome::Stay
            }
            (Message::Cancel, None) => {
                self.asking = None;
                Outcome::Stay
            }
            (Message::Delete, None) if !seen_by_b => {
                self.ask_deletion();
                Outcome::Stay
            }
            (_, None) if self.asking.is_some() => Outcome::Stay,
            (Message::Form(m), Some(editor)) => {
                let edited = editor.update(&self.core, s, m);
                self.edited(edited)
            }
            (_, Some(_)) | (Message::Form(_), None) => Outcome::Stay,
            (Message::OpenAsA, None) => self.open_as_a(),
            (Message::Map, None) => {
                self.open_map(s);
                Outcome::Stay
            }
            (Message::Stats, None) => self.stats(),
            // seen by B: only the result (and the statistics, of both sides)
            (_, None) if seen_by_b => Outcome::Stay,
            (Message::Next, None) => self.next(),
            (Message::Export, None) => Outcome::Export,
            (Message::Report, None) => Outcome::Report,
            (Message::Video, None) => Outcome::Video,
            (Message::Record, None) => Outcome::Record,
            (Message::Set(n), None) => Outcome::Events(n),
            (Message::Edit, None) => {
                self.edit(s);
                Outcome::Stay
            }
            (Message::Delete | Message::Confirm, None) => Outcome::Stay,
        }
    }

    pub fn key(&mut self, s: &Strings, ck: KeyCombination) -> Outcome {
        let seen_by_b = self.scouted_by().is_some();
        match (&mut self.editor, ck) {
            (Some(editor), ck) => {
                let edited = editor.key(&self.core, s, ck);
                self.edited(edited)
            }
            (None, k) if self.asking.is_some() && k == key!(enter) => self.delete(s),
            (None, k) if k == key!(v) && self.asking.as_ref().is_some_and(Removal::choosing) => {
                self.toggle_videos();
                Outcome::Stay
            }
            (None, _) if self.asking.is_some() => {
                // Esc gives up, any other key too: nothing is deleted by chance
                self.asking = None;
                Outcome::Stay
            }
            (None, k) if !seen_by_b && (k == key!(backspace) || k == key!(delete)) => {
                self.ask_deletion();
                Outcome::Stay
            }
            (None, k) if k == BACK_KEY => Outcome::Back,
            (None, k) if seen_by_b && k == key!(enter) => self.open_as_a(),
            (None, k) if k == key!(s) => self.stats(),
            (None, _) if seen_by_b => Outcome::Stay,
            (None, k) if k == key!(enter) => self.next(),
            (None, k) if k == key!(x) => Outcome::Export,
            (None, k) if k == key!(p) => Outcome::Report,
            (None, k) if k == key!(v) => Outcome::Video,
            (None, k) if k == key!(r) => Outcome::Record,
            (None, k) if k == key!(e) => {
                self.edit(s);
                Outcome::Stay
            }
            // a digit: the events of that set, if played
            (None, k) => match crate::keymap::digit(&k) {
                Some(n) if self.details.sets.iter().any(|set| set.number == n) => {
                    Outcome::Events(n)
                }
                _ => Outcome::Stay,
            },
        }
    }

    fn next_label(&self, s: &Strings) -> Option<String> {
        match self.details.next {
            NextSetKind::Start { set_number } => {
                Some(format!("{} · {} {set_number}", s.start, s.set_n))
            }
            NextSetKind::Resume { set_number } => {
                Some(format!("{} · {} {set_number}", s.resume, s.set_n))
            }
            NextSetKind::Over => None,
        }
    }

    pub fn hints(&self, s: &Strings) -> Vec<(String, String)> {
        match (&self.editor, self.scouted_by()) {
            (Some(editor), _) => editor.hints(s),
            (None, _) if let Some(videos) = &self.asking => video_removal::hints(videos, s),
            (None, Some(a)) => [(
                "Enter".to_string(),
                ui::fill(s.open_as_team, std::slice::from_ref(&a.team_name)),
            )]
            .into_iter()
            .chain(
                self.details
                    .both_sides
                    .then(|| ("s".to_string(), s.stats.to_string())),
            )
            .chain([("Esc".to_string(), s.back.to_string())])
            .collect(),
            (None, None) => [
                self.next_label(s)
                    .map(|next| ("Enter".to_string(), next))
                    .into_iter()
                    .collect::<Vec<_>>(),
                vec![
                    ("s".to_string(), s.stats.to_string()),
                    ("e".to_string(), s.edit_match.to_string()),
                    ("⌫".to_string(), s.delete_match.to_string()),
                    ("x".to_string(), s.export_match.to_string()),
                    ("p".to_string(), s.match_report.to_string()),
                    ("v".to_string(), s.video.to_string()),
                    ("r".to_string(), s.record_video.to_string()),
                    (
                        format!("1–{}", self.details.sets.len().max(1)),
                        s.set_events.to_string(),
                    ),
                    ("Esc".to_string(), s.back.to_string()),
                ],
            ]
            .concat(),
        }
    }

    pub fn view<'a>(&'a self, s: &'static Strings, c: Colors) -> Element<'a, Message> {
        if let Some(editor) = &self.editor {
            return editor.view(s, c, Message::Form);
        }
        if let Some(videos) = &self.asking {
            return video_removal::question(
                videos,
                &ui::fill(
                    s.delete_match_text,
                    &[format!(
                        "{} · {}",
                        self.details.opponent,
                        s.day(&self.details.date)
                    )],
                ),
                Message::ToggleVideos,
                Message::Confirm,
                Message::Cancel,
                s,
                c,
            );
        }
        let d = &self.details;
        let bold = theme::fonts().bold;
        // won or lost, once over: a quiet mark by the score
        let result: Element<'a, Message> = match (self.next_label(s), d.won > d.lost) {
            (Some(_), _) => space::horizontal().width(0).into(),
            (None, true) => ui::tip(ui::icon(theme::icons::WON, 30.0, c.won), s.match_won, c),
            (None, false) => ui::tip(ui::icon(theme::icons::LOST, 30.0, c.lost), s.match_lost, c),
        };
        let score = row![
            column![
                text(self.team.clone()).size(22).font(bold),
                text(d.opponent.clone()).size(22).color(c.muted),
            ]
            .spacing(16)
            .width(Length::Fill),
            result,
            column![
                text(d.won.to_string()).size(44).font(bold).color(c.accent),
                text(d.lost.to_string()).size(44).font(bold),
            ]
            .align_x(Alignment::End),
        ]
        .spacing(18)
        .align_y(Alignment::Center);
        let (place_icon, place) = match d.home {
            true => (theme::icons::HOME, s.home_game),
            false => (theme::icons::AWAY, s.away_game),
        };
        let fact = |icon: &'static [u8], what: String| {
            row![
                ui::icon(icon, 18.0, c.muted),
                text(what).size(SIZE_BODY).color(c.muted),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
        };
        let mut facts = row![
            fact(theme::icons::CALENDAR, s.day(&d.date)),
            fact(place_icon, place.to_string()),
        ]
        .spacing(24)
        .align_y(Alignment::Center);
        if let Some(v) = &self.venue {
            facts = facts.push(fact(
                theme::icons::GYM,
                crate::venue_choice::venue_label(s, &v.name, v.deleted),
            ));
            if !v.deleted {
                facts = facts.push(ui::pill(s.open_in_map, false, Some(Message::Map), c));
            }
        }
        let notes: Element<'a, Message> = match d.notes.trim().is_empty() {
            true => space::vertical().height(0).into(),
            false => column![
                text(s.notes).size(SIZE_SMALL).color(c.muted),
                ui::body(d.notes.clone())
            ]
            .spacing(2)
            .into(),
        };
        let next: Element<'a, Message> = match self.next_label(s) {
            Some(label) => {
                ui::action(theme::icons::VOLLEYBALL, &label, Message::Next, true, c).into()
            }
            None => space::horizontal().width(0).into(),
        };
        let action = |icon: &'static [u8], label: &str, message: Message| {
            ui::action(icon, label, message, false, c)
        };
        let actions: Element<'a, Message> = match self.scouted_by() {
            // seen by B: why only the result, and A's side to open
            Some(a) => column![
                ui::body(ui::fill(
                    match d.both_sides {
                        true => s.scouted_both_text,
                        false => s.scouted_by_text,
                    },
                    &[a.team_name.clone(), self.team.clone()],
                ))
                .color(c.muted),
                match d.both_sides {
                    true => Element::from(action(theme::icons::STATS, s.stats, Message::Stats)),
                    false => space::vertical().height(0).into(),
                },
                ui::action(
                    theme::icons::VOLLEYBALL,
                    &ui::fill(s.open_as_team, std::slice::from_ref(&a.team_name)),
                    Message::OpenAsA,
                    true,
                    c,
                ),
            ]
            .spacing(14)
            .into(),
            None => ui::action_grid(
                vec![
                    action(theme::icons::STATS, s.stats, Message::Stats),
                    action(theme::icons::EDIT, s.edit_match, Message::Edit),
                    action(theme::icons::SHARE, s.export_match, Message::Export),
                    action(theme::icons::PDF, s.match_report, Message::Report),
                    action(theme::icons::VIDEO, s.video, Message::Video),
                    action(theme::icons::RECORD, s.record_video, Message::Record),
                    action(theme::icons::DELETE, s.delete_match, Message::Delete),
                ],
                4,
            ),
        };
        let summary = ui::panel(
            Some(s.a_match),
            column![
                space::vertical().height(4),
                score,
                facts,
                notes,
                space::vertical(),
                next,
                actions,
            ]
            .spacing(18)
            .height(Length::Fill),
            c,
        );
        let sets = d.sets.iter().map(|set| {
            let line = row![
                text(format!("{} {}", s.set_n, set.number))
                    .size(SIZE_BODY)
                    .color(c.muted)
                    .width(Length::Fill),
                text(format!("{:>2}", set.us))
                    .size(22)
                    .font(bold)
                    .color(match set.us > set.them {
                        true => c.accent,
                        false => c.text,
                    }),
                text("–").size(22).color(c.muted),
                text(format!("{:<2}", set.them)).size(22).font(bold),
            ]
            .spacing(10)
            .align_y(Alignment::Center);
            // seen by B: no events of its side to open
            let open = match self.scouted_by() {
                Some(_) => None,
                None => Some(Message::Set(set.number)),
            };
            ui::list_row(line, false, open, c)
        });
        let sets: Element<'a, Message> = match d.sets.is_empty() {
            true => ui::body(s.no_rallies).color(c.muted).into(),
            false => iced::widget::scrollable(Column::with_children(sets).spacing(8))
                .height(Length::Fill)
                .into(),
        };
        column![
            row![
                container(summary).width(Length::FillPortion(3)),
                container(ui::panel(
                    Some(s.sets),
                    column![sets].height(Length::Fill).width(Length::Fill),
                    c
                ))
                .width(Length::FillPortion(2)),
            ]
            .spacing(14)
            .height(Length::Fill)
        ]
        .spacing(10)
        .into()
    }
}

/// The gym of a match, when it has one and it can be read.
fn venue_of(core: &Scout4All, details: &MatchDetails) -> Option<VenueRecord> {
    details
        .venue_id
        .as_ref()
        .and_then(|id| core.venue(id.clone()).ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_of_the_match_is_told_over_the_screen() {
        let dir = tempfile::tempdir().unwrap();
        let core = scout4all_mobile::Scout4All::for_tests(
            dir.path().to_string_lossy().into_owned(),
            "en".into(),
        )
        .unwrap();
        let (team, m) = crate::scouting::tests::both_sides_started(&core);
        let mut screen = MatchScreen::new(core, team, m).unwrap();
        screen.error = Some("not saved".into());
        crate::assert_told_over(crate::Screen::Match(Box::new(screen)), "not saved");
    }
}
