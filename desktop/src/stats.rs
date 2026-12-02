//! The statistics of a match, or of a team over a period (010), the pages
//! of the app side by side: the summary (fundamentals, phases, rotations,
//! the distribution, the errors), the trend (of every set; of the team,
//! match by match), and a fundamental in detail. ⇧Tab Tab between the
//! pages, ↑ ↓ between the filters, ← → change the filter, as in a form.
//! The filters stand on the left: the period of the team (the last month,
//! the last matches, two days typed or picked on a calendar), the player,
//! the rotation, the phase and the situation (role, our reception in the
//! rally, the touch before, the set, the reception formation, the P1).

use scout4all_mobile::clock::ClockExt;
use {
    crate::{
        calendar,
        charts::{self, MatchesTrend, Trend},
        keymap,
        notice::{self, Level},
        period::{self, Kind, PeriodChoice},
        player_stats::Filters,
        strings::Strings,
        theme::{self, Colors, SIZE_BODY, SIZE_SMALL, grade_color},
        ui,
    },
    chrono::NaiveDate,
    iced::{
        Alignment, Color, Element, Length,
        widget::{
            Column, Row, button, column, container, responsive, row, scrollable, space, text,
        },
    },
    scout4all_core::{
        analysis::MOVING_WINDOW,
        detail::Tone,
        shapes::court_zone::{CourtZoneEnum, ServeStartEnum},
        shapes::{
            enums::{EvalEnum, EventTypeEnum, PhaseEnum, RoleEnum},
            flags::ReceptionSchemeEnum,
            stats::DigsEnum,
            technique::SetTypeEnum,
        },
        video::StoredProfile,
    },
    scout4all_keys::{BACK_KEY, KeyCombination, key},
    scout4all_mobile::{
        AnalysisPeriod, ClipPick, DetailFilter, DetailStats, ErrorCount, FundamentalDetail,
        LiveStats, MatchClips, MatchSide, MobileError, PhaseStats, Scout4All, ScoutedOpponent,
        ScoutingPlayer, SituationChoices, StatsScope, TargetStats, TeamAnalysis,
    },
    std::sync::Arc,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Summary,
    Trend,
    Detail,
}

const PAGES: [Page; 3] = [Page::Summary, Page::Trend, Page::Detail];

/// What ← → change on a page, a row each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Filter {
    /// the team of a match scouted on both sides
    Side,
    /// the team of the analysis: ours, or an opponent scouted on both sides
    Opponent,
    /// the competition the matches of a team are narrowed to
    Competition,
    Scope,
    Period,
    Series,
    Mode,
    Event,
    Player,
    Rotation,
    Phase,
    Role,
    Reception,
    Previous,
    SetType,
    Scheme,
    InvertedP1,
    Late,
    Close,
    /// in the detail of the defense, the digs counted: all, the digs that
    /// aren't covers, only the covers
    Digs,
    Zones,
}

/// The filters on the situation, after the player, rotation and phase.
const SITUATION: [Filter; 8] = [
    Filter::Role,
    Filter::Reception,
    Filter::Previous,
    Filter::SetType,
    Filter::Scheme,
    Filter::InvertedP1,
    Filter::Late,
    Filter::Close,
];

/// Where the statistics come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Match(String),
    /// the matches of the team in the period
    Team,
}

#[derive(Debug, Clone)]
pub enum Message {
    Page(usize),
    /// the statistics of a team of a match scouted on both sides, or of
    /// both side by side (none)
    Side(Option<MatchSide>),
    Scope(StatsScope),
    Competition(Option<uuid::Uuid>),
    /// the analysis of the team, or of an opponent scouted on both sides
    Opponent(Option<uuid::Uuid>),
    /// the opponent chosen and the team side by side, in their matches
    Versus,
    Series(usize),
    Recent(bool),
    /// a set of the trend of a match shown or hidden
    ToggleSet(u8),
    Event(EventTypeEnum),
    /// the players chosen: none, all of them
    Players(Vec<String>),
    /// the rotations chosen: none, all of them
    Rotations(Vec<u8>),
    Phase(Option<PhaseEnum>),
    Efficiency(bool),
    Period(period::Message),
    /// the roles chosen: none, all of them
    Roles(Vec<RoleEnum>),
    Reception(Vec<EvalEnum>),
    Previous(Vec<EvalEnum>),
    SetTypes(Vec<SetTypeEnum>),
    Scheme(Option<ReceptionSchemeEnum>),
    InvertedP1(Option<bool>),
    /// the end of the set (from 20) or before
    Late(Option<bool>),
    /// a close score or not
    Close(Option<bool>),
    /// the digs counted in the defense: none, all of them
    Digs(Option<DigsEnum>),
    /// an evaluation of the detail, to watch only those (or all again)
    ClipEval(EvalEnum),
    /// a zone of the net of the attacks, to watch only those
    ClipZone(u8),
    /// a zone of the court, to watch only those
    ClipTarget(CourtZoneEnum),
    /// a zone our serve starts from: where the serves went only from
    /// there, and their actions (or all again)
    ServeStart(ServeStartEnum),
    /// the serves from a zone of our end line to one of their court: only
    /// from there, and their actions (or all again)
    ServePath(ServeStartEnum, CourtZoneEnum),
    /// all the actions of the detail again
    ClearPick,
    /// the actions of the detail in the video
    Watch,
}

pub enum Outcome {
    Stay,
    Back,
    /// the actions picked, one after the other in the video
    Watch(ClipPick),
    /// the actions picked of the team, match after match: only the
    /// matches with a video
    WatchTour(Vec<MatchClips>),
}

/// The player the analysis is narrowed to, opened from their profile.
struct Locked {
    player: String,
    /// the ones of the profile, to open it again with
    filters: Filters,
}

pub struct StatsScreen {
    locked: Option<Locked>,
    core: Arc<Scout4All>,
    pub team_id: String,
    pub source: Source,
    /// the photos of the players of the team, by player id (the players of
    /// team B have none)
    photos: std::collections::HashMap<String, iced::widget::image::Handle>,
    title: String,
    page: usize,
    scope: StatsScope,
    /// the team of the match whose statistics are shown
    side: MatchSide,
    /// of a match scouted on both sides, the names of team A and team B:
    /// the statistics of either can be shown
    sides: Option<(String, String)>,
    /// the two sides side by side (the default of such a match), not one
    compare: bool,
    /// B's statistics, to compare with `live`
    versus: Option<LiveStats>,
    /// the detail of the other side, to compare
    versus_detail: Option<DetailStats>,
    /// team B, when opened from its page: its side first, back to it
    pub of_b: Option<String>,
    live: Option<LiveStats>,
    detail: Option<DetailStats>,
    series: usize,
    recent: bool,
    /// the sets the trend of a match leaves out, in the chart and in the
    /// points under it
    hidden_sets: Vec<u8>,
    trend: Trend,
    /// the points of the sets shown, under the chart
    points: Vec<scout4all_mobile::SetPoints>,
    event: EventTypeEnum,
    /// the fundamental chosen: `event`, the one of the detail, is another
    /// while the phase asked doesn't have it
    asked: EventTypeEnum,
    filter: DetailFilter,
    /// the zones of the detail by efficiency, not by how many
    efficiency: bool,
    /// the filter the arrows change, on the page
    row: usize,
    /// the arrows moved the row: the filters scroll to keep it in sight
    scroll: bool,
    error: Option<String>,
    choices: SituationChoices,
    // the team
    analysis: Option<TeamAnalysis>,
    period: AnalysisPeriod,
    /// of the team, the competition the matches are narrowed to
    competition: Option<uuid::Uuid>,
    /// the name of the team, for its choice among the opponents
    team_name: String,
    /// the opponents scouted on both sides, to analyse from their side
    opponents: Vec<ScoutedOpponent>,
    /// the pictures of the team and of the opponents, in their order
    team_picture: ui::TeamPicture,
    opponent_pictures: Vec<ui::TeamPicture>,
    /// the opponent analysed, none for the team
    opponent: Option<uuid::Uuid>,
    choice: PeriodChoice,
    /// the days with a match, for the calendar
    played: Vec<NaiveDate>,
    /// of the detail, to watch in the video: only these evaluations (all
    /// with none), the attacks set to this zone, the ones in this zone of
    /// the court
    clip_evals: Vec<EvalEnum>,
    clip_zone: Option<u8>,
    clip_target: Option<CourtZoneEnum>,
    /// how many actions are picked: none for a team
    clips: Option<usize>,
    /// the match has files of its video; of a team, one of the matches
    /// with actions picked
    has_video: bool,
    /// of a team, the matches of the period with actions picked
    tour: Vec<MatchClips>,
}

/// The filters on the left.
const FILTERS_WIDTH: f32 = 500.0;

/// The column of the filters, scrolled to the row of the arrows.
const FILTERS: &str = "stats-filters";

/// Up to how many filters go in a bar over the page, not in a column: the
/// trend of a match keeps the whole width for its chart.
const FILTERS_ON_TOP: usize = 2;

/// A day under the trend: day and month.
pub(crate) fn short_day(s: &Strings, day: &str) -> String {
    calendar::day_of(day).map_or_else(|| day.to_string(), |d| s.short_date(d))
}

/// The same evaluations, whatever their order.
/// The values chosen with `value` taken off when it was there, added
/// otherwise: the filters choosing more than one.
fn toggled<T: PartialEq + Clone>(chosen: &[T], value: &T) -> Vec<T> {
    match chosen.contains(value) {
        true => chosen.iter().filter(|c| *c != value).cloned().collect(),
        false => chosen.iter().cloned().chain([value.clone()]).collect(),
    }
}

fn same_set(a: &[EvalEnum], b: &[EvalEnum]) -> bool {
    a.len() == b.len() && a.iter().all(|e| b.contains(e))
}

/// The width of P1 to P6 (S1, R1... in the other languages).
const ROTATION_NAME: f32 = 32.0;

/// The points won minus the lost ones, with the sign when positive.
fn signed(balance: i64) -> String {
    match balance {
        1.. => format!("+{balance}"),
        _ => balance.to_string(),
    }
}

fn pct(v: Option<f64>) -> String {
    v.map_or_else(|| "–".to_string(), |v| format!("{v:.0}%"))
}

fn small<'a>(s: impl ToString, c: Colors) -> iced::widget::Text<'a> {
    text(s.to_string()).size(SIZE_SMALL).color(c.muted)
}

/// The lines of a trend match by match, and the figure in all of them.
pub(crate) fn matches_legend<'a, M: 'a>(
    matches: usize,
    overall: Option<f64>,
    s: &'static Strings,
    c: Colors,
) -> Element<'a, M> {
    row![
        text(format!("━● {}", s.per_match))
            .size(SIZE_SMALL)
            .color(c.text),
        text(format!(
            "━━ {}",
            ui::fill(s.moving_average, &[MOVING_WINDOW.to_string()])
        ))
        .size(SIZE_SMALL)
        .color(c.accent),
        small(
            format!(
                "- - {}: {}",
                ui::fill(s.matches_count, &[matches.to_string()]),
                pct(overall)
            ),
            c
        ),
    ]
    .spacing(14)
    .into()
}

fn big<'a>(s: impl ToString, color: Color) -> iced::widget::Text<'a> {
    text(s.to_string())
        .size(22)
        .font(theme::fonts().bold)
        .color(color)
}

fn tone_grade(tone: &Tone) -> f64 {
    match tone {
        Tone::Excellent => 1.0,
        Tone::Good => 0.75,
        Tone::Fair => 0.5,
        Tone::Poor => 0.25,
        Tone::Bad => 0.0,
    }
}

/// A bar `share` of `most` long.
fn bar<'a, M: 'a>(share: f64, most: f64, color: Color) -> Element<'a, M> {
    let filled = ((share / most.max(f64::EPSILON)).clamp(0.0, 1.0) * 100.0).round() as u16;
    let full = container(space::horizontal())
        .width(Length::FillPortion(filled.max(1)))
        .height(10)
        .style(move |_| container::Style {
            background: Some(color.into()),
            border: iced::border::rounded(5),
            ..container::Style::default()
        });
    row![
        full,
        space::horizontal().width(Length::FillPortion(100_u16.saturating_sub(filled).max(1)))
    ]
    .width(Length::Fill)
    .into()
}

/// What the arrows of the serves tell: thicker the more, their color the
/// efficiency, the red cross the errors.
fn paths_legend<'a>(s: &Strings, c: Colors) -> Element<'a, Message> {
    let swatch = |width: f32, height: f32, color: Color| -> Element<'a, Message> {
        container(space::horizontal().width(0))
            .width(Length::Fixed(width))
            .height(Length::Fixed(height))
            .style(move |_| container::Style {
                background: Some(color.into()),
                border: iced::border::rounded(2),
                ..container::Style::default()
            })
            .into()
    };
    let item = |marks: Vec<Element<'a, Message>>, said: &str| -> Element<'a, Message> {
        row![
            Row::with_children(marks)
                .spacing(3)
                .align_y(Alignment::Center),
            small(said, c)
        ]
        .spacing(6)
        .align_y(Alignment::Center)
        .into()
    };
    row![
        item(
            vec![swatch(18.0, 2.0, c.muted), swatch(18.0, 7.0, c.muted)],
            s.paths_legend_more
        ),
        item(
            [0.0, 0.5, 1.0]
                .into_iter()
                .map(|g| swatch(14.0, 10.0, grade_color(g, c)))
                .chain([swatch(14.0, 10.0, c.muted)])
                .collect(),
            s.paths_legend_color
        ),
        item(
            vec![
                text("✕")
                    .size(SIZE_BODY)
                    .font(theme::fonts().bold)
                    .color(c.danger)
                    .into()
            ],
            s.paths_legend_errors
        ),
    ]
    .spacing(16)
    .wrap()
    .into()
}

/// Between a scroll bar and what it scrolls: beside it, never over it.
const SCROLLBAR_GAP: f32 = 6.0;

/// A figure in a box: its name, its value, a line under it.
fn tile<'a, M: 'a>(
    label: &str,
    value: String,
    color: Color,
    detail: Option<String>,
    c: Colors,
) -> Element<'a, M> {
    Tile::new(label, value, color, detail).view(Length::Shrink, false, c)
}

/// A figure of a row of boxes (`tiles`).
#[derive(Clone)]
struct Tile {
    label: String,
    value: String,
    color: Color,
    detail: Option<String>,
}

impl Tile {
    fn new(label: &str, value: String, color: Color, detail: Option<String>) -> Self {
        Tile {
            label: label.to_string(),
            value,
            color,
            detail,
        }
    }

    /// Its box `height` tall; a ghost takes its place unseen.
    fn view<'a, M: 'a>(self, height: Length, ghost: bool, c: Colors) -> Element<'a, M> {
        let (muted, color, border) = match ghost {
            true => (Color::TRANSPARENT, Color::TRANSPARENT, Color::TRANSPARENT),
            false => (c.muted, self.color, c.border),
        };
        let detail: Element<'a, M> = match self.detail {
            Some(d) => text(d).size(SIZE_SMALL).color(muted).into(),
            None => space::vertical().height(0).into(),
        };
        container(
            column![
                text(self.label).size(SIZE_SMALL).color(muted),
                big(self.value, color),
                detail
            ]
            .spacing(2),
        )
        .padding(10)
        .width(Length::Fill)
        .height(height)
        .style(move |_| container::Style {
            border: iced::border::rounded(8).color(border).width(1),
            ..container::Style::default()
        })
        .into()
    }
}

/// Boxes side by side, all as tall as the tallest: the row measured on
/// their ghosts, then drawn over them filling it (no box shorter than
/// the others, no empty space under some).
fn tiles<'a, M: 'a>(tiles: Vec<Tile>, c: Colors) -> Element<'a, M> {
    let ghosts = Row::with_children(
        tiles
            .iter()
            .cloned()
            .map(|t| t.view(Length::Shrink, true, c)),
    )
    .spacing(8);
    let seen = Row::with_children(tiles.into_iter().map(|t| t.view(Length::Fill, false, c)))
        .spacing(8)
        .height(Length::Fill);
    iced::widget::stack![ghosts, seen]
        .width(Length::Fill)
        .height(Length::Shrink)
        .into()
}

/// The narrowest column of a rally, in the chart and in the rows of the
/// points: the chart scrolls across beyond it.
const RALLY_WIDTH: f32 = 26.0;

/// The room on the left of the trend: the set and the names of the teams
/// beside the rows of the points.
const TREND_GUTTER: f32 = 190.0;

/// How high the two rows of a set are, and the room between two sets.
const SET_ROWS: f32 = 46.0;
const SET_GAP: f32 = 6.0;

/// The title of the rows of the points, between them and the chart.
const POINTS_TITLE: f32 = 24.0;

/// The rows of the points of each set in order, as on the score sheet:
/// two rows, ours and theirs, a rally a column of `width` (the columns of
/// the chart over them), the score in the row of the team scoring it, in
/// its color.
fn points_rows<'a>(
    sets: &'a [scout4all_mobile::SetPoints],
    width: f32,
    c: Colors,
) -> Element<'a, Message> {
    let cell = move |content: String, color: iced::Color, filled: bool| -> Element<'a, Message> {
        container(
            container(
                text(content)
                    .size(SIZE_SMALL)
                    .font(theme::fonts().bold)
                    .color(match filled {
                        true => c.background,
                        false => color,
                    })
                    .wrapping(text::Wrapping::None),
            )
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center)
            .style(move |_| container::Style {
                background: filled.then(|| color.into()),
                border: iced::Border {
                    radius: 4.0.into(),
                    ..iced::Border::default()
                },
                ..container::Style::default()
            }),
        )
        .width(width)
        .height((SET_ROWS - 2.0) / 2.0)
        .padding([0, 1])
        .into()
    };
    let row_of = move |set: &'a scout4all_mobile::SetPoints, us: bool| {
        let color = match us {
            true => theme::TEAM_US,
            false => theme::TEAM_THEM,
        };
        Row::with_children(set.points.iter().map(move |p| match p.us == us {
            true => cell(p.score.to_string(), color, true),
            false => cell(String::new(), color, false),
        }))
    };
    Column::with_children(sets.iter().filter(|set| !set.points.is_empty()).map(|set| {
        column![row_of(set, true), row_of(set, false)]
            .spacing(2)
            .into()
    }))
    .spacing(SET_GAP)
    .into()
}

/// On the left of the rows of the points: each set, in its color as in the
/// chart, beside the names of the two teams.
/// A set in the legend of the trend: its line and name in its color when
/// shown, faint when hidden; a click shows or hides it.
fn set_toggle<'a>(n: u8, shown: bool, s: &'static Strings, c: Colors) -> Element<'a, Message> {
    let color = match shown {
        true => theme::set_color(n),
        false => Color { a: 0.45, ..c.muted },
    };
    let mark = match shown {
        true => "━",
        false => "╌",
    };
    button(
        text(format!("{mark} {} {n}", s.set_n))
            .size(SIZE_SMALL)
            .color(color),
    )
    .padding([1, 8])
    .on_press(Message::ToggleSet(n))
    .style(move |_, status| button::Style {
        background: matches!(status, button::Status::Hovered)
            .then_some(iced::Background::Color(c.button)),
        text_color: color,
        border: iced::border::rounded(6).color(color).width(1),
        ..button::Style::default()
    })
    .into()
}

fn points_names<'a>(
    sets: &'a [scout4all_mobile::SetPoints],
    sides: (&String, &String),
    s: &'static Strings,
) -> Element<'a, Message> {
    let name = |name: String, color: iced::Color| {
        container(
            text(name)
                .size(SIZE_SMALL)
                .color(color)
                .wrapping(text::Wrapping::None),
        )
        .height((SET_ROWS - 2.0) / 2.0)
        .align_y(Alignment::Center)
        .clip(true)
    };
    Column::with_children(sets.iter().filter(|set| !set.points.is_empty()).map(|set| {
        row![
            container(
                text(format!("{} {}", s.set_n, set.set_number))
                    .size(SIZE_SMALL)
                    .color(theme::set_color(set.set_number))
                    .wrapping(text::Wrapping::None),
            )
            .height(SET_ROWS)
            .align_y(Alignment::Center),
            column![
                name(sides.0.clone(), theme::TEAM_US),
                name(sides.1.clone(), theme::TEAM_THEM),
            ]
            .spacing(2)
        ]
        .spacing(10)
        .into()
    }))
    .spacing(SET_GAP)
    .into()
}

impl StatsScreen {
    pub fn new(
        core: Arc<Scout4All>,
        team_id: String,
        match_id: String,
    ) -> Result<StatsScreen, MobileError> {
        let team = core.team(team_id.clone())?.name;
        let details = core.match_details(team_id.clone(), match_id.clone())?;
        let opponent = details.opponent;
        let live = core.match_stats(
            team_id.clone(),
            match_id.clone(),
            MatchSide::A,
            StatsScope::Match,
            DetailFilter::default(),
        )?;
        // the files of its video, to watch the actions
        let has_video = core
            .video(&team_id, &match_id)
            .is_ok_and(|(_, stored)| match stored {
                StoredProfile::Profile(p) => !p.files.is_empty(),
                StoredProfile::Missing | StoredProfile::Newer(_) => false,
            });
        let mut screen = StatsScreen::with(
            core,
            team_id,
            Source::Match(match_id),
            format!("{team} – {opponent}"),
        );
        screen.live = Some(live);
        screen.has_video = has_video;
        screen.sides = details.both_sides.then_some((team, opponent));
        screen.compare = screen.sides.is_some();
        screen.load();
        Ok(screen)
    }

    /// The analysis of the team: the last month first.
    pub fn team(
        core: Arc<Scout4All>,
        team_id: String,
        s: &Strings,
    ) -> Result<StatsScreen, MobileError> {
        let team = core.team(team_id.clone())?.name;
        let title = format!("{team} – {}", s.analysis);
        let mut screen = StatsScreen::with(core, team_id, Source::Team, title);
        screen.team_name = team;
        screen.opponents = screen
            .core
            .analysis_opponents(screen.team_id.clone())
            .unwrap_or_default();
        screen.team_picture =
            ui::TeamPicture::of(&screen.core, Some(&screen.team_id), &screen.team_name);
        screen.opponent_pictures = screen
            .opponents
            .iter()
            .map(|o| ui::TeamPicture::of(&screen.core, Some(&o.id.to_string()), &o.name))
            .collect();
        screen.load();
        match &screen.error {
            Some(e) if screen.analysis.is_none() => Err(MobileError::Failed { reason: e.clone() }),
            _ => Ok(screen),
        }
    }

    fn with(core: Arc<Scout4All>, team_id: String, source: Source, title: String) -> Self {
        let choices = core.situation_choices();
        let today = core.clock().today();
        StatsScreen {
            locked: None,
            photos: crate::editors::team_photos(&core, &team_id),
            core,
            team_id,
            source,
            title,
            page: 0,
            scope: StatsScope::Match,
            side: MatchSide::A,
            sides: None,
            compare: false,
            versus: None,
            versus_detail: None,
            of_b: None,
            live: None,
            detail: None,
            series: 0,
            recent: false,
            hidden_sets: vec![],
            trend: Trend::of_stats(None, 0, false),
            points: vec![],
            event: EventTypeEnum::S,
            asked: EventTypeEnum::S,
            filter: DetailFilter::default(),
            efficiency: false,
            row: 0,
            scroll: false,
            error: None,
            choices,
            analysis: None,
            period: AnalysisPeriod::LastMonth,
            competition: None,
            team_name: String::new(),
            opponents: vec![],
            team_picture: ui::TeamPicture::Initials(String::new()),
            opponent_pictures: vec![],
            opponent: None,
            choice: PeriodChoice::new(Kind::LastMonth, today),
            played: vec![],
            clip_evals: vec![],
            clip_zone: None,
            clip_target: None,
            clips: None,
            has_video: false,
            tour: vec![],
        }
    }

    pub fn title(&self) -> String {
        self.title.clone()
    }

    /// The analysis of the team narrowed to one of its players, with the
    /// filters of their profile: no players to choose.
    pub fn player(
        core: Arc<Scout4All>,
        team_id: String,
        player: String,
        name: &str,
        filters: Filters,
        s: &Strings,
    ) -> Result<StatsScreen, MobileError> {
        let title = format!("{name} – {}", s.analysis);
        let mut screen = StatsScreen::with(core, team_id, Source::Team, title);
        screen.filter.players = vec![player.clone()];
        screen.locked = Some(Locked {
            player,
            filters: filters.clone(),
        });
        screen.choice = filters.choice;
        screen.period = filters.period;
        screen.competition = filters.competition;
        screen.load();
        match &screen.error {
            Some(e) if screen.analysis.is_none() => Err(MobileError::Failed { reason: e.clone() }),
            _ => Ok(screen),
        }
    }

    /// The player of a narrowed analysis and the filters of their profile,
    /// to go back to it.
    pub fn player_filters(&self) -> Option<(String, Filters)> {
        self.locked
            .as_ref()
            .map(|locked| (locked.player.clone(), locked.filters.clone()))
    }

    /// Opened from the page of team B `team_b`: the statistics of B.
    pub fn of_b(mut self, team_b: String) -> Self {
        self.of_b = Some(team_b);
        self.sided(MatchSide::B, false);
        self
    }

    fn sided(&mut self, side: MatchSide, compare: bool) {
        self.side = side;
        self.compare = compare;
        self.forget_picks();
        self.title = self.titled();
        self.load();
    }

    /// The players and the actions picked forgotten, for another team
    /// whose they aren't.
    fn forget_picks(&mut self) {
        self.filter.players.clear();
        self.clip_evals.clear();
        self.clip_zone = None;
        self.clip_target = None;
    }

    /// The team of the match the statistics are of.
    pub fn side(&self) -> MatchSide {
        self.side
    }

    /// The match the statistics are of, if of a match.
    pub fn match_id(&self) -> Option<String> {
        match &self.source {
            Source::Match(m) => Some(m.clone()),
            Source::Team => None,
        }
    }

    fn is_team(&self) -> bool {
        self.source == Source::Team
    }

    /// The players the filter offers: on the pages of a team but the
    /// detail, every one with a touch of any fundamental (the libero too,
    /// who never serves); on the detail, the ones of its fundamental.
    fn choosable_players(&self) -> &[ScoutingPlayer] {
        match (self.is_team(), self.current(), &self.analysis, &self.detail) {
            (true, Page::Summary | Page::Trend, Some(a), _) => &a.players,
            (_, _, _, Some(d)) => &d.players,
            _ => &[],
        }
    }

    /// The title of a match, the team shown first; of a team, as it is.
    fn titled(&self) -> String {
        match (&self.sides, self.side) {
            (Some((a, b)), MatchSide::A) => format!("{a} – {b}"),
            (Some((a, b)), MatchSide::B) => format!("{b} – {a}"),
            (None, _) => self.title.clone(),
        }
    }

    /// Reads the statistics again, for the scope (or period) and the
    /// filter chosen.
    fn load(&mut self) {
        self.error = None;
        let team = self.team_id.clone();
        match self.source.clone() {
            Source::Match(m) => {
                // the figures and the detail of a team of the match
                let read = |side| {
                    (
                        self.core.match_stats(
                            team.clone(),
                            m.clone(),
                            side,
                            self.scope,
                            self.filter.clone(),
                        ),
                        self.core.match_detail(
                            team.clone(),
                            m.clone(),
                            side,
                            self.scope,
                            self.asked,
                            self.filter.clone(),
                        ),
                    )
                };
                let (live, detail) = read(self.side);
                // B's beside them, to compare
                let (versus, versus_detail) = match self.compare {
                    true => {
                        let (live, detail) = read(MatchSide::B);
                        (live.ok(), detail.ok())
                    }
                    false => (None, None),
                };
                self.versus = versus;
                self.versus_detail = versus_detail;
                match live {
                    Ok(live) => self.live = Some(live),
                    Err(e) => self.error = Some(e.to_string()),
                }
                match detail {
                    Ok(detail) => self.detail = Some(detail),
                    Err(e) => self.error = Some(e.to_string()),
                }
            }
            Source::Team => {
                let analysis = match self.opponent {
                    Some(opponent) => self.core.opponent_analysis(
                        team,
                        opponent,
                        self.period.clone(),
                        self.competition,
                        self.asked,
                        self.filter.clone(),
                    ),
                    None => self.core.team_analysis(
                        team,
                        self.period.clone(),
                        self.competition,
                        self.asked,
                        self.filter.clone(),
                    ),
                };
                let against = match (self.compare, self.opponent) {
                    (true, Some(opponent)) => self
                        .core
                        .analysis_against(
                            self.team_id.clone(),
                            opponent,
                            self.period.clone(),
                            self.competition,
                            self.asked,
                            self.filter.clone(),
                        )
                        .ok(),
                    _ => None,
                };
                self.versus_detail = against.as_ref().map(|a| a.detail.clone());
                self.versus = against.map(|a| a.summary);
                match analysis {
                    Ok(a) => {
                        self.live = Some(a.summary.clone());
                        self.detail = Some(a.detail.clone());
                        self.played = period::played_days(&a.played_days);
                        self.analysis = Some(a);
                        // fewer series with players chosen: the last one
                        self.series = self.series.min(self.series_count().saturating_sub(1));
                    }
                    Err(e) => self.error = Some(e.to_string()),
                }
            }
        }
        // the phase asked may not have the fundamental asked for: the
        // detail is of another one
        let detailed = self.detail.as_ref().map(|d| d.event);
        if let Some(event) = detailed.filter(|e| *e != self.event) {
            self.event = event;
            self.clear_pick();
        }
        self.recount();
        self.retrend();
    }

    /// What of the detail is picked to watch in the video.
    fn pick(&self) -> ClipPick {
        ClipPick {
            scope: self.scope,
            event: self.event,
            filter: self.filter.clone(),
            evals: self.clip_evals.clone(),
            zone: self.clip_zone,
            target: self.clip_target,
        }
    }

    /// How many actions are picked, of a match.
    /// Of a team, the ones in the matches with a video: the ones to watch.
    fn recount(&mut self) {
        self.clips = match &self.source {
            Source::Match(m) => self
                .core
                .match_clips_of(&self.team_id, m, self.side, &self.pick())
                .ok()
                .map(|clips| clips.len()),
            Source::Team => {
                self.tour = self
                    .core
                    .team_clips(
                        &self.team_id,
                        &self.period,
                        self.competition,
                        self.opponent,
                        &self.pick(),
                    )
                    .unwrap_or_default();
                self.has_video = self.tour.iter().any(|m| m.has_video);
                Some(self.watched().map(|m| m.events.len()).sum())
            }
        };
    }

    /// Of a team, the matches with actions picked and a video.
    fn watched(&self) -> impl Iterator<Item = &MatchClips> {
        self.tour.iter().filter(|m| m.has_video)
    }

    /// Whether the actions of the detail can be watched: of a match with a
    /// video, some picked.
    fn watchable(&self) -> bool {
        self.has_video && self.current() == Page::Detail && self.clips.is_some_and(|n| n > 0)
    }

    /// What the actions picked are, as the title of the list beside the
    /// video: the fundamental, the filters chosen, the evaluations and
    /// zones picked.
    pub fn clips_title(&self, s: &Strings) -> String {
        let detail = self.detail.as_ref();
        let fundamental = detail
            .and_then(|d| d.fundamentals.iter().find(|f| f.value == self.event))
            .map(|f| ui::capitalized(&f.name));
        let scope = match self.scope {
            StatsScope::Set { number } => Some(format!("{} {number}", s.set_n)),
            StatsScope::Match => None,
        };
        let joined = |names: Vec<String>| (!names.is_empty()).then(|| names.join(", "));
        let player = joined(
            detail
                .iter()
                .flat_map(|d| d.players.iter())
                .filter(|p| self.filter.players.contains(&p.id))
                .map(|p| format!("{} {}", p.number, p.name))
                .collect(),
        );
        let rotation = joined(
            detail
                .iter()
                .flat_map(|d| d.rotations.iter())
                .filter(|x| self.filter.rotations.contains(&x.value))
                .map(|x| x.name.clone())
                .collect(),
        );
        let phase = self.filter.phase.and_then(|ph| {
            detail
                .and_then(|d| d.phases.iter().find(|x| x.value == ph))
                .map(|x| ui::capitalized(&x.name))
        });
        let role = joined(
            self.choices
                .roles
                .iter()
                .filter(|x| self.filter.roles.contains(&x.value))
                .map(|x| ui::capitalized(&x.name))
                .collect(),
        );
        let symbols = |evals: &[EvalEnum]| -> Option<String> {
            let found: Vec<String> = self
                .choices
                .symbols
                .iter()
                .filter(|x| evals.contains(&x.value))
                .map(|x| x.symbol.clone())
                .collect();
            (!found.is_empty()).then(|| found.join(" "))
        };
        let reception =
            symbols(&self.filter.reception).map(|x| format!("{} {x}", s.rally_reception));
        let previous = symbols(&self.filter.previous).map(|x| format!("{} {x}", s.touch_before));
        let sets: Vec<String> = self
            .choices
            .set_types
            .iter()
            .filter(|t| self.filter.set_types.contains(&t.value))
            .map(|t| t.code.clone())
            .collect();
        let sets = (!sets.is_empty()).then(|| format!("{} {}", s.set_type, sets.join(" ")));
        let scheme = self
            .filter
            .scheme
            .and_then(|sc| self.choices.schemes.iter().find(|x| x.value == sc))
            .map(|x| ui::fill(s.receivers, &[x.receivers.to_string()]));
        let p1 = self.filter.inverted_p1.map(|i| match i {
            true => s.inverted.to_string(),
            false => s.canonical.to_string(),
        });
        let late = self.filter.late.map(|l| match l {
            true => s.from_20.to_string(),
            false => s.before_20.to_string(),
        });
        let close = self.filter.close.map(|c| match c {
            true => s.close_score.to_string(),
            false => s.wide_score.to_string(),
        });
        // in the order of the detail, from the best
        let evals: Vec<String> = detail
            .and_then(|d| d.fundamental.as_ref())
            .iter()
            .flat_map(|f| f.evals.iter())
            .filter(|e| self.clip_evals.contains(&e.eval))
            .map(|e| e.symbol.clone())
            .collect();
        let evals = (!evals.is_empty()).then(|| evals.join(" "));
        let zone = self.clip_zone.map(|z| ui::fill(s.zone_n, &[z.to_string()]));
        let target = self.clip_target.and_then(|t| {
            detail
                .and_then(|d| d.fundamental.as_ref())
                .and_then(|f| f.targets.iter().flatten().find(|x| x.value == t))
                .map(|x| ui::fill(s.zone_n, std::slice::from_ref(&x.label)))
        });
        let start = match self.event {
            EventTypeEnum::S => self
                .filter
                .serve_start
                .map(|z| ui::fill(s.serve_from, &[z.to_string()])),
            _ => None,
        };
        // the digs asked, of the defense only
        let digs = match (self.event, self.filter.digs) {
            (EventTypeEnum::D, Some(DigsEnum::Defense)) => Some(s.digs_defense.to_string()),
            (EventTypeEnum::D, Some(DigsEnum::Cover)) => Some(s.digs_cover.to_string()),
            _ => None,
        };
        [
            fundamental,
            digs,
            evals,
            player,
            zone,
            start,
            target,
            sets,
            rotation,
            phase,
            role,
            reception,
            previous,
            scheme,
            p1,
            late,
            close,
            scope,
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
    }

    fn retrend(&mut self) {
        let trend = Trend::of_stats(self.live.as_ref(), self.series, self.recent);
        // the direct errors of the figure, a red line each
        self.trend = match self.live.as_ref().and_then(|l| l.trend.get(self.series)) {
            Some(line) => trend.with_errors(line, &self.hidden_sets),
            None => trend,
        }
        .without_sets(&self.hidden_sets);
        // the other team of a match scouted on both sides, on the same chart
        if let (true, Some(versus)) = (self.compare, self.versus.as_ref()) {
            let other = Trend::of_stats(Some(versus), self.series, self.recent);
            self.trend = self.trend.clone().against(other, &self.hidden_sets);
        }
        self.points = self
            .live
            .iter()
            .flat_map(|l| l.points.iter())
            .filter(|p| !self.hidden_sets.contains(&p.set_number))
            .cloned()
            .collect();
    }

    /// Where the column of the filters goes, to keep the row of the arrows
    /// in sight, once they moved it.
    pub fn take_scroll(&mut self) -> Option<(iced::widget::Id, f32)> {
        let last = self.filters().len().saturating_sub(1).max(1);
        std::mem::take(&mut self.scroll).then(|| {
            (
                iced::widget::Id::new(FILTERS),
                self.row as f32 / last as f32,
            )
        })
    }

    /// The trend of a match: its sets shown or hidden by their number.
    fn toggles_sets(&self) -> bool {
        !self.is_team() && self.current() == Page::Trend && !self.set_numbers().is_empty()
    }

    /// The sets of the trend of a match.
    fn set_numbers(&self) -> Vec<u8> {
        self.live
            .as_ref()
            .and_then(|l| l.trend.first())
            .map(|l| l.sets.iter().map(|s| s.set_number).collect())
            .unwrap_or_default()
    }

    /// Whether the team has competitions to choose from: more than one, or
    /// one chosen, to go back from.
    fn has_competitions(&self) -> bool {
        self.analysis
            .as_ref()
            .is_some_and(|a| a.competitions.len() > 1 || self.competition.is_some())
    }

    /// Few filters: a bar over the page. The team of a match doesn't
    /// count, so a match of both sides lays out as one of a side.
    fn filters_on_top(&self) -> bool {
        self.page_filters().len() <= FILTERS_ON_TOP
    }

    fn current(&self) -> Page {
        PAGES.get(self.page).copied().unwrap_or(Page::Summary)
    }

    fn filters(&self) -> Vec<Filter> {
        let side = self.sides.as_ref().map(|_| Filter::Side);
        side.into_iter().chain(self.page_filters()).collect()
    }

    /// The filters of the page, the team of the match left out.
    fn page_filters(&self) -> Vec<Filter> {
        let zones = self
            .detail
            .as_ref()
            .and_then(|d| d.fundamental.as_ref())
            .is_some_and(|f| !f.targets.is_empty());
        // side by side, no player: they're of one of the two teams
        let player = (!self.compare && self.locked.is_none()).then_some(Filter::Player);
        let narrow = player.into_iter().chain([Filter::Rotation, Filter::Phase]);
        let competition = self.has_competitions().then_some(Filter::Competition);
        let opponent = (self.is_team() && !self.opponents.is_empty()).then_some(Filter::Opponent);
        let first: Vec<Filter> = match (self.is_team(), self.current()) {
            (false, Page::Summary) => return vec![Filter::Scope, Filter::Rotation, Filter::Phase],
            (false, Page::Trend) => return vec![Filter::Series, Filter::Mode],
            (false, Page::Detail) => vec![Filter::Scope, Filter::Event],
            (true, Page::Summary) => vec![Filter::Period],
            (true, Page::Trend) => vec![Filter::Period, Filter::Series],
            (true, Page::Detail) => vec![Filter::Period, Filter::Event],
        };
        let first: Vec<Filter> = opponent
            .into_iter()
            .chain(competition)
            .chain(first)
            .collect();
        let detail = self.current() == Page::Detail;
        let digs = (detail && self.event == EventTypeEnum::D).then_some(Filter::Digs);
        let zones = (detail && zones).then_some(Filter::Zones);
        first
            .into_iter()
            .chain(narrow)
            .chain(SITUATION)
            .chain(digs)
            .chain(zones)
            .collect()
    }

    fn scopes(&self) -> Vec<StatsScope> {
        self.live
            .as_ref()
            .map(|l| l.sets.clone())
            .unwrap_or_default()
            .into_iter()
            .map(|number| StatsScope::Set { number })
            .chain([StatsScope::Match])
            .collect()
    }

    /// The series of the trend: of the match, or of the team.
    fn series_count(&self) -> usize {
        match &self.analysis {
            Some(a) if self.is_team() => a.trend.len(),
            _ => self.live.as_ref().map_or(0, |l| l.trend.len()),
        }
    }

    /// The message ← (or →) sends on a filter.
    fn changed(&self, filter: Filter, forward: bool) -> Option<Message> {
        let detail = self.detail.as_ref();
        let evals = |groups: bool| -> Vec<Vec<EvalEnum>> {
            std::iter::once(vec![])
                .chain(
                    self.choices
                        .groups
                        .iter()
                        .filter(move |_| groups)
                        .map(|g| g.evals.clone()),
                )
                .chain(self.choices.symbols.iter().map(|s| vec![s.value]))
                .collect()
        };
        match filter {
            Filter::Side => {
                let now = (!self.compare).then_some(self.side);
                let all: &[Option<MatchSide>] = &[None, Some(MatchSide::A), Some(MatchSide::B)];
                ui::cycle(all, &now, forward).map(Message::Side)
            }
            Filter::Scope => ui::cycle(&self.scopes(), &self.scope, forward).map(Message::Scope),
            Filter::Period => self.choice.cycle(forward).map(Message::Period),
            Filter::Opponent => {
                // each opponent, then the comparison with it (the summary)
                let comparable = self.current() != Page::Trend;
                let ids: Vec<(Option<uuid::Uuid>, bool)> = [(None, false)]
                    .into_iter()
                    .chain(self.opponents.iter().flat_map(|o| {
                        [(Some(o.id), false), (Some(o.id), true)]
                            .into_iter()
                            .filter(move |(_, versus)| comparable || !versus)
                    }))
                    .collect();
                ui::cycle(&ids, &(self.opponent, self.compare), forward).map(|(o, versus)| {
                    match versus {
                        true => Message::Versus,
                        false => Message::Opponent(o),
                    }
                })
            }
            Filter::Competition => {
                let ids: Vec<Option<uuid::Uuid>> = [None]
                    .into_iter()
                    .chain(
                        self.analysis
                            .iter()
                            .flat_map(|a| a.competitions.iter().map(|c| Some(c.id))),
                    )
                    .collect();
                ui::cycle(&ids, &self.competition, forward).map(Message::Competition)
            }
            Filter::Series => {
                let series: Vec<usize> = (0..self.series_count()).collect();
                ui::cycle(&series, &self.series, forward).map(Message::Series)
            }
            Filter::Mode => Some(Message::Recent(!self.recent)),
            Filter::Zones => Some(Message::Efficiency(!self.efficiency)),
            Filter::Event => {
                let events: Vec<EventTypeEnum> = detail
                    .map(|d| d.fundamentals.iter().map(|f| f.value).collect())
                    .unwrap_or_default();
                ui::cycle(&events, &self.event, forward).map(Message::Event)
            }
            Filter::Player => {
                let players: Vec<Vec<String>> = [vec![]]
                    .into_iter()
                    .chain(self.choosable_players().iter().map(|p| vec![p.id.clone()]))
                    .collect();
                ui::cycle(&players, &self.filter.players, forward).map(Message::Players)
            }
            Filter::Rotation => {
                let rotations: Vec<Vec<u8>> = [vec![]]
                    .into_iter()
                    .chain(
                        detail
                            .into_iter()
                            .flat_map(|d| d.rotations.iter().map(|r| vec![r.value])),
                    )
                    .collect();
                ui::cycle(&rotations, &self.filter.rotations, forward).map(Message::Rotations)
            }
            Filter::Phase => {
                let phases: Vec<Option<PhaseEnum>> = [None]
                    .into_iter()
                    .chain(
                        detail
                            .into_iter()
                            .flat_map(|d| d.phases.iter().map(|p| Some(p.value))),
                    )
                    .collect();
                ui::cycle(&phases, &self.filter.phase, forward).map(Message::Phase)
            }
            Filter::Role => {
                let roles: Vec<Vec<RoleEnum>> = [vec![]]
                    .into_iter()
                    .chain(self.choices.roles.iter().map(|r| vec![r.value]))
                    .collect();
                ui::cycle(&roles, &self.filter.roles, forward).map(Message::Roles)
            }
            Filter::Reception => {
                ui::cycle(&evals(true), &self.filter.reception, forward).map(Message::Reception)
            }
            Filter::Previous => {
                ui::cycle(&evals(true), &self.filter.previous, forward).map(Message::Previous)
            }
            Filter::SetType => {
                let sets: Vec<Vec<SetTypeEnum>> = std::iter::once(vec![])
                    .chain(self.choices.set_types.iter().map(|t| vec![t.value]))
                    .collect();
                ui::cycle(&sets, &self.filter.set_types, forward).map(Message::SetTypes)
            }
            Filter::Scheme => {
                let schemes: Vec<Option<ReceptionSchemeEnum>> = [None]
                    .into_iter()
                    .chain(self.choices.schemes.iter().map(|s| Some(s.value)))
                    .collect();
                ui::cycle(&schemes, &self.filter.scheme, forward).map(Message::Scheme)
            }
            Filter::InvertedP1 => ui::cycle(
                &[None, Some(false), Some(true)],
                &self.filter.inverted_p1,
                forward,
            )
            .map(Message::InvertedP1),
            Filter::Late => ui::cycle(&[None, Some(false), Some(true)], &self.filter.late, forward)
                .map(Message::Late),
            Filter::Close => ui::cycle(
                &[None, Some(true), Some(false)],
                &self.filter.close,
                forward,
            )
            .map(Message::Close),
            Filter::Digs => ui::cycle(
                &[None, Some(DigsEnum::Defense), Some(DigsEnum::Cover)],
                &self.filter.digs,
                forward,
            )
            .map(Message::Digs),
        }
    }

    /// A period changed: read again if it's whole and new.
    fn reperiod(&mut self) {
        if let Some(period) = self.choice.period().filter(|p| *p != self.period) {
            self.period = period;
            self.load();
        }
    }

    pub fn update(&mut self, message: Message) -> Outcome {
        match message {
            Message::Page(page) => {
                match (self.is_team(), PAGES.get(page)) {
                    // only the summary and the detail compare the matches of two teams
                    (true, Some(Page::Trend)) if self.compare => {
                        self.compare = false;
                        self.load();
                    }
                    _ => (),
                }
                self.page = page.min(PAGES.len() - 1);
                self.row = 0;
            }
            Message::Side(Some(side)) => self.sided(side, false),
            Message::Side(None) => self.sided(MatchSide::A, true),
            Message::Scope(scope) => {
                self.scope = scope;
                self.load();
            }
            Message::Competition(competition) => {
                self.competition = competition;
                self.load();
            }
            Message::Opponent(opponent) => {
                // the competitions are of the other team too
                self.opponent = opponent;
                self.compare = false;
                self.competition = None;
                self.forget_picks();
                self.load();
            }
            Message::Versus => {
                // the players chosen are of one of the two teams
                self.compare = self.opponent.is_some();
                self.filter.players.clear();
                self.load();
            }
            Message::Series(series) => {
                self.series = series;
                self.retrend();
            }
            Message::Recent(recent) => {
                self.recent = recent;
                self.retrend();
            }
            Message::ToggleSet(set) => {
                self.hidden_sets = match self.hidden_sets.contains(&set) {
                    true => self
                        .hidden_sets
                        .iter()
                        .copied()
                        .filter(|s| *s != set)
                        .collect(),
                    false => self.hidden_sets.iter().copied().chain([set]).collect(),
                };
                self.retrend();
            }
            Message::Event(event) => {
                self.asked = event;
                self.event = event;
                self.clear_pick();
                self.load();
            }
            Message::Players(_) if self.locked.is_some() => {}
            Message::Players(players) => {
                self.filter.players = players;
                self.load();
            }
            Message::Rotations(rotations) => {
                self.filter.rotations = rotations;
                self.load();
            }
            Message::Phase(phase) => {
                self.filter.phase = phase;
                self.load();
            }
            Message::Efficiency(efficiency) => self.efficiency = efficiency,
            Message::Period(message) => {
                let shown = self
                    .analysis
                    .as_ref()
                    .and_then(|a| a.from.as_deref().zip(a.to.as_deref()));
                self.choice.update(message, shown);
                self.reperiod();
            }
            Message::Roles(roles) => {
                self.filter.roles = roles;
                self.load();
            }
            Message::Reception(evals) => {
                self.filter.reception = evals;
                self.load();
            }
            Message::Previous(evals) => {
                self.filter.previous = evals;
                self.load();
            }
            Message::SetTypes(sets) => {
                self.filter.set_types = sets;
                self.load();
            }
            Message::Scheme(scheme) => {
                self.filter.scheme = scheme;
                self.load();
            }
            Message::InvertedP1(inverted) => {
                self.filter.inverted_p1 = inverted;
                self.load();
            }
            Message::Late(late) => {
                self.filter.late = late;
                self.load();
            }
            Message::Close(close) => {
                self.filter.close = close;
                self.load();
            }
            Message::Digs(digs) => {
                self.filter.digs = digs;
                self.load();
            }
            Message::ClipEval(eval) => {
                let picked = self.clip_evals.contains(&eval);
                self.clip_evals.retain(|e| *e != eval);
                if !picked {
                    self.clip_evals.push(eval);
                }
                self.recount();
            }
            Message::ClipZone(zone) => {
                self.clip_zone = (self.clip_zone != Some(zone)).then_some(zone);
                self.recount();
            }
            Message::ClipTarget(target) => {
                self.clip_target = (self.clip_target != Some(target)).then_some(target);
                self.recount();
            }
            Message::ServePath(start, zone) => {
                let picked =
                    self.filter.serve_start == Some(start) && self.clip_target == Some(zone);
                self.clip_target = (!picked).then_some(zone);
                match picked {
                    // the arrow again: all of them, from every zone
                    true => self.filter.serve_start = None,
                    false => self.filter.serve_start = Some(start),
                }
                self.load();
            }
            Message::ServeStart(start) => {
                self.filter.serve_start = (self.filter.serve_start != Some(start)).then_some(start);
                self.load();
            }
            Message::ClearPick => {
                self.clear_pick();
                self.recount();
            }
            Message::Watch => return self.watch(),
        }
        let rows = self.filters().len();
        self.row = self.row.min(rows.saturating_sub(1));
        Outcome::Stay
    }

    fn clear_pick(&mut self) {
        self.clip_evals.clear();
        self.clip_zone = None;
        self.clip_target = None;
    }

    /// The actions picked in the video, if they can be watched.
    fn watch(&self) -> Outcome {
        match (self.watchable(), self.is_team()) {
            (true, false) => Outcome::Watch(self.pick()),
            // the ones without a video too: said left out of the video made
            (true, true) => Outcome::WatchTour(self.tour.clone()),
            (false, _) => Outcome::Stay,
        }
    }

    /// The keys of the period: + − the last matches; the digits, ⌫,
    /// space, PgUp PgDn the two days.
    pub fn key(&mut self, ck: KeyCombination) -> Outcome {
        let rows = self.filters().len().max(1);
        let pages = PAGES.len();
        let previous_page =
            ck == key!(shift - tab) || ck == key!(shift - backtab) || ck == key!(backtab);
        if self.filters().get(self.row) == Some(&Filter::Period)
            && let Some(message) = self.choice.key(ck)
        {
            return self.update(Message::Period(message));
        }
        // on the trend of a match, the number of a set shows or hides it
        let set =
            keymap::digit(&ck).filter(|n| self.toggles_sets() && self.set_numbers().contains(n));
        match ck {
            _ if let Some(set) = set => self.update(Message::ToggleSet(set)),
            k if k == BACK_KEY => Outcome::Back,
            k if k == key!(v) => self.watch(),
            k if k == key!(tab) => self.update(Message::Page((self.page + 1) % pages)),
            _ if previous_page => self.update(Message::Page((self.page + pages - 1) % pages)),
            k if k == key!(down) => {
                self.row = (self.row + 1) % rows;
                self.scroll = true;
                Outcome::Stay
            }
            k if k == key!(up) => {
                self.row = (self.row + rows - 1) % rows;
                self.scroll = true;
                Outcome::Stay
            }
            k if k == key!(left) || k == key!(right) => {
                let changed = self
                    .filters()
                    .get(self.row)
                    .and_then(|f| self.changed(*f, k == key!(right)));
                match changed {
                    Some(message) => self.update(message),
                    None => Outcome::Stay,
                }
            }
            _ => Outcome::Stay,
        }
    }

    pub fn hints(&self, s: &Strings) -> Vec<(String, String)> {
        let period = match self.filters().get(self.row) {
            Some(Filter::Period) => self.choice.hints(s),
            _ => vec![],
        };
        [
            ("⇧⇥ ⇥".to_string(), s.page.to_string()),
            ("↑ ↓".to_string(), s.filter.to_string()),
            ("← →".to_string(), s.change.to_string()),
        ]
        .into_iter()
        .chain(period)
        .chain(self.toggles_sets().then(|| {
            let sets = self.set_numbers();
            let keys = match (sets.first(), sets.last()) {
                (Some(first), Some(last)) if first != last => format!("{first}–{last}"),
                (Some(first), _) => first.to_string(),
                _ => String::new(),
            };
            (keys, s.toggle_set.to_string())
        }))
        .chain(
            self.watchable()
                .then(|| ("v".to_string(), s.watch_clips.to_string())),
        )
        .chain([("Esc".to_string(), s.back.to_string())])
        .collect()
    }

    // --- view ------------------------------------------------------------

    pub fn view<'a>(&'a self, s: &'static Strings, c: Colors) -> Element<'a, Message> {
        let names = [s.summary, s.trend, s.detail];
        let tabs = row(names
            .iter()
            .enumerate()
            .map(|(i, name)| ui::pill(name, i == self.page, Some(Message::Page(i)), c)))
        .spacing(6);
        let filters = self.filters();
        // a few filters: a bar over the page, the page as wide as the screen
        let few = self.filters_on_top();
        let filters: Vec<Element<'a, Message>> = filters
            .into_iter()
            .enumerate()
            .map(|(i, f)| self.filter_row(f, i == self.row, few, s, c))
            .collect();
        let error: Element<'a, Message> = match &self.error {
            Some(e) => notice::banner(Level::Error, e, c),
            None => space::vertical().height(0).into(),
        };
        let empty = self
            .analysis
            .as_ref()
            .is_some_and(|a| self.is_team() && a.matches.is_empty());
        let page: Element<'a, Message> = match (self.current(), &self.live, empty) {
            (_, _, true) => ui::panel(None, small(s.no_matches_period, c), c),
            (_, None, _) => space::vertical().into(),
            (Page::Summary, Some(live), _) => match self.versus.as_ref().filter(|_| self.compare) {
                Some(versus) => {
                    iced::widget::scrollable(crate::compare::comparison(live, versus, s, c))
                        .height(Length::Fill)
                        .into()
                }
                None => {
                    responsive(move |size| summary(live, s, c, size.height >= SUMMARY_TALL)).into()
                }
            },
            (Page::Trend, Some(live), _) => match &self.analysis {
                Some(a) if self.is_team() => self.matches_page(a, s, c),
                _ => self.trend_page(live, s, c),
            },
            (Page::Detail, _, _) => self.detail_page(s, c),
        };
        match few {
            true => {
                // each as wide as its pills, on the next line when the
                // window is narrow
                let bar = Row::with_children(filters)
                    .spacing(32)
                    .wrap()
                    .vertical_spacing(8);
                column![
                    tabs,
                    ui::panel(None, container(bar).width(Length::Fill), c),
                    error,
                    container(page).height(Length::Fill)
                ]
                .spacing(12)
                .into()
            }
            // the filters fill the column, scrolling inside when many
            false => {
                let left = container(ui::panel(
                    None,
                    // the bar beside the pills, not over them
                    scrollable(Column::with_children(filters).spacing(8))
                        .spacing(SCROLLBAR_GAP)
                        .id(iced::widget::Id::new(FILTERS))
                        .height(Length::Fill)
                        .width(Length::Fill),
                    c,
                ))
                .height(Length::Fill)
                .width(Length::Fixed(FILTERS_WIDTH));
                let right = column![error, container(page).height(Length::Fill)]
                    .spacing(12)
                    .width(Length::Fill);
                // the tabs where they are on the other pages: over everything
                column![tabs, row![left, right].spacing(14).height(Length::Fill)]
                    .spacing(12)
                    .into()
            }
        }
    }

    /// A filter: its name, then a pill each choice; the row the arrows are
    /// on lit. In the bar over the page (`top`) the name as wide as it is.
    fn filter_row<'a>(
        &'a self,
        filter: Filter,
        on: bool,
        top: bool,
        s: &'static Strings,
        c: Colors,
    ) -> Element<'a, Message> {
        let pill = |label: String, chosen: bool, message: Message| {
            ui::pill(&label, chosen, Some(message), c)
        };
        let all = |chosen: bool, message: Message| pill(s.filter_all.to_string(), chosen, message);
        let detail = self.detail.as_ref();
        let evals = |chosen: &Vec<EvalEnum>, message: fn(Vec<EvalEnum>) -> Message| {
            let toggled = |e: EvalEnum| -> Vec<EvalEnum> {
                let mut evals: Vec<EvalEnum> = chosen.iter().copied().filter(|c| *c != e).collect();
                if !chosen.contains(&e) {
                    evals.push(e);
                }
                evals
            };
            let names = [s.positive_group, s.negative_group];
            [all(chosen.is_empty(), message(vec![]))]
                .into_iter()
                .chain(
                    self.choices
                        .groups
                        .iter()
                        .zip(names)
                        .filter(|(g, _)| g.evals.len() > 1)
                        .map(|(g, name)| {
                            let same = same_set(chosen, &g.evals);
                            pill(
                                format!("{name} {}", g.symbols),
                                same,
                                message(match same {
                                    true => vec![],
                                    false => g.evals.clone(),
                                }),
                            )
                        }),
                )
                .chain(self.choices.symbols.iter().map(|sym| {
                    pill(
                        sym.symbol.clone(),
                        chosen.contains(&sym.value),
                        message(toggled(sym.value)),
                    )
                }))
                .collect::<Vec<_>>()
        };
        let (name, pills): (&str, Vec<Element<'a, Message>>) = match filter {
            Filter::Period => return self.period_row(on, s, c),
            // no name, no marker: the teams speak for themselves; every
            // page compares them
            Filter::Side => {
                let pills: Vec<Element<'a, Message>> = self
                    .sides
                    .iter()
                    .flat_map(|(a, b)| {
                        [
                            (s.compare.to_string(), None),
                            (a.clone(), Some(MatchSide::A)),
                            (b.clone(), Some(MatchSide::B)),
                        ]
                    })
                    .map(|(name, side)| {
                        let chosen = match side {
                            None => self.compare,
                            Some(side) => !self.compare && side == self.side,
                        };
                        pill(name, chosen, Message::Side(side))
                    })
                    .collect();
                return iced::widget::Row::with_children(pills)
                    .spacing(4)
                    .wrap()
                    .vertical_spacing(4)
                    .into();
            }
            Filter::Opponent => {
                (
                    s.stats_team,
                    [ui::team_pill(
                        &self.team_picture,
                        &self.team_name,
                        self.opponent.is_none(),
                        Message::Opponent(None),
                        c,
                    )]
                    .into_iter()
                    .chain(self.opponents.iter().zip(&self.opponent_pictures).map(
                        |(o, picture)| {
                            ui::team_pill(
                                picture,
                                &o.name,
                                self.opponent == Some(o.id) && !self.compare,
                                Message::Opponent(Some(o.id)),
                                c,
                            )
                        },
                    ))
                    .chain(
                        (self.opponent.is_some() && self.current() == Page::Summary)
                            .then(|| pill(s.compare.to_string(), self.compare, Message::Versus)),
                    )
                    .collect(),
                )
            }
            Filter::Competition => {
                return period::competition_line(
                    on,
                    self.analysis
                        .as_ref()
                        .map_or(&[], |a| a.competitions.as_slice()),
                    self.competition,
                    Message::Competition,
                    s,
                    c,
                );
            }
            Filter::Scope => (
                s.sets,
                self.scopes()
                    .into_iter()
                    .map(|scope| {
                        let label = match scope {
                            StatsScope::Set { number } => format!("{} {number}", s.set_n),
                            StatsScope::Match => s.whole_match.to_string(),
                        };
                        pill(label, scope == self.scope, Message::Scope(scope))
                    })
                    .collect(),
            ),
            Filter::Series => {
                let names: Vec<String> = match &self.analysis {
                    Some(a) if self.is_team() => a.trend.iter().map(|l| l.name.clone()).collect(),
                    _ => self
                        .live
                        .iter()
                        .flat_map(|l| l.trend.iter().map(|t| t.name.clone()))
                        .collect(),
                };
                (
                    s.series,
                    names
                        .into_iter()
                        .enumerate()
                        .map(|(i, name)| {
                            pill(ui::capitalized(&name), i == self.series, Message::Series(i))
                        })
                        .collect(),
                )
            }
            Filter::Mode => (
                s.mode,
                vec![
                    pill(s.so_far.to_string(), !self.recent, Message::Recent(false)),
                    pill(
                        s.last_touches.to_string(),
                        self.recent,
                        Message::Recent(true),
                    ),
                ],
            ),
            Filter::Zones => (
                s.zones_view,
                vec![
                    pill(
                        s.zone_density.to_string(),
                        !self.efficiency,
                        Message::Efficiency(false),
                    ),
                    pill(
                        ui::capitalized(s.efficiency),
                        self.efficiency,
                        Message::Efficiency(true),
                    ),
                ],
            ),
            Filter::Event => (
                s.fundamental,
                detail
                    .iter()
                    .flat_map(|d| d.fundamentals.iter())
                    .map(|f| {
                        pill(
                            ui::capitalized(&f.name),
                            f.value == self.event,
                            Message::Event(f.value),
                        )
                    })
                    .collect(),
            ),
            Filter::Player => (
                s.player,
                [all(
                    self.filter.players.is_empty(),
                    Message::Players(vec![]),
                )]
                .into_iter()
                .chain(self.choosable_players().iter().map(|p| {
                    pill(
                        format!("{} {}", p.number, p.name),
                        self.filter.players.contains(&p.id),
                        Message::Players(toggled(&self.filter.players, &p.id)),
                    )
                }))
                .collect(),
            ),
            Filter::Rotation => (
                s.rotation,
                [all(
                    self.filter.rotations.is_empty(),
                    Message::Rotations(vec![]),
                )]
                .into_iter()
                .chain(detail.iter().flat_map(|d| d.rotations.iter()).map(|r| {
                    pill(
                        r.name.clone(),
                        self.filter.rotations.contains(&r.value),
                        Message::Rotations(toggled(&self.filter.rotations, &r.value)),
                    )
                }))
                .collect(),
            ),
            Filter::Phase => (
                s.phase,
                [all(self.filter.phase.is_none(), Message::Phase(None))]
                    .into_iter()
                    .chain(detail.iter().flat_map(|d| d.phases.iter()).map(|p| {
                        pill(
                            ui::capitalized(&p.name),
                            self.filter.phase == Some(p.value),
                            Message::Phase(Some(p.value)),
                        )
                    }))
                    .collect(),
            ),
            Filter::Role => (
                s.role,
                [all(self.filter.roles.is_empty(), Message::Roles(vec![]))]
                    .into_iter()
                    .chain(self.choices.roles.iter().map(|r| {
                        pill(
                            ui::capitalized(&r.name),
                            self.filter.roles.contains(&r.value),
                            Message::Roles(toggled(&self.filter.roles, &r.value)),
                        )
                    }))
                    .collect(),
            ),
            Filter::Reception => (
                s.rally_reception,
                evals(&self.filter.reception, Message::Reception),
            ),
            Filter::Previous => (
                s.touch_before,
                evals(&self.filter.previous, Message::Previous),
            ),
            Filter::SetType => {
                let chosen = &self.filter.set_types;
                (
                    s.set_type,
                    [all(chosen.is_empty(), Message::SetTypes(vec![]))]
                        .into_iter()
                        .chain(self.choices.set_types.iter().map(|t| {
                            let mut toggled: Vec<SetTypeEnum> =
                                chosen.iter().copied().filter(|c| *c != t.value).collect();
                            if !chosen.contains(&t.value) {
                                toggled.push(t.value);
                            }
                            ui::tip(
                                pill(
                                    t.code.clone(),
                                    chosen.contains(&t.value),
                                    Message::SetTypes(toggled),
                                ),
                                &t.name,
                                c,
                            )
                        }))
                        .collect(),
                )
            }
            Filter::Scheme => (
                s.reception_scheme,
                [all(self.filter.scheme.is_none(), Message::Scheme(None))]
                    .into_iter()
                    .chain(self.choices.schemes.iter().map(|sc| {
                        pill(
                            ui::fill(s.receivers, &[sc.receivers.to_string()]),
                            self.filter.scheme == Some(sc.value),
                            Message::Scheme(Some(sc.value)),
                        )
                    }))
                    .collect(),
            ),
            Filter::InvertedP1 => (
                s.p1_kind,
                vec![
                    all(self.filter.inverted_p1.is_none(), Message::InvertedP1(None)),
                    pill(
                        s.canonical.to_string(),
                        self.filter.inverted_p1 == Some(false),
                        Message::InvertedP1(Some(false)),
                    ),
                    pill(
                        s.inverted.to_string(),
                        self.filter.inverted_p1 == Some(true),
                        Message::InvertedP1(Some(true)),
                    ),
                ],
            ),
            Filter::Late => (
                s.set_moment,
                vec![
                    all(self.filter.late.is_none(), Message::Late(None)),
                    pill(
                        s.before_20.to_string(),
                        self.filter.late == Some(false),
                        Message::Late(Some(false)),
                    ),
                    pill(
                        s.from_20.to_string(),
                        self.filter.late == Some(true),
                        Message::Late(Some(true)),
                    ),
                ],
            ),
            Filter::Close => (
                s.score_gap,
                vec![
                    all(self.filter.close.is_none(), Message::Close(None)),
                    pill(
                        s.close_score.to_string(),
                        self.filter.close == Some(true),
                        Message::Close(Some(true)),
                    ),
                    pill(
                        s.wide_score.to_string(),
                        self.filter.close == Some(false),
                        Message::Close(Some(false)),
                    ),
                ],
            ),
            Filter::Digs => (
                s.digs,
                [
                    (s.digs_all, None),
                    (s.digs_defense, Some(DigsEnum::Defense)),
                    (s.digs_cover, Some(DigsEnum::Cover)),
                ]
                .into_iter()
                .map(|(label, digs)| {
                    pill(
                        label.to_string(),
                        self.filter.digs == digs,
                        Message::Digs(digs),
                    )
                })
                .collect(),
            ),
        };
        match (filter, top) {
            // the grouping says what they are: no name
            (Filter::Series | Filter::Mode, _) => iced::widget::Row::with_children(pills)
                .spacing(4)
                .wrap()
                .vertical_spacing(4)
                .into(),
            (_, true) => ui::choice_inline(name, on, pills, c),
            (_, false) => ui::choice_line(name, on, pills, c),
        }
    }

    /// The period: the last month, the last matches (+ −), two days written
    /// or picked on the calendar; then the matches it takes.
    fn period_row<'a>(&'a self, on: bool, s: &'static Strings, c: Colors) -> Element<'a, Message> {
        let chosen: Element<'a, Message> = match &self.analysis {
            Some(a) => small(
                period::caption(
                    a.from.as_deref(),
                    a.to.as_deref(),
                    a.matches.len(),
                    &a.skipped,
                    s,
                ),
                c,
            )
            .into(),
            None => space::vertical().height(0).into(),
        };
        self.choice
            .view(on, chosen, &self.played, Message::Period, s, c)
    }

    fn trend_page<'a>(
        &'a self,
        live: &'a LiveStats,
        s: &'static Strings,
        c: Colors,
    ) -> Element<'a, Message> {
        // the sets: a toggle each, their line shown or not
        let legend = row(self
            .set_numbers()
            .into_iter()
            .map(|n| set_toggle(n, !self.hidden_sets.contains(&n), s, c)))
        .push(small(format!("- - {}", s.whole_match), c))
        .spacing(14);
        // two teams: the solid lines are the first's, the dashed the other's,
        // the match across in their colours; else the direct errors
        let legend = match self.versus.as_ref().filter(|_| self.compare) {
            Some(versus) => legend
                .push(
                    text(format!("── {}", live.team_name))
                        .size(SIZE_SMALL)
                        .color(theme::TEAM_US),
                )
                .push(
                    text(format!("╌╌ {}", versus.team_name))
                        .size(SIZE_SMALL)
                        .color(theme::TEAM_THEM),
                ),
            None => legend.push(
                text(format!("│ {}", s.direct_errors))
                    .size(SIZE_SMALL)
                    .color(theme::LOST),
            ),
        };
        let name = live
            .trend
            .get(self.series)
            .map_or(s.trend.to_string(), |l| ui::capitalized(&l.name));
        let body: Element<'a, Message> = match self.trend.is_empty() {
            true => small(s.no_rallies, c).into(),
            false => self.trend_body(live, s, c),
        };
        ui::panel(Some(&name), column![legend, body].spacing(10), c)
    }

    /// The chart and, under it, the points of the sets: a rally a column,
    /// the same in both, as wide as the room allows and never narrower than
    /// `RALLY_WIDTH`; past the room both scroll across together, the sets
    /// and the names staying on the left.
    fn trend_body<'a>(
        &'a self,
        live: &'a LiveStats,
        s: &'static Strings,
        c: Colors,
    ) -> Element<'a, Message> {
        let trend = self.trend.clone();
        // the sets hidden left out here too
        let points = &self.points;
        responsive(move |size| {
            let shown = points.iter().filter(|p| !p.points.is_empty()).count();
            let rows = match shown {
                0 => 0.0,
                n => n as f32 * SET_ROWS + (n - 1) as f32 * SET_GAP + POINTS_TITLE,
            };
            // the scroll bar under the rows
            let chart_height = (size.height - rows - 14.0).max(160.0);
            let columns = trend.points as f32;
            let width = ((size.width - TREND_GUTTER) / columns).max(RALLY_WIDTH);
            let title: Element<'a, Message> = match shown {
                0 => space::vertical().height(0).into(),
                _ => container(small(s.point_sequence, c))
                    .height(POINTS_TITLE)
                    .align_y(Alignment::End)
                    .padding(iced::Padding::default().bottom(4))
                    .into(),
            };
            let left = column![
                space::vertical().height(chart_height),
                title,
                points_names(points, (&live.team_name, &live.opponent), s)
            ]
            .width(TREND_GUTTER)
            .clip(true);
            let across = column![
                charts::canvas_view(
                    trend.clone(),
                    c,
                    Length::Fixed(width * columns),
                    Length::Fixed(chart_height)
                ),
                space::vertical().height(match shown {
                    0 => 0.0,
                    _ => POINTS_TITLE,
                }),
                points_rows(points, width, c)
            ]
            .padding(iced::Padding::default().bottom(14));
            row![
                left,
                iced::widget::scrollable(across)
                    .direction(iced::widget::scrollable::Direction::Horizontal(
                        iced::widget::scrollable::Scrollbar::new(),
                    ))
                    .width(Length::Fill)
            ]
            .into()
        })
        .into()
    }

    /// The figure of the team match by match, with the moving average.
    fn matches_page<'a>(
        &'a self,
        a: &'a TeamAnalysis,
        s: &'static Strings,
        c: Colors,
    ) -> Element<'a, Message> {
        let Some(line) = a.trend.get(self.series) else {
            return space::vertical().into();
        };
        let trend = MatchesTrend::of(
            line,
            a.matches.iter().map(|m| short_day(s, &m.day)).collect(),
            a.matches.iter().map(|m| m.opponent.clone()).collect(),
            s.touches,
        );
        let legend = matches_legend(a.matches.len(), line.overall, s, c);
        let chart: Element<'a, Message> = match trend.is_empty() {
            true => small(s.no_rallies, c).into(),
            false => charts::matches_view(trend, c),
        };
        ui::panel(
            Some(&ui::capitalized(&line.name)),
            column![legend, chart].spacing(10),
            c,
        )
    }

    fn detail_page<'a>(&'a self, s: &'static Strings, c: Colors) -> Element<'a, Message> {
        let page = self.detail_figures(s, c);
        // the actions to watch are of one team
        match self.clips.filter(|_| !self.compare) {
            Some(_) => column![self.watch_bar(s, c), page].spacing(10).into(),
            None => page,
        }
    }

    /// The actions of the detail in the video: how many, the evaluations
    /// and zones picked cleared, or why not.
    fn watch_bar<'a>(&'a self, s: &'static Strings, c: Colors) -> Element<'a, Message> {
        let count = self.clips.unwrap_or(0);
        let picked =
            !self.clip_evals.is_empty() || self.clip_zone.is_some() || self.clip_target.is_some();
        let clear: Element<'a, Message> = match picked {
            true => ui::pill(
                &format!("✕ {}", s.filter_all),
                false,
                Some(Message::ClearPick),
                c,
            ),
            false => space::horizontal().width(0).into(),
        };
        let without = self.tour.iter().filter(|m| !m.has_video).count();
        let said: Element<'a, Message> = match (self.is_team(), self.has_video, count, without) {
            (true, _, _, 1..) => {
                small(ui::fill(s.clips_without_video, &[without.to_string()]), c).into()
            }
            (false, false, _, _) => small(s.clips_no_video, c).into(),
            (_, _, 0, _) => small(s.clips_none, c).into(),
            (_, _, _, _) => small(s.clips_pick_hint, c).into(),
        };
        let how_many = match self.is_team() {
            true => ui::fill(
                s.clips_in_matches,
                &[count.to_string(), self.watched().count().to_string()],
            ),
            false => ui::fill(s.clips_count, &[count.to_string()]),
        };
        let watch = ui::pill(
            &format!("▶ {}", s.watch_clips),
            self.watchable(),
            self.watchable().then_some(Message::Watch),
            c,
        );
        row![
            watch,
            ui::body(how_many),
            clear,
            container(said).width(Length::Fill).align_x(Alignment::End),
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .into()
    }

    fn detail_figures<'a>(&'a self, s: &'static Strings, c: Colors) -> Element<'a, Message> {
        let Some(detail) = &self.detail else {
            return space::vertical().into();
        };
        // side by side: the figures of the fundamental, no zones or players
        let both = self.versus_detail.as_ref().filter(|_| self.compare);
        if let (Some(fa), Some(fb), Some(live), Some(versus)) = (
            detail.fundamental.as_ref().filter(|f| f.total > 0),
            both.and_then(|d| d.fundamental.as_ref()),
            self.live.as_ref(),
            self.versus.as_ref(),
        ) {
            return iced::widget::scrollable(crate::compare::detail(
                fa,
                fb,
                (&live.team_name, &versus.team_name),
                s,
                c,
            ))
            .height(Length::Fill)
            .into();
        }
        match (&detail.fundamental, &detail.freeballs) {
            (Some(f), _) if f.total == 0 => ui::panel(None, small(s.no_events, c), c),
            (Some(f), _) => self.fundamental(f, s, c),
            (None, Some(fb)) => {
                let exploited = fb.exploited.as_ref();
                tiles(
                    vec![
                        Tile::new(s.freeballs_given, fb.given.to_string(), c.text, None),
                        Tile::new(
                            s.freeballs_received,
                            fb.received.map_or("–".to_string(), |r| r.to_string()),
                            c.text,
                            None,
                        ),
                        Tile::new(
                            s.freeballs_exploited,
                            pct(exploited.map(|e| e.percentage)),
                            c.text,
                            exploited.map(|e| {
                                ui::fill(
                                    s.of_total,
                                    &[e.exploited.to_string(), e.total.to_string()],
                                )
                            }),
                        ),
                    ],
                    c,
                )
            }
            (None, None) => space::vertical().into(),
        }
    }

    /// How the evaluations went and the figures; the zones; the players.
    fn fundamental<'a>(
        &'a self,
        f: &'a FundamentalDetail,
        s: &'static Strings,
        c: Colors,
    ) -> Element<'a, Message> {
        let most = f.evals.iter().map(|e| e.share).fold(1.0, f64::max);
        let evals = f.evals.iter().map(|e| {
            let color = grade_color(tone_grade(&e.tone), c);
            let body = row![
                text(e.symbol.clone())
                    .size(SIZE_BODY)
                    .font(theme::fonts().bold)
                    .color(color)
                    .width(Length::Fixed(20.0)),
                ui::body(ui::capitalized(&e.name)).width(Length::Fixed(150.0)),
                bar(e.share, most, color),
                ui::body(e.count)
                    .width(Length::Fixed(36.0))
                    .align_x(Alignment::End),
                small(format!("{:.0}%", e.share), c)
                    .width(Length::Fixed(44.0))
                    .align_x(Alignment::End),
            ]
            .spacing(8)
            .align_y(Alignment::Center);
            // picked to watch only those, of a match
            let message = self.clips.map(|_| Message::ClipEval(e.eval));
            ui::list_row(body, self.clip_evals.contains(&e.eval), message, c)
        });
        let grade = f.grade.map_or(c.text, |g| grade_color(g, c));
        let figures = column![
            tiles(
                vec![
                    Tile::new(
                        &ui::capitalized(s.efficiency),
                        pct(f.efficiency),
                        grade,
                        None
                    ),
                    Tile::new(s.positiveness, pct(f.positiveness), c.text, None),
                    Tile::new(s.total, f.total.to_string(), c.text, None),
                ],
                c
            ),
            tiles(
                vec![
                    Tile::new(
                        s.errors,
                        f.errors.to_string(),
                        match f.unforced_errors > 0 {
                            true => c.danger,
                            false => c.text,
                        },
                        Some(ui::fill(
                            s.unforced_detail,
                            &[f.unforced_errors.to_string()]
                        )),
                    ),
                    Tile::new(
                        s.points,
                        f.points.map_or("–".to_string(), |p| p.to_string()),
                        c.text,
                        None,
                    ),
                    Tile::new(s.faults, f.faults.to_string(), c.text, None),
                    Tile::new(
                        s.rallies_per_point,
                        f.phases_per_point
                            .as_ref()
                            .map_or("–".to_string(), |r| format!("{:.2}", r.per_point)),
                        c.text,
                        f.phases_per_point.as_ref().map(|r| {
                            ui::fill(s.of_total, &[r.won.to_string(), r.rallies.to_string()])
                        }),
                    ),
                ],
                c
            ),
        ]
        .spacing(8);
        let left = ui::panel(
            None,
            column![Column::with_children(evals).spacing(2), figures].spacing(16),
            c,
        );
        let zones: Vec<Element<'a, Message>> = [
            (!f.zones.is_empty()).then(|| self.attack_zones(f, s, c)),
            (!f.serve_starts.is_empty()).then(|| self.serve_starts(f, s, c)),
            (!f.serve_starts.is_empty()).then(|| self.serve_paths(f, s, c)),
            (!f.targets.is_empty()).then(|| self.targets(f, s, c)),
            (!f.blockers.is_empty()).then(|| self.blockers(f, s, c)),
        ]
        .into_iter()
        .flatten()
        .collect();
        let middle = Column::with_children(zones).spacing(12);
        // the players fill their column, scrolling on their own
        let right = self.players(f, s, c);
        row![
            scrollable(column![left, middle].spacing(12))
                .spacing(SCROLLBAR_GAP)
                .height(Length::Fill)
                .width(Length::FillPortion(1)),
            container(right)
                .height(Length::Fill)
                .width(Length::FillPortion(1)),
        ]
        .spacing(14)
        .height(Length::Fill)
        .into()
    }

    fn targets<'a>(
        &'a self,
        f: &'a FundamentalDetail,
        s: &'static Strings,
        c: Colors,
    ) -> Element<'a, Message> {
        let (title, told) = match self.event {
            EventTypeEnum::P => (s.receptions_by_zone, s.reception_zones_told),
            EventTypeEnum::A => (s.attacks_by_zone, s.attack_zones_told),
            EventTypeEnum::D => (s.digs_by_zone, s.dig_zones_told),
            EventTypeEnum::B => (s.blocks_by_zone, s.block_zones_told),
            _ => (s.serves_by_zone, s.serve_zones_told),
        };
        // only the serves from the zone picked
        let title = match (self.event, self.filter.serve_start) {
            (EventTypeEnum::S, Some(start)) => {
                format!("{title} · {}", ui::fill(s.serve_from, &[start.to_string()]))
            }
            _ => title.to_string(),
        };
        let most = f
            .targets
            .iter()
            .flatten()
            .map(|t| t.count)
            .fold(1.0, f64::max);
        let grid = Column::with_children(f.targets.iter().map(|cells| {
            Row::with_children(cells.iter().map(|t| self.target(t, most, c)))
                .spacing(4)
                .into()
        }))
        .spacing(4);
        let conflicts: Element<'a, Message> = match &f.on_conflicts {
            Some(on) => {
                let all = ui::fill(
                    s.on_conflicts,
                    &[on.count.to_string(), format!("{:.0}", on.share)],
                );
                let efficiency = match (on.efficiency, self.efficiency) {
                    (Some(e), true) => format!(" · {e:+.0}%"),
                    _ => String::new(),
                };
                ui::body(format!("{all}{efficiency}")).into()
            }
            None => space::vertical().height(0).into(),
        };
        ui::panel(
            Some(&title),
            column![
                small(
                    ui::fill(told, &[f.targets_told.to_string(), f.total.to_string()]),
                    c
                ),
                grid,
                conflicts
            ]
            .spacing(8),
            c,
        )
    }

    /// A zone of the court: how many went there, or how well.
    fn target<'a>(&self, t: &TargetStats, most: f64, c: Colors) -> Element<'a, Message> {
        let some = t.count > 0.0;
        let cell = self.zone_tile(t.label.clone(), t.count, t.share, t.efficiency, most, c);
        // picked to watch only its actions, of a match
        let message = self
            .clips
            .filter(|_| some)
            .map(|_| Message::ClipTarget(t.value));
        container(pickable(
            cell,
            self.clip_target == Some(t.value),
            message,
            c,
        ))
        .width(match t.zone {
            true => Length::FillPortion(3),
            false => Length::FillPortion(1),
        })
        .into()
    }

    /// Our serves by the zone they started from, below the court as our
    /// server sees our end line: a click shows where they went only from
    /// there (their actions only too), again from all.
    fn serve_starts<'a>(
        &'a self,
        f: &'a FundamentalDetail,
        s: &'static Strings,
        c: Colors,
    ) -> Element<'a, Message> {
        let most = f
            .serve_starts
            .iter()
            .map(|z| f64::from(z.count))
            .fold(1.0, f64::max);
        let cells = f.serve_starts.iter().map(|z| {
            let tile = self.zone_tile(
                z.label.clone(),
                f64::from(z.count),
                z.share,
                z.efficiency,
                most,
                c,
            );
            let picked = self.filter.serve_start == Some(z.value);
            let message = (z.count > 0 || picked).then_some(Message::ServeStart(z.value));
            container(pickable(tile, picked, message, c))
                .width(Length::Fill)
                .into()
        });
        ui::panel(
            Some(s.serves_by_start),
            column![
                small(
                    ui::fill(
                        s.serve_starts_told,
                        &[f.serve_starts_told.to_string(), f.total.to_string()]
                    ),
                    c
                ),
                Row::with_children(cells).spacing(4),
            ]
            .spacing(8),
            c,
        )
    }

    /// Where our serves went from where they started, on the whole court
    /// (see `paths`): a click on a zone of our end line or on an arrow
    /// narrows to its serves, again to all.
    fn serve_paths<'a>(
        &'a self,
        f: &'a FundamentalDetail,
        s: &'static Strings,
        c: Colors,
    ) -> Element<'a, Message> {
        let both: f64 = f.serve_paths.iter().map(|p| p.count).sum();
        let chart = crate::paths::PathsChart {
            paths: &f.serve_paths,
            starts: &f.serve_starts,
            targets: &f.targets,
            start: self.filter.serve_start,
            path: self.filter.serve_start.zip(self.clip_target),
            colors: c,
        };
        let canvas: Element<'a, crate::paths::Pick> = iced::widget::canvas(chart)
            .width(Length::Fill)
            .height(Length::Fixed(PATHS_HEIGHT))
            .into();
        ui::panel(
            Some(s.serve_paths),
            column![
                small(
                    ui::fill(
                        s.serve_paths_told,
                        &[crate::paths::count(both), f.total.to_string()]
                    ),
                    c
                ),
                canvas.map(|pick| match pick {
                    crate::paths::Pick::Start(start) => Message::ServeStart(start),
                    crate::paths::Pick::Path(start, zone) => Message::ServePath(start, zone),
                }),
                paths_legend(s, c),
            ]
            .spacing(8),
            c,
        )
    }

    /// A zone: its label, how many (two cells of different zones count
    /// half in each) and of how many, or how well.
    fn zone_tile<'a>(
        &self,
        label: String,
        count: f64,
        share: f64,
        efficiency: Option<f64>,
        most: f64,
        c: Colors,
    ) -> Element<'a, Message> {
        let some = count > 0.0;
        let shown = match count.fract() == 0.0 {
            true => format!("{count:.0}"),
            false => format!("{count:.1}"),
        };
        let (background, value, detail) = match (self.efficiency, efficiency) {
            (false, _) => (
                some.then(|| theme::mix(c.panel, c.accent, (count / most) as f32)),
                match some {
                    true => format!("{share:.0}%"),
                    false => String::new(),
                },
                match some {
                    true => format!("({shown})"),
                    false => String::new(),
                },
            ),
            (true, Some(e)) => (
                Some(grade_color((e + 100.0) / 200.0, c)),
                format!("{e:+.0}%"),
                format!("n={shown}"),
            ),
            // too few to tell
            (true, None) => (
                None,
                match some {
                    true => format!("({shown})"),
                    false => String::new(),
                },
                String::new(),
            ),
        };
        let ink = match background {
            Some(b) if b.r * 0.299 + b.g * 0.587 + b.b * 0.114 > 0.55 => theme::DARK.background,
            _ => c.text,
        };
        container(
            column![
                text(label).size(SIZE_SMALL).color(ink),
                text(value)
                    .size(SIZE_BODY)
                    .font(theme::fonts().bold)
                    .color(ink),
                text(detail).size(SIZE_SMALL).color(ink),
            ]
            .align_x(Alignment::Center)
            .spacing(1),
        )
        .padding(6)
        .width(Length::Fill)
        .align_x(Alignment::Center)
        .style(move |_| container::Style {
            background: background.map(Into::into),
            border: iced::border::rounded(6).color(c.border).width(1),
            ..container::Style::default()
        })
        .into()
    }

    fn blockers<'a>(
        &'a self,
        f: &'a FundamentalDetail,
        s: &'static Strings,
        c: Colors,
    ) -> Element<'a, Message> {
        let title = match self.event {
            EventTypeEnum::B => s.blocks_by_blockers,
            _ => s.attacks_by_block,
        };
        let rows = f.blockers.iter().map(|b| {
            let shown = b.count > 0;
            let color = match shown {
                true => c.text,
                false => c.muted,
            };
            row![
                ui::body(b.name.clone()).color(color).width(Length::Fill),
                ui::body(match shown {
                    true => format!("{:.0}% ({})", b.share, b.count),
                    false => "–".to_string(),
                })
                .color(color),
                text(b.efficiency.map_or(String::new(), |e| format!("{e:+.0}%")))
                    .size(SIZE_BODY)
                    .font(theme::fonts().bold)
                    .color(
                        b.efficiency
                            .map_or(c.muted, |e| grade_color((e + 100.0) / 200.0, c))
                    )
                    .width(Length::Fixed(64.0))
                    .align_x(Alignment::End),
            ]
            .spacing(10)
            .into()
        });
        ui::panel(
            Some(title),
            column![
                small(
                    ui::fill(
                        s.blockers_told,
                        &[f.blockers_told.to_string(), f.total.to_string()]
                    ),
                    c
                ),
                Column::with_children(rows).spacing(4)
            ]
            .spacing(8),
            c,
        )
    }

    /// The players compared: a click narrows to one, again to all.
    fn players<'a>(
        &'a self,
        f: &'a FundamentalDetail,
        s: &'static Strings,
        c: Colors,
    ) -> Element<'a, Message> {
        let num = |v: String, w: f32| ui::body(v).width(Length::Fixed(w)).align_x(Alignment::End);
        let head = row![
            space::horizontal(),
            small(s.total, c)
                .width(Length::Fixed(44.0))
                .align_x(Alignment::End),
            small(ui::capitalized(s.efficiency), c)
                .width(Length::Fixed(56.0))
                .align_x(Alignment::End),
            small("+", c)
                .width(Length::Fixed(44.0))
                .align_x(Alignment::End),
            small(s.points, c)
                .width(Length::Fixed(52.0))
                .align_x(Alignment::End),
            small("=", c)
                .width(Length::Fixed(36.0))
                .align_x(Alignment::End),
        ]
        .spacing(4)
        .padding([0, 10]);
        let rows = f.players.iter().map(|p| {
            let chosen = self.filter.players.contains(&p.player.id);
            let body = row![
                text(p.player.number.to_string())
                    .size(SIZE_BODY)
                    .font(theme::fonts().bold)
                    .color(c.accent)
                    .width(Length::Fixed(30.0)),
                ui::logo_slot(self.photos.get(&p.player.id), 24.0),
                ui::name(p.player.name.clone()),
                num(p.total.to_string(), 44.0),
                text(pct(p.efficiency))
                    .size(SIZE_BODY)
                    .font(theme::fonts().bold)
                    .color(p.grade.map_or(c.text, |g| grade_color(g, c)))
                    .width(Length::Fixed(56.0))
                    .align_x(Alignment::End),
                num(pct(p.positiveness), 44.0),
                num(p.points.map_or("–".to_string(), |p| p.to_string()), 52.0),
                num(p.errors.to_string(), 36.0),
            ]
            .spacing(4)
            .align_y(Alignment::Center);
            let message = Message::Players(toggled(&self.filter.players, &p.player.id));
            ui::list_row(body, chosen, Some(message), c)
        });
        ui::panel(
            Some(&ui::capitalized(s.players)),
            column![
                head,
                scrollable(Column::with_children(rows).spacing(2)).height(Length::Fill)
            ]
            .spacing(6)
            .height(Length::Fill),
            c,
        )
    }
}

/// A cell of the detail to click, to watch only its actions: lit when
/// picked.
/// How high the chart of the serve paths is: the whole court, 9 by 18
/// meters with our end line under it, readable in a column.
const PATHS_HEIGHT: f32 = 600.0;

fn pickable<'a>(
    content: impl Into<Element<'a, Message>>,
    picked: bool,
    message: Option<Message>,
    c: Colors,
) -> Element<'a, Message> {
    button(content)
        .padding(0)
        .on_press_maybe(message)
        .style(move |_, status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let ring = match (picked, hovered) {
                (true, _) => c.accent,
                (false, true) => c.border,
                (false, false) => Color::TRANSPARENT,
            };
            button::Style {
                background: None,
                text_color: c.text,
                border: iced::border::rounded(8).color(ring).width(2),
                ..button::Style::default()
            }
        })
        .into()
}

impl StatsScreen {
    /// The attacks set to each zone of the net, and the kills.
    fn attack_zones<'a>(
        &'a self,
        f: &'a FundamentalDetail,
        s: &'static Strings,
        c: Colors,
    ) -> Element<'a, Message> {
        let cell = |zone: u8| -> Element<'a, Message> {
            let z = f.zones.iter().find(|z| z.zone == zone);
            let cell = container(
                column![
                    small(zone, c),
                    big(
                        pct(z.map(|z| z.share)),
                        match z {
                            Some(_) => c.text,
                            None => c.muted,
                        }
                    ),
                    small(
                        z.map_or(String::new(), |z| ui::fill(
                            s.kill_rate,
                            &[pct(Some(z.conversion))]
                        )),
                        c
                    ),
                ]
                .align_x(Alignment::Center),
            )
            .width(Length::Fill)
            .align_x(Alignment::Center);
            let message = self.clips.map(|_| Message::ClipZone(zone));
            container(pickable(cell, self.clip_zone == Some(zone), message, c))
                .width(Length::Fill)
                .into()
        };
        ui::panel(
            Some(s.distribution),
            ui::court_frame(
                row![cell(4), cell(3), cell(2)],
                row![space::horizontal(), cell(8), cell(9)],
                c,
            ),
            c,
        )
    }
}

/// The summary: the fundamentals and the phases; the rotations and the
/// distribution; the errors.
/// How tall the summary must have room for, its columns filling it; less,
/// they scroll as they are.
const SUMMARY_TALL: f32 = 540.0;

/// Room between the parts of a panel: as it fills, the parts spread.
fn gap<'a>(tall: bool) -> Element<'a, Message> {
    match tall {
        true => space::vertical().into(),
        false => space::vertical().height(4).into(),
    }
}

/// A part of a panel taking its share of the height, when tall.
fn share<'a>(content: impl Into<Element<'a, Message>>, tall: bool) -> Element<'a, Message> {
    match tall {
        true => container(content)
            .height(Length::Fill)
            .align_y(Alignment::Center)
            .into(),
        false => content.into(),
    }
}

fn height(tall: bool) -> Length {
    match tall {
        true => Length::Fill,
        false => Length::Shrink,
    }
}

fn summary<'a>(
    live: &'a LiveStats,
    s: &'static Strings,
    c: Colors,
    tall: bool,
) -> Element<'a, Message> {
    let graded = |v: Option<f64>, g: Option<f64>| {
        text(pct(v))
            .size(SIZE_BODY)
            .font(theme::fonts().bold)
            .color(g.map_or(c.text, |g| grade_color(g, c)))
            .width(Length::Fixed(56.0))
            .align_x(Alignment::End)
    };
    let num = |n: String, w: f32| ui::body(n).width(Length::Fixed(w)).align_x(Alignment::End);
    let head = row![
        space::horizontal(),
        small(s.total, c)
            .width(Length::Fixed(44.0))
            .align_x(Alignment::End),
        small("#", c)
            .width(Length::Fixed(36.0))
            .align_x(Alignment::End),
        small("=", c)
            .width(Length::Fixed(36.0))
            .align_x(Alignment::End),
        small(s.efficiency, c)
            .width(Length::Fixed(56.0))
            .align_x(Alignment::End),
    ];
    let fundamentals = live.fundamentals.iter().map(|f| {
        row![
            ui::body(ui::capitalized(&f.name)).width(Length::Fill),
            num(f.total.to_string(), 44.0),
            num(f.perfect.to_string(), 36.0),
            num(f.errors.to_string(), 36.0),
            graded(f.efficiency, f.grade),
        ]
        .into()
    });
    let level: Element<'a, Message> = match live
        .fundamentals
        .iter()
        .filter(|f| f.total > 0)
        .all(|f| f.grade.is_none())
        && live.fundamentals.iter().any(|f| f.total > 0)
    {
        true => small(s.set_team_level, c).into(),
        false => space::vertical().height(0).into(),
    };
    let phase = |name: &str, p: &Option<PhaseStats>| -> Element<'a, Message> {
        row![
            ui::body(name.to_string()).width(Length::Fill),
            small(
                p.as_ref()
                    .map(|p| ui::fill(s.of_total, &[p.won.to_string(), p.rallies.to_string()]))
                    .unwrap_or_default(),
                c
            ),
            graded(
                p.as_ref().map(|p| p.percentage),
                p.as_ref().and_then(|p| p.grade)
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    };
    let attack = |name: &str, a: &Option<scout4all_mobile::AttackStats>| -> Element<'a, Message> {
        match a {
            // the counts under the name: they never run into it
            Some(a) => column![
                row![
                    ui::body(name.to_string()).width(Length::Fill),
                    graded(Some(a.efficiency), a.grade),
                ]
                .spacing(8)
                .align_y(Alignment::Center),
                small(
                    format!(
                        "{} · #{} · ={} · /{}",
                        a.total, a.kills, a.errors, a.blocked
                    ),
                    c
                ),
            ]
            .into(),
            None => space::vertical().height(0).into(),
        }
    };
    let possessions = live.side_out_possessions.iter().map(|p| {
        row![
            ui::body(p.name.clone()).width(Length::Fill),
            small(
                ui::fill(s.of_total, &[p.won.to_string(), p.total.to_string()]),
                c
            ),
            graded(p.percentage, None),
        ]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
    });
    // the figures of the team, its rallies: none with players chosen; of
    // the phases in the figures, one or both
    let nothing = || -> Element<'a, Message> { space::vertical().height(0).into() };
    let side_out = live.phases.contains(&PhaseEnum::SideOut);
    let at_break = live.phases.contains(&PhaseEnum::Break);
    let phases: Element<'a, Message> = match live.team_figures {
        true => Column::with_children(
            [
                side_out.then(|| phase(s.side_out, &live.side_out)),
                at_break.then(|| phase(s.break_point, &live.break_points)),
            ]
            .into_iter()
            .flatten(),
        )
        .spacing(6)
        .into(),
        false => nothing(),
    };
    let by_possession: Element<'a, Message> = match live.team_figures && side_out {
        true => column![
            gap(tall),
            ui::section(s.side_out_by_possession, c),
            Column::with_children(possessions).spacing(match tall {
                true => 10,
                false => 4,
            }),
        ]
        .spacing(6)
        .into(),
        false => nothing(),
    };
    let first = ui::panel(
        Some(s.summary),
        column![
            head,
            Column::with_children(fundamentals).spacing(match tall {
                true => 10,
                false => 4,
            }),
            level,
            gap(tall),
            phases,
            attack(s.first_attack, &live.first_attack),
            attack(s.counter_attack, &live.counter_attack),
            by_possession,
        ]
        .spacing(6)
        .height(height(tall)),
        c,
    );
    // the rallies won of the played ones
    let played = |p: &PhaseStats| ui::fill(s.of_total, &[p.won.to_string(), p.rallies.to_string()]);
    let cell = |top: Element<'a, Message>, bottom: String| -> Element<'a, Message> {
        column![top, small(bottom, c)]
            .align_x(Alignment::End)
            .width(Length::FillPortion(2))
            .into()
    };
    // one phase has the figures of all the rallies already
    let both = side_out && at_break;
    let rotations = live.rotations.iter().map(move |r| {
        // the points won minus lost, then the rallies won
        let side = |p: &Option<PhaseStats>| {
            cell(
                row![
                    small(p.as_ref().map(|p| signed(p.balance)).unwrap_or_default(), c),
                    graded(
                        p.as_ref().map(|p| p.percentage),
                        p.as_ref().and_then(|p| p.grade),
                    ),
                ]
                .spacing(6)
                .align_y(Alignment::Center)
                .into(),
                p.as_ref().map(played).unwrap_or_default(),
            )
        };
        let total = || {
            cell(
                text(
                    r.total
                        .as_ref()
                        .map_or("-".to_string(), |t| signed(t.balance)),
                )
                .size(SIZE_BODY)
                .font(theme::fonts().bold)
                .color(match r.total.as_ref().map(|t| t.balance) {
                    Some(1..) => c.won,
                    Some(..=-1) => c.lost,
                    _ => c.text,
                })
                .into(),
                r.total.as_ref().map(played).unwrap_or_default(),
            )
        };
        share(
            Row::with_children(
                [
                    Some(
                        ui::body(r.name.clone())
                            .width(Length::Fixed(ROTATION_NAME))
                            .into(),
                    ),
                    side_out.then(|| side(&r.side_out)),
                    at_break.then(|| side(&r.break_points)),
                    both.then(total),
                ]
                .into_iter()
                .flatten(),
            )
            .spacing(12)
            .align_y(Alignment::Center),
            tall,
        )
    });
    let header = |label: &'static str| {
        small(label, c)
            .width(Length::FillPortion(2))
            .align_x(Alignment::End)
    };
    let second = ui::panel(
        Some(s.rotations),
        column![
            Row::with_children(
                [
                    Some(
                        space::horizontal()
                            .width(Length::Fixed(ROTATION_NAME))
                            .into()
                    ),
                    side_out.then(|| header(s.side_out).into()),
                    at_break.then(|| header(s.break_point).into()),
                    both.then(|| header(s.total).into()),
                ]
                .into_iter()
                .flatten()
            )
            .spacing(12),
            Column::with_children(rotations)
                .spacing(6)
                .height(height(tall)),
        ]
        .spacing(6)
        .height(height(tall)),
        c,
    );
    let zone = |zone: u8| -> Element<'a, Message> {
        let z = live.distribution.iter().find(|z| z.zone == zone);
        column![
            small(zone, c),
            big(
                z.map_or("–".to_string(), |z| format!("{:.0}%", z.share)),
                match z {
                    Some(_) => c.text,
                    None => c.muted,
                }
            ),
            text(z.map_or(String::new(), |z| {
                format!(
                    "{} · {}",
                    ui::fill(s.zone_attacks, &[z.attacks.total.to_string()]),
                    pct(Some(z.attacks.efficiency))
                )
            }))
            .size(SIZE_SMALL)
            .color(
                z.and_then(|z| z.attacks.grade)
                    .map_or(c.muted, |g| grade_color(g, c))
            ),
        ]
        .align_x(Alignment::Center)
        .width(Length::Fill)
        .into()
    };
    let distribution: Element<'a, Message> = match live.distribution.is_empty() {
        true => small(s.no_attacks, c).into(),
        false => share(
            ui::court_frame(
                row![zone(4), zone(3), zone(2)],
                row![space::horizontal(), zone(8), zone(9)],
                c,
            ),
            tall,
        ),
    };
    let third = ui::panel(Some(s.distribution), distribution, c);
    let most = live
        .unforced_by_event
        .iter()
        .chain(live.forced_by_event.iter())
        .map(|e| f64::from(e.count))
        .fold(1.0, f64::max);
    let group = |title: &str, total: u32, errors: &'a [ErrorCount], forced: bool| {
        let color = match forced {
            true => c.muted,
            false => c.danger,
        };
        let rows = errors.iter().map(move |e| {
            row![
                ui::body(error_name(e.event, forced, s)).width(Length::Fixed(170.0)),
                bar(f64::from(e.count), most, color),
                ui::body(e.count)
                    .width(Length::Fixed(32.0))
                    .align_x(Alignment::End),
            ]
            .spacing(8)
            .align_y(Alignment::Center)
            .into()
        });
        column![
            row![
                ui::body(title.to_string())
                    .font(theme::fonts().bold)
                    .width(Length::Fill),
                big(total, color),
            ]
            .align_y(Alignment::Center),
            Column::with_children(rows).spacing(4),
        ]
        .spacing(6)
    };
    // ours come at break point, theirs in side out
    let aces = || {
        let (value, whose) = match (at_break, side_out) {
            (true, true) => (
                format!("{} – {}", live.aces, live.aces_against),
                s.ours_theirs,
            ),
            (true, false) => (live.aces.to_string(), s.ours),
            (false, _) => (live.aces_against.to_string(), s.theirs),
        };
        tile(s.aces, value, c.text, Some(whose.to_string()), c)
    };
    // theirs: of the team, not with players chosen
    let counts = match live.team_figures {
        true => row![
            tile(
                s.opponent_errors,
                live.opponent_errors.to_string(),
                c.text,
                Some(format!("{} {}", s.opponent_points, live.opponent_points)),
                c,
            ),
            aces(),
        ],
        false => row![aces()],
    }
    .spacing(8);
    let fourth = ui::panel(
        Some(s.errors),
        column![
            group(
                s.unforced_errors,
                live.unforced_errors,
                &live.unforced_by_event,
                false
            ),
            gap(tall),
            group(
                s.forced_errors,
                live.forced_errors,
                &live.forced_by_event,
                true
            ),
            gap(tall),
            counts,
        ]
        .spacing(14)
        .height(height(tall)),
        c,
    );
    let columns = row![
        container(first)
            .width(Length::FillPortion(1))
            .height(height(tall)),
        container(
            match live.team_figures {
                true => column![
                    container(second).height(match tall {
                        true => Length::FillPortion(3),
                        false => Length::Shrink,
                    }),
                    container(third).height(match tall {
                        true => Length::FillPortion(2),
                        false => Length::Shrink,
                    }),
                ],
                // the rotations are of the team
                false => column![container(third).height(match tall {
                    true => Length::Fill,
                    false => Length::Shrink,
                })],
            }
            .spacing(14)
        )
        .width(Length::FillPortion(1))
        .height(height(tall)),
        container(fourth)
            .width(Length::FillPortion(1))
            .height(height(tall)),
    ]
    .spacing(14);
    match tall {
        true => columns.height(Length::Fill).into(),
        false => scrollable(columns).into(),
    }
}

fn error_name(event: EventTypeEnum, forced: bool, s: &Strings) -> String {
    match (forced, event) {
        (false, EventTypeEnum::S) => s.error_serve,
        (false, EventTypeEnum::A) => s.error_attack,
        (false, EventTypeEnum::B) => s.error_block_invasion,
        (false, EventTypeEnum::F) => s.faults,
        (true, EventTypeEnum::A) => s.error_blocked,
        (true, EventTypeEnum::B) => s.error_block,
        (true, EventTypeEnum::P) => s.error_reception,
        (true, EventTypeEnum::D) => s.error_dig,
        _ => "",
    }
    .to_string()
}

#[cfg(test)]
#[allow(clippy::unreachable)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn the_arrows_go_round_the_choices() {
        let options = [None, Some(1), Some(2)];
        assert_eq!(ui::cycle(&options, &None, true), Some(Some(1)));
        assert_eq!(ui::cycle(&options, &None, false), Some(Some(2)));
        assert_eq!(ui::cycle(&options, &Some(2), true), Some(None));
        // a choice no longer there: the first
        assert_eq!(ui::cycle(&options, &Some(7), true), Some(None));
        assert_eq!(ui::cycle::<u8>(&[], &1, true), None);
    }

    #[test]
    fn the_numbers_go_where_the_language_puts_them() {
        let numbers = ["3".to_string(), "8".to_string()];
        assert_eq!(ui::fill("{1} su {2}", &numbers), "3 su 8");
        assert_eq!(ui::fill("{2} 中 {1}", &numbers), "8 中 3");
    }

    use {
        crate::strings::strings,
        scout4all_core::{
            match_form::MatchForm,
            player_form::PlayerForm,
            shapes::{
                country::CountryCode,
                enums::{GenderEnum, LanguageEnum, TeamClassificationEnum, TeamSideEnum},
            },
            team_form::TeamForm,
        },
    };

    /// A team of seven and two matches played, a set each with our serves:
    /// three aces on 24/10, an ace and an error on 31/10.
    pub(crate) fn team_with_two_matches(core: &Scout4All) -> String {
        team_with_matches(core, ["", ""])
    }

    /// As `team_with_two_matches`, each match of its competition (a cup).
    pub(crate) fn team_with_matches(core: &Scout4All, competitions: [&str; 2]) -> String {
        let team = core
            .save_team(
                None,
                TeamForm {
                    name: "Cortona".into(),
                    classification: Some(TeamClassificationEnum::Regional),
                    gender: Some(GenderEnum::Women),
                    country: CountryCode::known("IT"),
                    year: "2026".into(),
                },
            )
            .unwrap();
        for n in 1..=7 {
            core.save_player(
                team.clone(),
                None,
                PlayerForm {
                    name: format!("P{n}"),
                    role: Some(RoleEnum::OutsideHitter),
                    number: n.to_string(),
                    birth_date: String::new(),
                    height_cm: String::new(),
                    notes: String::new(),
                    nationality: None,
                    dominant_hand: None,
                    federation_id: String::new(),
                    email: String::new(),
                    phone_country: None,
                    phone: String::new(),
                    birth_place: String::new(),
                    person: None,
                },
                false,
            )
            .unwrap();
        }
        let ids: Vec<String> = core
            .team(team.clone())
            .unwrap()
            .players
            .into_iter()
            .map(|p| p.id)
            .collect();
        for ((opponent, date, serves), competition) in [
            (
                "Arezzo",
                "2026-10-24T18:00:00+02:00",
                vec![EvalEnum::Perfect; 3],
            ),
            (
                "Siena",
                "2026-10-31T18:00:00+01:00",
                vec![EvalEnum::Perfect, EvalEnum::Error],
            ),
        ]
        .into_iter()
        .zip(competitions)
        {
            let m = core
                .save_match(
                    team.clone(),
                    None,
                    MatchForm {
                        opponent: opponent.into(),
                        date: chrono::DateTime::parse_from_rfc3339(date).ok(),
                        home: true,
                        max_substitutions: "6".into(),
                        competition: competition.into(),
                        competition_format: (!competition.is_empty())
                            .then_some(scout4all_core::domain::CompetitionFormat::Cup),
                        ..MatchForm::default()
                    },
                )
                .unwrap();
            let start = core.set_start(team.clone(), m.clone()).unwrap();
            start.choose_serving_team(TeamSideEnum::Us);
            for (position, id) in (1..=6).zip(&ids) {
                start.place(position, Some(id.clone())).unwrap();
            }
            start.choose_setter(Some(ids[0].clone())).unwrap();
            start.choose_libero(Some(ids[6].clone())).unwrap();
            core.start_set(start).unwrap();
            let scouting = core.scouting(team.clone(), m).unwrap();
            for eval in serves {
                scouting.choose_eval(eval).unwrap();
                // each action at its own millisecond of the clock (its time),
                // as when scouting by hand: on a fast machine two in the same
                // one would be the same clip
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        team
    }

    /// The serves of the detail of a match, picked to watch in its video:
    /// how many, only the errors by clicking their row, the pick cleared
    /// with another fundamental; `v` only with a video.
    #[test]
    fn the_actions_of_the_detail_to_watch() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let core =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "it".into()).unwrap();
        let team = team_with_two_matches(&core);
        let siena = core
            .matches(team.clone())
            .unwrap()
            .into_iter()
            .find_map(|m| match m {
                scout4all_mobile::MatchListing::Match { id, opponent, .. }
                    if opponent == "Siena" =>
                {
                    Some(id)
                }
                _ => None,
            })
            .unwrap_or_default();
        let open = |core: &Arc<Scout4All>| {
            let mut screen = StatsScreen::new(core.clone(), team.clone(), siena.clone()).unwrap();
            screen.update(Message::Page(2));
            screen
        };
        let mut screen = open(&core);
        assert_eq!(screen.event, EventTypeEnum::S);
        assert_eq!(screen.clips, Some(2));
        // no video: nothing to watch
        assert!(!screen.has_video && !screen.watchable());
        assert!(matches!(screen.key(key!(v)), Outcome::Stay));
        screen.update(Message::ClipEval(EvalEnum::Error));
        assert_eq!(screen.clips, Some(1));
        assert_eq!(screen.clips_title(s), "Battuta · =");
        screen.update(Message::ClipEval(EvalEnum::Error));
        assert_eq!(screen.clips, Some(2));
        screen.update(Message::ClipEval(EvalEnum::Perfect));
        screen.update(Message::Event(EventTypeEnum::A));
        assert!(screen.clip_evals.is_empty());
        // a video of the match: `v` watches the serves picked
        let (the_match, _) = core.video(&team, &siena).unwrap();
        let profile = scout4all_core::video::VideoProfile {
            files: vec![scout4all_core::video::VideoFile {
                name: None,
                path: "match.mp4".into(),
                start: None,
                ..Default::default()
            }],
            ..Default::default()
        };
        core.save_video(&the_match, &profile).unwrap();
        let mut screen = open(&core);
        assert!(screen.has_video && screen.watchable());
        screen.update(Message::ClipEval(EvalEnum::Error));
        match screen.key(key!(v)) {
            Outcome::Watch(pick) => {
                assert_eq!(pick.event, EventTypeEnum::S);
                assert_eq!(pick.evals, vec![EvalEnum::Error]);
            }
            _ => unreachable!("the serves to watch"),
        }
        assert!(screen.hints(s).iter().any(|(k, _)| k == "v"));
        // on another page, no
        screen.update(Message::Page(0));
        assert!(matches!(screen.key(key!(v)), Outcome::Stay));
        // a team: its matches (see `the_actions_of_the_team_to_watch`)
        let analysis = StatsScreen::team(core.clone(), team.clone(), s).unwrap();
        assert!(analysis.clips.is_some());
    }

    /// Our serves by where they started from: a click on a zone shows
    /// where they went only from there, and picks only their actions;
    /// again, all of them.
    #[test]
    fn the_serves_from_a_zone() {
        use scout4all_core::shapes::court_zone::ServeStartEnum::{Z1, Z5};
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let core =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "it".into()).unwrap();
        let team = team_with_two_matches(&core);
        let arezzo = match_against(&core, &team, "Arezzo");
        let scouting = core.scouting(team.clone(), arezzo.clone()).unwrap();
        // from 1 to 1 twice (from 1 remembered the second time), from 5
        // to 5
        for (start, zone) in [(Some(Z1), 1), (None, 1), (Some(Z5), 5)] {
            if let Some(start) = start {
                scouting.touch_serve_start(start).unwrap();
            }
            scouting.touch_target(zone, "A".into()).unwrap();
            scouting.choose_eval(EvalEnum::Perfect).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let mut screen = StatsScreen::new(core.clone(), team, arezzo).unwrap();
        screen.update(Message::Page(2));
        assert_eq!(screen.event, EventTypeEnum::S);
        let serves = |screen: &StatsScreen| {
            screen
                .detail
                .as_ref()
                .and_then(|d| d.fundamental.clone())
                .unwrap()
        };
        let f = serves(&screen);
        assert_eq!(f.serve_starts_told, 3);
        let counts: Vec<(String, u32)> = f
            .serve_starts
            .iter()
            .map(|z| (z.label.clone(), z.count))
            .collect();
        assert_eq!(
            counts,
            vec![
                ("5".into(), 1),
                ("7".into(), 0),
                ("6".into(), 0),
                ("9".into(), 0),
                ("1".into(), 2)
            ]
        );
        assert_eq!((f.targets_told, screen.clips), (3, Some(6)));
        screen.update(Message::ServeStart(Z1));
        let f = serves(&screen);
        assert_eq!((f.targets_told, screen.clips), (2, Some(2)));
        assert_eq!(f.serve_starts_told, 3);
        assert_eq!(screen.clips_title(s), "Battuta · da 1");
        screen.update(Message::ServeStart(Z1));
        assert_eq!(serves(&screen).targets_told, 3);
        assert_eq!(screen.clips, Some(6));
    }

    /// An arrow of the serve paths: the serves from its start to its zone,
    /// their actions only; again, all of them.
    #[test]
    fn the_serves_along_an_arrow() {
        use scout4all_core::shapes::court_zone::ServeStartEnum::{Z1, Z5};
        let dir = tempfile::tempdir().unwrap();
        let core =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "it".into()).unwrap();
        let team = team_with_two_matches(&core);
        let arezzo = match_against(&core, &team, "Arezzo");
        let scouting = core.scouting(team.clone(), arezzo.clone()).unwrap();
        // from 1 to 1 and to 5, from 5 to 5
        for (start, zone) in [(Some(Z1), 1), (None, 5), (Some(Z5), 5)] {
            if let Some(start) = start {
                scouting.touch_serve_start(start).unwrap();
            }
            scouting.touch_target(zone, "A".into()).unwrap();
            scouting.choose_eval(EvalEnum::Perfect).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let mut screen = StatsScreen::new(core.clone(), team, arezzo).unwrap();
        screen.update(Message::Page(2));
        let paths = |screen: &StatsScreen| -> Vec<String> {
            let f = screen
                .detail
                .as_ref()
                .and_then(|d| d.fundamental.clone())
                .unwrap();
            let mut labels: Vec<String> = f.serve_paths.iter().map(|p| p.label.clone()).collect();
            labels.sort();
            labels
        };
        assert_eq!(paths(&screen), vec!["1 → 1", "1 → 5", "5 → 5"]);
        screen.update(Message::ServePath(Z1, CourtZoneEnum::Z5));
        assert_eq!(paths(&screen), vec!["1 → 1", "1 → 5"]);
        assert_eq!(screen.clips, Some(1));
        screen.update(Message::ServePath(Z1, CourtZoneEnum::Z5));
        assert_eq!(paths(&screen), vec!["1 → 1", "1 → 5", "5 → 5"]);
        assert_eq!(screen.clips, Some(6));
    }

    /// The match of the team against `opponent`.
    pub(crate) fn match_against(core: &Scout4All, team: &str, opponent: &str) -> String {
        core.matches(team.to_string())
            .unwrap()
            .into_iter()
            .find_map(|m| match m {
                scout4all_mobile::MatchListing::Match {
                    id, opponent: o, ..
                } if o == opponent => Some(id),
                _ => None,
            })
            .unwrap_or_default()
    }

    /// A video for the match, starting a minute before now: its events,
    /// just scouted, in it.
    pub(crate) fn with_a_video(core: &Scout4All, team: &str, m: &str) {
        let (the_match, _) = core.video(team, m).unwrap();
        let start = scout4all_mobile::clock::ClockExt::zoned_now(
            &scout4all_mobile::clock::TestClock::new(),
        ) - chrono::TimeDelta::seconds(60);
        let profile = scout4all_core::video::VideoProfile {
            files: vec![scout4all_core::video::VideoFile {
                name: None,
                path: format!("{m}.mp4"),
                start: Some(start),
                ..Default::default()
            }],
            ..Default::default()
        };
        core.save_video(&the_match, &profile).unwrap();
    }

    /// The serves of the team in the period, to watch: the matches with
    /// some, the ones without a video left out; `v` watches the others.
    #[test]
    fn the_actions_of_the_team_to_watch() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let core =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "it".into()).unwrap();
        let team = team_with_two_matches(&core);
        let open = |core: &Arc<Scout4All>| {
            let mut screen = StatsScreen::team(core.clone(), team.clone(), s).unwrap();
            screen.update(Message::Period(period::Message::Kind(Kind::LastMatches)));
            screen.update(Message::Page(2));
            screen
        };
        let mut screen = open(&core);
        let actions = |screen: &StatsScreen| -> Vec<(String, usize, bool)> {
            screen
                .tour
                .iter()
                .map(|m| (m.opponent.clone(), m.events.len(), m.has_video))
                .collect()
        };
        assert_eq!(
            actions(&screen),
            [
                ("Arezzo".to_string(), 3, false),
                ("Siena".to_string(), 2, false)
            ]
        );
        // no video: nothing to watch
        assert_eq!(screen.clips, Some(0));
        assert!(matches!(screen.key(key!(v)), Outcome::Stay));
        // the errors: only Siena
        screen.update(Message::ClipEval(EvalEnum::Error));
        assert_eq!(actions(&screen), [("Siena".to_string(), 1, false)]);
        // a video of Siena: its serves to watch, Arezzo without one (left
        // out, to say so)
        with_a_video(&core, &team, &match_against(&core, &team, "Siena"));
        let mut screen = open(&core);
        assert!(screen.has_video && screen.watchable());
        assert_eq!(screen.clips, Some(2));
        match screen.key(key!(v)) {
            Outcome::WatchTour(matches) => {
                let seen: Vec<_> = matches
                    .iter()
                    .map(|m| (m.opponent.as_str(), m.has_video))
                    .collect();
                assert_eq!(seen, [("Arezzo", false), ("Siena", true)]);
            }
            _ => unreachable!("the serves of Siena to watch"),
        }
    }

    /// The team of the analysis, or an opponent scouted on both sides: the
    /// row is there only with one, by keys; the figures are those of B in
    /// the match, and going back to ours restores them.
    #[test]
    fn the_analysis_of_an_opponent_scouted_on_both_sides() {
        use scout4all_mobile::{DvwChoice, DvwOpponent, DvwSide};
        let s = strings(LanguageEnum::En);
        let dir = tempfile::tempdir().unwrap();
        let core =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "en".into()).unwrap();
        let none = team_with_two_matches(&core);
        let screen = StatsScreen::team(core.clone(), none, s).unwrap();
        assert!(!screen.filters().contains(&Filter::Opponent));
        let imported = core
            .import_dvw(
                include_bytes!("../../core/src/tests/fixtures/three_sets.dvw").to_vec(),
                DvwChoice {
                    opponent: DvwOpponent::NewTeam,
                    side: DvwSide::Home,
                    day: "2015-01-25".into(),
                    max_substitutions: 6,
                    team_id: None,
                    classification: core.classifications().first().map(|c| c.value),
                    gender: core.genders().first().map(|g| g.value),
                    country: core.countries("Ital".into()).first().map(|c| c.value),
                },
            )
            .unwrap();
        let a = core
            .match_stats(
                imported.team_id.clone(),
                imported.match_id.clone(),
                MatchSide::A,
                StatsScope::Match,
                DetailFilter::default(),
            )
            .unwrap();
        let b = core
            .match_stats(
                imported.team_id.clone(),
                imported.match_id,
                MatchSide::B,
                StatsScope::Match,
                DetailFilter::default(),
            )
            .unwrap();
        let mut screen = StatsScreen::team(core, imported.team_id, s).unwrap();
        // every team of the choice with its picture
        assert!(!screen.opponents.is_empty());
        assert_eq!(
            screen.opponent_pictures,
            screen
                .opponents
                .iter()
                .map(|o| ui::TeamPicture::Initials(scout4all_core::names::initials(&o.name)))
                .collect::<Vec<_>>()
        );
        assert_eq!(
            screen.team_picture,
            ui::TeamPicture::Initials(scout4all_core::names::initials(&screen.team_name))
        );
        screen.update(Message::Period(period::Message::Kind(Kind::LastMatches)));
        assert_eq!(screen.filters().first(), Some(&Filter::Opponent));
        let ours = aces(&screen);
        let opponent = screen.opponents.first().map(|o| o.id);
        assert!(opponent.is_some());
        // → on the row: the opponent
        assert_eq!(
            screen
                .changed(Filter::Opponent, true)
                .map(|m| matches!(m, Message::Opponent(o) if o == opponent)),
            Some(true)
        );
        screen.update(Message::Opponent(opponent));
        assert_eq!(aces(&screen), b.aces);
        // its actions to watch: of its side, in the video of the match
        assert!(!screen.tour.is_empty());
        assert!(screen.tour.iter().all(|m| m.side == MatchSide::B));
        screen.update(Message::Opponent(None));
        assert_eq!(aces(&screen), ours);
        assert!(screen.tour.iter().all(|m| m.side == MatchSide::A));
        // the comparison with the opponent: its matches, side by side, only
        // in the summary; → goes from the opponent to it
        screen.update(Message::Opponent(opponent));
        assert!(matches!(
            screen.changed(Filter::Opponent, true),
            Some(Message::Versus)
        ));
        screen.update(Message::Versus);
        assert!(screen.compare);
        assert_eq!(aces(&screen), b.aces);
        assert_eq!(screen.versus.as_ref().map(|v| v.aces), Some(a.aces));
        screen.update(Message::Page(1));
        assert!(!screen.compare && screen.versus.is_none());
        assert_eq!(aces(&screen), b.aces);
        screen.update(Message::Page(0));
        screen.update(Message::Opponent(None));
        assert!(screen.versus.is_none());
    }

    fn aces(screen: &StatsScreen) -> u32 {
        screen.live.as_ref().map_or(0, |l| l.aces)
    }

    /// The competition of a team narrows the analysis and the clips: the
    /// row is there only with more than one, by keys and by pill, and
    /// `all` goes back to the whole.
    #[test]
    fn the_competition_of_a_team() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let core =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "it".into()).unwrap();
        let none = team_with_two_matches(&core);
        let screen = StatsScreen::team(core.clone(), none, s).unwrap();
        assert_eq!(screen.filters().first(), Some(&Filter::Period));
        let team = team_with_matches(&core, ["Coppa", "Lega"]);
        let mut screen = StatsScreen::team(core, team, s).unwrap();
        assert_eq!(screen.filters().first(), Some(&Filter::Competition));
        assert_eq!(screen.competition, None);
        screen.update(Message::Period(period::Message::Kind(Kind::LastMatches)));
        assert_eq!(opponents(&screen), ["Arezzo", "Siena"]);
        // right: the first competition, by name (Coppa)
        screen.key(key!(right));
        let coppa = screen.competition;
        assert!(coppa.is_some());
        assert_eq!(opponents(&screen), ["Arezzo"]);
        assert_eq!(screen.tour.len(), 1);
        screen.key(key!(right));
        assert_eq!(opponents(&screen), ["Siena"]);
        assert_ne!(screen.competition, coppa);
        // one past the last: all of them again
        screen.key(key!(right));
        assert_eq!(screen.competition, None);
        assert_eq!(opponents(&screen), ["Arezzo", "Siena"]);
        assert_eq!(screen.tour.len(), 2);
        // and back by the pill
        screen.update(Message::Competition(coppa));
        assert_eq!(opponents(&screen), ["Arezzo"]);
        screen.update(Message::Competition(None));
        assert_eq!(opponents(&screen), ["Arezzo", "Siena"]);
    }

    fn opponents(screen: &StatsScreen) -> Vec<String> {
        screen
            .analysis
            .iter()
            .flat_map(|a| a.matches.iter().map(|m| m.opponent.clone()))
            .collect()
    }

    /// The period by keys: the last matches (+ −), then the two days
    /// written; a day picked on the calendar; a filter on the situation;
    /// Esc back to the team.
    /// The statistics of a player from their profile: the season first, the
    /// detail the analysis narrowed to them with the same filters and no
    /// player to choose, and back.
    #[test]
    fn the_statistics_of_a_player_and_their_detail() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let core =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "it".into()).unwrap();
        let team = team_with_two_matches(&core);
        let analysis = core
            .team_analysis(
                team.clone(),
                AnalysisPeriod::Season,
                None,
                EventTypeEnum::S,
                DetailFilter::default(),
            )
            .unwrap();
        let server = analysis.detail.players[0].id.clone();
        let mut page = crate::team::TeamScreen::new(core.clone(), team.clone()).unwrap();
        assert!(page.show_profile(&server));
        page.key(s, key!(tab));
        // the next period of the season: the last matches
        page.key(s, key!(right));
        let crate::team::Outcome::PlayerDetail {
            player,
            name,
            filters,
        } = page.key(s, key!(enter))
        else {
            panic!("no detail");
        };
        assert_eq!(player, server);
        assert_eq!(filters.period, AnalysisPeriod::LastMatches { count: 4 });
        let mut detail = StatsScreen::player(core, team, player, &name, *filters, s).unwrap();
        assert_eq!(detail.filter.players, std::slice::from_ref(&server));
        assert_eq!(detail.period, AnalysisPeriod::LastMatches { count: 4 });
        assert!(!detail.filters().contains(&Filter::Player));
        detail.update(Message::Players(vec![]));
        assert_eq!(detail.filter.players, std::slice::from_ref(&server));
        assert!(matches!(detail.key(BACK_KEY), Outcome::Back));
        let back = detail.player_filters().map(|(p, f)| (p, f.period));
        assert_eq!(
            back,
            Some((server, AnalysisPeriod::LastMatches { count: 4 }))
        );
    }

    #[test]
    fn the_analysis_of_a_team_by_keys() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let core =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "it".into()).unwrap();
        let team = team_with_two_matches(&core);
        // from the team, s
        let mut from = crate::team::TeamScreen::new(core.clone(), team.clone()).unwrap();
        assert!(matches!(
            from.key(s, key!(s)),
            crate::team::Outcome::Analysis
        ));
        let mut screen = StatsScreen::team(core, team, s).unwrap();
        assert_eq!(screen.filters().first(), Some(&Filter::Period));
        // past the season, the last 4: both
        screen.key(key!(right));
        assert_eq!(screen.period, AnalysisPeriod::Season);
        screen.key(key!(right));
        assert_eq!(screen.choice.kind(), Kind::LastMatches);
        assert_eq!(opponents(&screen), ["Arezzo", "Siena"]);
        assert_eq!(aces(&screen), 4);
        for _ in 0..3 {
            screen.key(key!('-'));
        }
        assert_eq!(screen.period, AnalysisPeriod::LastMatches { count: 1 });
        assert_eq!(opponents(&screen), ["Siena"]);
        // from and to, written: the first day done, the last one next
        screen.key(key!(right));
        assert_eq!(screen.choice.kind(), Kind::Between);
        screen.choice.forget_days();
        for d in "20261025".chars().chain("20261101".chars()) {
            let digit = KeyCombination::from(crokey::crossterm::event::KeyCode::Char(d));
            screen.key(digit);
        }
        assert_eq!(screen.choice.written().0, "2026-10-25");
        assert_eq!(screen.choice.written().1, "2026-11-01");
        assert_eq!(opponents(&screen), ["Siena"]);
        // ⌫ takes a digit back: the period stays the last whole one
        screen.key(key!(backspace));
        assert_eq!(screen.choice.written().1, "2026-11-0");
        assert_eq!(opponents(&screen), ["Siena"]);
        // picked on the calendar, the last day before the first: swapped
        let day = |d| NaiveDate::from_ymd_opt(2026, 10, d).unwrap();
        screen.update(Message::Period(period::Message::Editing(false)));
        screen.update(Message::Period(period::Message::Day(day(31))));
        screen.update(Message::Period(period::Message::Day(day(20))));
        assert_eq!(screen.choice.written(), ("2026-10-20", "2026-10-31"));
        assert_eq!(opponents(&screen), ["Arezzo", "Siena"]);
        assert_eq!(screen.played, [day(24), day(31)]);
        // the serves are in break: none with the inverted P1 asked
        screen.update(Message::InvertedP1(Some(true)));
        assert_eq!(aces(&screen), 0);
        screen.update(Message::InvertedP1(None));
        assert_eq!(aces(&screen), 4);
        // the trend: a point a match
        screen.update(Message::Page(1));
        let serve = screen
            .analysis
            .as_ref()
            .and_then(|a| {
                a.trend
                    .iter()
                    .find(|t| t.series == scout4all_core::trend::Series::Serve)
            })
            .map(|t| t.values.clone());
        assert_eq!(serve, Some(vec![Some(100.0), Some(0.0)]));
        assert!(matches!(screen.key(BACK_KEY), Outcome::Back));
        assert_eq!(screen.match_id(), None);
    }

    /// The trend of a match: the direct errors of the figure only, a red
    /// line each, always (no filter on them; the others in the bar over the
    /// chart); the points of each set in order under it.
    #[test]
    fn the_trend_has_the_errors_and_the_points() {
        let dir = tempfile::tempdir().unwrap();
        let core =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "it".into()).unwrap();
        let team = team_with_two_matches(&core);
        let siena = core
            .matches(team.clone())
            .unwrap()
            .into_iter()
            .find_map(|m| match m {
                scout4all_mobile::MatchListing::Match { id, opponent, .. }
                    if opponent == "Siena" =>
                {
                    Some(id)
                }
                _ => None,
            })
            .unwrap_or_default();
        // after our serve error, their ace: an error of the reception,
        // forced
        let scouting = core.scouting(team.clone(), siena.clone()).unwrap();
        scouting.choose_event(EventTypeEnum::P).unwrap();
        let receiver = scouting
            .player_choices()
            .into_iter()
            .next()
            .map(|p| p.id)
            .unwrap_or_default();
        scouting.choose_player(receiver).unwrap();
        scouting.choose_eval(EvalEnum::Error).unwrap();
        let mut screen = StatsScreen::new(core, team, siena).unwrap();
        screen.update(Message::Page(1));
        assert_eq!(screen.filters(), [Filter::Series, Filter::Mode]);
        // a few filters: over the chart, all of its width left to it
        assert!(screen.filters().len() <= FILTERS_ON_TOP);
        let series = |screen: &StatsScreen, series| {
            screen
                .live
                .as_ref()
                .and_then(|l| l.trend.iter().position(|t| t.series == series))
                .unwrap_or(usize::MAX)
        };
        let shown = |screen: &StatsScreen| screen.trend.errors.iter().map(|(_, n)| n).sum::<u32>();
        // the reception: the ace, not unforced
        let reception = series(&screen, scout4all_core::trend::Series::Reception);
        let serve = series(&screen, scout4all_core::trend::Series::Serve);
        screen.update(Message::Series(reception));
        assert_eq!(shown(&screen), 0, "the ace: an error, but forced");
        assert_eq!(screen.trend.error_bins().iter().sum::<u32>(), 0);
        // the serve error is direct
        screen.update(Message::Series(serve));
        assert_eq!(shown(&screen), 1);
        // the set hidden by its number: no line, no error, the axes as
        // they were; a number without a set does nothing
        let axes =
            |screen: &StatsScreen| (screen.trend.low, screen.trend.high, screen.trend.points);
        let before = axes(&screen);
        assert!(
            screen
                .hints(strings(LanguageEnum::It))
                .iter()
                .any(|(k, _)| k == "1")
        );
        screen.key(key!('1'));
        assert!(screen.trend.sets.is_empty());
        assert_eq!(shown(&screen), 0);
        assert_eq!(axes(&screen), before);
        assert!(screen.points.is_empty(), "nor its points under the chart");
        // hidden with another figure too
        screen.update(Message::Series(reception));
        assert!(screen.trend.sets.is_empty());
        screen.update(Message::Series(serve));
        screen.key(key!('2'));
        assert!(screen.trend.sets.is_empty());
        screen.update(Message::ToggleSet(1));
        assert_eq!(screen.trend.sets.len(), 1);
        assert_eq!(screen.points.len(), 1);
        assert_eq!(shown(&screen), 1);
        // the points of the set in order: ace, serve error, ace
        let points: Vec<(bool, u8)> = screen
            .live
            .as_ref()
            .and_then(|l| l.points.first())
            .map(|p| p.points.iter().map(|p| (p.us, p.score)).collect())
            .unwrap_or_default();
        assert_eq!(points, [(true, 1), (false, 1), (false, 2)]);
        // a rally a column, in the chart as in the rows of the points: the
        // serve error in the column of the second point, the line from the
        // first
        assert_eq!(screen.trend.errors, [(2.0, 1)]);
        assert_eq!(screen.trend.error_bins().get(1), Some(&1));
        let columns: Vec<f64> = screen
            .trend
            .sets
            .iter()
            .flat_map(|(_, runs)| runs.iter().flatten().map(|(x, _)| *x))
            .collect();
        assert_eq!(columns.first(), Some(&1.0));
        assert!(
            columns.iter().all(|x| x.fract() == 0.0 && *x <= 3.0),
            "{columns:?}"
        );
        assert_eq!(
            screen
                .live
                .as_ref()
                .map(|l| (l.team_name.as_str(), l.opponent.as_str())),
            Some(("Cortona", "Siena"))
        );
    }

    /// The photos of the players are read for the table of the players.
    #[test]
    fn the_photo_of_a_player_is_read_for_the_statistics() {
        let dir = tempfile::tempdir().unwrap();
        let core =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "it".into()).unwrap();
        let team = team_with_two_matches(&core);
        let m = match core.matches(team.clone()).unwrap().into_iter().next() {
            Some(scout4all_mobile::MatchListing::Match { id, .. }) => id,
            _ => unreachable!("a match"),
        };
        let open = || StatsScreen::new(core.clone(), team.clone(), m.clone()).unwrap();
        assert!(open().photos.is_empty());
        let first = core.team(team.clone()).unwrap().players[0].id.clone();
        core.set_person_photo(first.clone(), Some(crate::scouting::tests::PNG.to_vec()))
            .unwrap();
        assert_eq!(open().photos.keys().collect::<Vec<_>>(), vec![&first]);
    }

    /// The detail of a match has the filters on the situation too.
    #[test]
    fn the_detail_of_a_match_by_situation() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let core =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "it".into()).unwrap();
        let team = team_with_two_matches(&core);
        let first = match core
            .matches(team.clone())
            .unwrap()
            .into_iter()
            .find_map(|m| match m {
                scout4all_mobile::MatchListing::Match { id, opponent, .. }
                    if opponent == "Arezzo" =>
                {
                    Some(id)
                }
                _ => None,
            }) {
            Some(id) => id,
            None => unreachable!("the match of Arezzo"),
        };
        let mut screen = StatsScreen::new(core, team, first).unwrap();
        assert_eq!(
            screen.filters(),
            [Filter::Scope, Filter::Rotation, Filter::Phase]
        );
        // the summary narrowed to a phase: the other one is left empty,
        // and the detail keeps the choice
        screen.update(Message::Phase(Some(PhaseEnum::SideOut)));
        let live = screen.live.as_ref().unwrap();
        assert_eq!(live.filter.phase, Some(PhaseEnum::SideOut));
        assert!(live.break_points.is_none());
        // no serve in side out: the detail is of the reception
        assert_eq!(screen.event, EventTypeEnum::P);
        assert!(
            live.fundamentals
                .iter()
                .all(|f| f.event != EventTypeEnum::S)
        );
        screen.update(Message::Phase(None));
        assert!(screen.live.as_ref().unwrap().break_points.is_some());
        // the serve chosen comes back with it
        assert_eq!(screen.event, EventTypeEnum::S);
        screen.update(Message::Page(2));
        assert!(screen.filters().contains(&Filter::Reception));
        let total = |screen: &StatsScreen| {
            screen
                .detail
                .as_ref()
                .and_then(|d| d.fundamental.as_ref())
                .map_or(0, |f| f.total)
        };
        assert_eq!(total(&screen), 3);
        screen.update(Message::Scheme(Some(ReceptionSchemeEnum::Four)));
        assert_eq!(total(&screen), 0);
        screen.update(Message::Scheme(None));
        // the moment of the set: the three aces at 0–0, 1–0, 2–0
        assert!(screen.filters().contains(&Filter::Late));
        // the players as narrowed, but their own
        let players = |screen: &StatsScreen| -> u32 {
            screen
                .detail
                .as_ref()
                .and_then(|d| d.fundamental.as_ref())
                .map_or(0, |f| f.players.iter().map(|p| p.total).sum())
        };
        assert_eq!(players(&screen), 3);
        screen.update(Message::Late(Some(true)));
        assert_eq!(total(&screen), 0);
        assert_eq!(players(&screen), 0, "the players narrowed too");
        assert!(screen.clips_title(s).contains(s.from_20));
        screen.update(Message::Late(Some(false)));
        assert_eq!(total(&screen), 3);
        screen.update(Message::Late(None));
        screen.update(Message::Close(Some(false)));
        assert_eq!(total(&screen), 0);
        // by the arrows, on its row: close, then wide, then all
        screen.row = screen
            .filters()
            .iter()
            .position(|f| *f == Filter::Close)
            .unwrap_or_default();
        screen.key(key!(right));
        assert_eq!(screen.filter.close, None);
        screen.key(key!(right));
        assert_eq!(screen.filter.close, Some(true));
        assert_eq!(total(&screen), 3);
        // the column of the filters follows the row of the arrows
        assert_eq!(screen.take_scroll(), None);
        screen.key(key!(down));
        let last = (screen.filters().len() - 1) as f32;
        let (_, y) = screen
            .take_scroll()
            .unwrap_or_else(|| unreachable!("a scroll"));
        assert!((y - screen.row as f32 / last).abs() < f32::EPSILON);
        assert_eq!(screen.take_scroll(), None, "once");
    }

    /// The digs, only in the detail of the defense: all of them first, then
    /// the digs that aren't covers and the covers, by the arrows too.
    #[test]
    fn the_digs_only_in_the_detail_of_the_defense() {
        let dir = tempfile::tempdir().unwrap();
        let core =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "it".into()).unwrap();
        let team = team_with_two_matches(&core);
        let s = strings(LanguageEnum::It);
        let mut screen = StatsScreen::team(core, team, s).unwrap();
        screen.update(Message::Page(2));
        assert!(!screen.filters().contains(&Filter::Digs));
        screen.update(Message::Event(EventTypeEnum::D));
        assert!(screen.filters().contains(&Filter::Digs));
        assert_eq!(screen.filter.digs, None);
        screen.row = screen
            .filters()
            .iter()
            .position(|f| *f == Filter::Digs)
            .unwrap_or_default();
        screen.key(key!(right));
        assert_eq!(screen.filter.digs, Some(DigsEnum::Defense));
        screen.key(key!(right));
        assert_eq!(screen.filter.digs, Some(DigsEnum::Cover));
        screen.key(key!(right));
        assert_eq!(screen.filter.digs, None);
        screen.update(Message::Digs(Some(DigsEnum::Cover)));
        assert_eq!(screen.filter.digs, Some(DigsEnum::Cover));
        assert!(screen.clips_title(s).starts_with("Difesa · Copertura"));
        screen.update(Message::Event(EventTypeEnum::A));
        assert!(!screen.filters().contains(&Filter::Digs));
    }

    /// The players, the rotations and the roles: more than one at a time,
    /// each click on or off, all of them with none; the arrows one at a
    /// time, from all. Here only the setter serves.
    #[test]
    fn more_players_and_rotations_at_a_time() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let core =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "it".into()).unwrap();
        let team = team_with_two_matches(&core);
        let ids: Vec<String> = core
            .team(team.clone())
            .unwrap()
            .players
            .into_iter()
            .map(|p| p.id)
            .collect();
        let mut screen = StatsScreen::team(core, team, s).unwrap();
        screen.update(Message::Page(2));
        let total = |screen: &StatsScreen| {
            screen
                .detail
                .as_ref()
                .and_then(|d| d.fundamental.as_ref())
                .map_or(0, |f| f.total)
        };
        let named = |screen: &StatsScreen| -> Vec<String> {
            screen
                .detail
                .iter()
                .flat_map(|d| d.players.iter().map(|p| p.id.clone()))
                .collect()
        };
        let all = total(&screen);
        assert!(all > 0);
        let server = named(&screen);
        assert_eq!(server.len(), 1);
        let other = ids
            .iter()
            .find(|id| **id != server[0])
            .cloned()
            .unwrap_or_default();
        screen.update(Message::Players(toggled(&screen.filter.players, &other)));
        assert_eq!(total(&screen), 0, "no serve of the other");
        screen.update(Message::Players(toggled(
            &screen.filter.players,
            &server[0],
        )));
        assert_eq!(
            screen.filter.players,
            vec![other.clone(), server[0].clone()]
        );
        assert_eq!(total(&screen), all, "the serves of both");
        assert_eq!(named(&screen).len(), 2, "both chosen, to take them off");
        let title = screen.clips_title(s);
        assert!(title.contains(", "), "both players named: {title}");
        screen.update(Message::Players(toggled(
            &screen.filter.players,
            &server[0],
        )));
        assert_eq!(total(&screen), 0);
        screen.update(Message::Players(vec![]));
        assert_eq!(total(&screen), all);
        // rotations: two of them, the sum of each
        let in_rotations = |screen: &mut StatsScreen, rotations: Vec<u8>| {
            screen.update(Message::Rotations(rotations));
            total(screen)
        };
        let each: Vec<u32> = (0..6).map(|r| in_rotations(&mut screen, vec![r])).collect();
        assert_eq!(each.iter().sum::<u32>(), all);
        assert_eq!(in_rotations(&mut screen, vec![0, 1]), each[0] + each[1]);
        // the arrows: from two chosen to all, then the first one alone
        screen.row = screen
            .filters()
            .iter()
            .position(|f| *f == Filter::Rotation)
            .unwrap_or_default();
        screen.key(key!(right));
        assert_eq!(screen.filter.rotations, Vec::<u8>::new());
        screen.key(key!(right));
        assert_eq!(screen.filter.rotations, vec![0]);
    }

    /// The DataVolley fixture of three sets imported on both sides, the
    /// libero 7 receiving (DataVolley tells the libero's touches with them
    /// out of the lineup), into a new team: the team.
    fn team_with_a_libero_receiving(core: &Scout4All) -> String {
        use scout4all_mobile::{DvwChoice, DvwOpponent, DvwSide};
        let text = String::from_utf8_lossy(include_bytes!(
            "../../core/src/tests/fixtures/three_sets.dvw"
        ))
        .replacen("*05RM+;", "*07RM+;", 1);
        assert!(text.contains("*07RM+;"));
        core.import_dvw(
            text.into_bytes(),
            DvwChoice {
                opponent: DvwOpponent::NewTeam,
                side: DvwSide::Home,
                day: "2015-01-25".into(),
                max_substitutions: 6,
                team_id: None,
                classification: core.classifications().first().map(|c| c.value),
                gender: core.genders().first().map(|g| g.value),
                country: core.countries("Ital".into()).first().map(|c| c.value),
            },
        )
        .unwrap()
        .team_id
    }

    /// The numbers of the players the arrows go round on the row of the
    /// filter of the players, from all of them back to all of them.
    fn players_by_arrows(screen: &mut StatsScreen) -> Vec<u8> {
        screen.update(Message::Players(vec![]));
        screen.row = screen
            .filters()
            .iter()
            .position(|f| *f == Filter::Player)
            .unwrap();
        let mut numbers = vec![];
        loop {
            screen.key(key!(right));
            let chosen = screen.filter.players.clone();
            let [id] = chosen.as_slice() else {
                assert!(chosen.is_empty(), "{chosen:?}");
                return numbers;
            };
            let number = screen
                .choosable_players()
                .iter()
                .find(|p| p.id == *id)
                .map(|p| p.number)
                .unwrap();
            numbers.push(number);
        }
    }

    /// The filter of the players of a team lists the libero, who never
    /// serves, on the summary and the trend (the arrows and the pills go
    /// round `choosable_players`); the
    /// detail the players of its fundamental only; no hidden dependence
    /// on the fundamental of the detail (TODO/000).
    #[test]
    fn the_libero_in_the_filter_of_the_players_of_a_team() {
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let core =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "it".into()).unwrap();
        let team = team_with_a_libero_receiving(&core);
        let mut screen = StatsScreen::team(core, team, s).unwrap();
        screen.update(Message::Period(period::Message::Kind(Kind::LastMatches)));
        let summary = players_by_arrows(&mut screen);
        assert!(summary.contains(&7), "{summary:?}");
        assert!(summary.windows(2).all(|w| w[0] <= w[1]), "{summary:?}");
        screen.update(Message::Page(1));
        assert_eq!(players_by_arrows(&mut screen), summary);
        // the detail: the serve, no libero; the reception, the libero
        screen.update(Message::Page(2));
        let serve = players_by_arrows(&mut screen);
        assert!(!serve.is_empty() && !serve.contains(&7), "{serve:?}");
        screen.update(Message::Event(EventTypeEnum::P));
        assert_eq!(players_by_arrows(&mut screen), [7]);
        // the other pages the same, whatever the fundamental of the detail
        screen.update(Message::Page(0));
        assert_eq!(players_by_arrows(&mut screen), summary);
        // the libero chosen: their reception only
        let libero = screen
            .choosable_players()
            .iter()
            .find(|p| p.number == 7)
            .map(|p| p.id.clone())
            .unwrap();
        screen.update(Message::Players(vec![libero]));
        let totals: Vec<(EventTypeEnum, u32)> = screen
            .live
            .iter()
            .flat_map(|l| l.fundamentals.iter().map(|f| (f.event, f.total)))
            .collect();
        use EventTypeEnum::{A, B, D, P, S};
        assert_eq!(totals, [(P, 1), (A, 0), (S, 0), (B, 0), (D, 0)]);
        assert_eq!(aces(&screen), 0);
    }

    /// With a player chosen the trend of the team has no side out nor
    /// break point, of the team: the series asked stays one there is.
    #[test]
    fn the_series_of_the_team_are_not_of_a_player() {
        use scout4all_core::trend::Series;
        let s = strings(LanguageEnum::It);
        let dir = tempfile::tempdir().unwrap();
        let core =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "it".into()).unwrap();
        let team = team_with_two_matches(&core);
        let mut screen = StatsScreen::team(core, team, s).unwrap();
        screen.update(Message::Period(period::Message::Kind(Kind::LastMatches)));
        screen.update(Message::Page(1));
        let shown = |screen: &StatsScreen| {
            screen
                .analysis
                .as_ref()
                .and_then(|a| a.trend.get(screen.series))
                .map(|t| t.series)
        };
        screen.update(Message::Series(Series::ALL.len() - 1));
        assert_eq!(shown(&screen), Some(Series::BreakPoint));
        assert!(screen.live.as_ref().is_some_and(|l| l.team_figures));
        let player = screen.choosable_players()[0].id.clone();
        screen.update(Message::Players(vec![player]));
        assert_eq!(shown(&screen), Some(Series::Serve));
        assert!(screen.live.as_ref().is_some_and(|l| !l.team_figures));
        screen.update(Message::Players(vec![]));
        assert!(screen.live.as_ref().is_some_and(|l| l.team_figures));
    }

    /// The opponent and the team side by side: no filter of the players
    /// (theirs aren't ours), the ones chosen taken off: the same figures
    /// as with none chosen (TODO/000).
    #[test]
    fn side_by_side_no_filter_of_the_players() {
        let s = strings(LanguageEnum::En);
        let dir = tempfile::tempdir().unwrap();
        let core =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "en".into()).unwrap();
        let team = team_with_a_libero_receiving(&core);
        let mut screen = StatsScreen::team(core, team, s).unwrap();
        screen.update(Message::Period(period::Message::Kind(Kind::LastMatches)));
        let opponent = screen.opponents.first().map(|o| o.id);
        screen.update(Message::Opponent(opponent));
        assert!(screen.filters().contains(&Filter::Player));
        screen.update(Message::Versus);
        assert!(!screen.filters().contains(&Filter::Player));
        let (live, versus) = (screen.live.clone(), screen.versus.clone());
        assert!(versus.as_ref().is_some_and(|v| v.aces > 0));
        // one of theirs chosen, then side by side again
        screen.update(Message::Opponent(opponent));
        let theirs = screen
            .choosable_players()
            .first()
            .map(|p| p.id.clone())
            .unwrap();
        screen.update(Message::Players(vec![theirs]));
        assert_ne!(screen.live, live);
        screen.update(Message::Versus);
        assert!(screen.filter.players.is_empty());
        assert_eq!((screen.live.clone(), screen.versus.clone()), (live, versus));
        // the trend: the filter again
        screen.update(Message::Page(1));
        assert!(screen.filters().contains(&Filter::Player));
    }

    /// A match scouted on both sides (imported, B a new team): the team
    /// is the first row, ← → show B's statistics (its players, A's aces as
    /// aces against) and the title starts from B; no video of B.
    #[test]
    fn the_statistics_of_either_team_of_a_match_on_both_sides() {
        use scout4all_mobile::{DvwChoice, DvwOpponent, DvwSide};
        let dir = tempfile::tempdir().unwrap();
        let core =
            Scout4All::for_tests(dir.path().to_string_lossy().into_owned(), "it".into()).unwrap();
        let import = |opponent| {
            let choice = DvwChoice {
                opponent,
                side: DvwSide::Home,
                day: "2015-01-25".into(),
                max_substitutions: 6,
                team_id: None,
                classification: core.classifications().first().map(|c| c.value),
                gender: core.genders().first().map(|g| g.value),
                country: core.countries("Ital".into()).first().map(|c| c.value),
            };
            let bytes = include_bytes!("../../core/src/tests/fixtures/three_sets.dvw").to_vec();
            core.import_dvw(bytes, choice).unwrap()
        };
        let one = import(DvwOpponent::Name);
        let screen = StatsScreen::new(core.clone(), one.team_id, one.match_id).unwrap();
        assert_eq!(
            screen.filters(),
            [Filter::Scope, Filter::Rotation, Filter::Phase]
        );

        let both = import(DvwOpponent::NewTeam);
        let mut screen =
            StatsScreen::new(core.clone(), both.team_id.clone(), both.match_id.clone()).unwrap();
        assert_eq!(
            screen.filters(),
            [Filter::Side, Filter::Scope, Filter::Rotation, Filter::Phase]
        );
        assert_eq!(screen.title(), "Home – Visiting");
        let aces = |screen: &StatsScreen| screen.live.as_ref().map(|l| (l.aces, l.aces_against));
        let (a_aces, a_against) = aces(&screen).unwrap_or_default();
        // the two sides side by side first, B's figures the mirror of A's
        assert!(screen.compare);
        assert_eq!(
            screen.versus.as_ref().map(|v| (v.aces, v.aces_against)),
            Some((a_against, a_aces))
        );
        // ← from the first row goes round to B, → on to the comparison
        screen.key(key!(left));
        assert_eq!((screen.compare, screen.side), (false, MatchSide::B));
        screen.key(key!(right));
        assert!(screen.compare && screen.versus.is_some());
        // the detail compares the two sides too: the same fundamental, B's
        // figures from B's events
        screen.update(Message::Page(2));
        assert!(screen.compare && screen.side == MatchSide::A);
        let total = |d: &Option<DetailStats>| {
            d.as_ref()
                .and_then(|d| d.fundamental.as_ref())
                .map(|f| f.total)
        };
        assert!(total(&screen.detail).is_some_and(|n| n > 0));
        assert!(total(&screen.versus_detail).is_some_and(|n| n > 0));
        assert_ne!(screen.versus_detail, screen.detail);
        // and a side alone drops it
        screen.update(Message::Side(Some(MatchSide::B)));
        assert!(screen.versus_detail.is_none() && screen.versus.is_none());
        screen.update(Message::Side(Some(MatchSide::A)));
        assert_eq!((screen.compare, screen.side), (false, MatchSide::A));
        assert_eq!(screen.filters().first(), Some(&Filter::Side));
        // the trend: the bar over the page as in a match of one side, the
        // two teams on the one chart for "compare", B's own trend and names
        screen.update(Message::Page(1));
        assert!(screen.filters_on_top());
        assert_eq!(
            screen.filters(),
            [Filter::Side, Filter::Series, Filter::Mode]
        );
        assert!(screen.trend.versus.is_none());
        screen.update(Message::Side(None));
        assert!(screen.compare && screen.trend.versus.is_some());
        let name_a = screen.live.as_ref().map(|l| l.team_name.clone());
        screen.key(key!(left));
        assert_eq!((screen.compare, screen.side), (false, MatchSide::B));
        assert_ne!(screen.live.as_ref().map(|l| l.team_name.clone()), name_a);
        assert!(screen.trend.versus.is_none());
        screen.key(key!(right));
        assert!(screen.compare && screen.trend.versus.is_some());
        screen.key(key!(right));
        assert_eq!((screen.compare, screen.side), (false, MatchSide::A));
        screen.key(key!(left));
        screen.update(Message::Page(2));
        screen.update(Message::Side(Some(MatchSide::A)));
        screen.update(Message::Event(EventTypeEnum::S));
        let players = |screen: &StatsScreen| -> Vec<String> {
            screen
                .detail
                .iter()
                .flat_map(|d| d.players.iter().map(|p| p.id.clone()))
                .collect()
        };
        let of_a = players(&screen);
        screen.update(Message::Players(of_a.clone()));
        assert_eq!(screen.row, 0);
        screen.key(key!(right));
        assert_eq!(screen.side, MatchSide::B);
        assert_eq!(screen.title(), "Visiting – Home");
        assert_eq!(aces(&screen), Some((a_against, a_aces)));
        assert!(screen.filter.players.is_empty(), "A's players left");
        let of_b = players(&screen);
        assert!(!of_b.is_empty() && of_b.iter().all(|p| !of_a.contains(p)));
        // the actions of B too, to watch
        assert!(screen.clips.is_some_and(|n| n > 0), "{:?}", screen.clips);
        screen.key(key!(left));
        assert_eq!(
            (screen.side, screen.title().as_str()),
            (MatchSide::A, "Home – Visiting")
        );

        // from the page of B: Statistics opens B's side, back to B
        let b = core
            .teams()
            .unwrap()
            .into_iter()
            .find_map(|t| match t {
                scout4all_mobile::TeamListing::Team { id, name, .. } if name == "Visiting" => {
                    Some(id)
                }
                _ => None,
            })
            .unwrap_or_default();
        let s = crate::strings::strings(scout4all_core::shapes::enums::LanguageEnum::It);
        let mut page =
            crate::game::MatchScreen::new(core.clone(), b.clone(), both.match_id.clone()).unwrap();
        assert!(matches!(
            page.key(s, key!(s)),
            crate::game::Outcome::StatsOfB(a) if a == both.team_id
        ));
        assert!(matches!(
            page.update(s, crate::game::Message::Stats),
            crate::game::Outcome::StatsOfB(a) if a == both.team_id
        ));
        let screen = StatsScreen::new(core.clone(), both.team_id, both.match_id)
            .unwrap()
            .of_b(b.clone());
        assert_eq!(
            (screen.side, screen.title().as_str(), screen.of_b.as_deref()),
            (MatchSide::B, "Visiting – Home", Some(b.as_str()))
        );
        assert_eq!(aces(&screen), Some((a_against, a_aces)));
    }
}
