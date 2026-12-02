//! The rows of the database as the types of today and back: `TeamEntry`,
//! `MatchEntry`, `SetEntry` stay what the replay, the statistics and the
//! interfaces use (TODO/001, step 6), from A's side.
//!
//! - A team is its row, its memberships and their persons: a player
//!   removed from the team, or a person deleted, is a removed player; the
//!   players are in the order of the places of their memberships. A player
//!   removed from the team shows only what the matches show (name, number,
//!   role), as `player_form::removed`: the person keeps the rest.
//! - A match from the files gets its id, its team B and where it came
//!   from (`LegacyId`); its roster copies number and role from the team
//!   (D9), the whole active team when the match has none (up to v0.10.1).
//!   Read back, the team of the match has the numbers and roles of its
//!   roster, and plays at home only when A does (a neutral court isn't).
//! - The events of a set are A's, in their order, the undone ones left
//!   out.
//! - The video refers to an event by its id; the profile of today by the
//!   set and the index among the events of the set (`EventRef`), as
//!   `SetEntry` has them. An event the profile refers to that isn't one
//!   of those (a typo, one undone since) isn't written; read back, a
//!   reference to an event no longer among them (undone, of a removed set,
//!   of B) is left out: the anchor keeps its time, the correction goes.

use crate::{
    domain::{
        Event, Home, LegacyId, Match, MatchSet, MatchVideo, MatchVideoFile, Membership, Person,
        RosterEntry, ScoutingMode, SetLineup, Side, Team, TeamRef, VideoAnchor, VideoCorrection,
        rules::translate_rows,
    },
    errors::{AppError, IOError, MatchError},
    player_form::removed,
    rally::{Incoherence, Touches, project, replay},
    shapes::{
        enums::{ScoutingRulesEnum, TeamSideEnum},
        r#match::MatchEntry,
        player::PlayerEntry,
        set::SetEntry,
        snapshot::{EventEntry, Snapshot},
        team::TeamEntry,
    },
    video::{Anchor, Correction, EventRef, VIDEO_PROFILE_VERSION, VideoFile, VideoProfile},
};
use std::{collections::BTreeMap, num::NonZeroI64};
use uuid::Uuid;

fn not_consistent(message: String) -> AppError {
    AppError::IO(IOError::Msg(message))
}

/// A team with its members.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamRows {
    pub row: Team,
    pub persons: Vec<Person>,
    pub members: Vec<Membership>,
}

impl TeamRows {
    pub fn of(team: &TeamEntry) -> Result<Self, AppError> {
        let members = team
            .players
            .iter()
            .enumerate()
            .map(|(i, p)| {
                u16::try_from(i)
                    .map(|position| Membership {
                        team_id: team.id,
                        person_id: p.id,
                        position,
                        number: p.number,
                        role: p.role,
                        deleted: p.deleted,
                    })
                    .map_err(|_| not_consistent(format!("player {i} of team {}", team.id)))
            })
            .collect::<Result<_, _>>()?;
        Ok(TeamRows {
            row: Team {
                id: team.id,
                name: team.name.clone(),
                year: team.year,
                classification: team.classification,
                gender: team.gender,
                country: team.country,
                deleted: false,
            },
            persons: team
                .players
                .iter()
                .map(|p| Person {
                    id: p.id,
                    name: p.name.clone(),
                    birth_date: p.birth_date,
                    height_cm: p.height_cm,
                    notes: p.notes.clone(),
                    nationality: p.nationality,
                    dominant_hand: p.dominant_hand,
                    federation_id: p.federation_id.clone(),
                    email: p.email.clone(),
                    phone: p.phone.clone(),
                    birth_place: p.birth_place.clone(),
                    deleted: false,
                })
                .collect(),
            members,
        })
    }

    pub fn entry(&self) -> Result<TeamEntry, AppError> {
        let mut members: Vec<&Membership> = self.members.iter().collect();
        members.sort_by_key(|m| m.position);
        let players = members
            .into_iter()
            .map(|m| self.player(m))
            .collect::<Result<_, _>>()?;
        Ok(TeamEntry {
            name: self.row.name.clone(),
            year: self.row.year,
            players,
            id: self.row.id,
            classification: self.row.classification,
            gender: self.row.gender,
            country: self.row.country,
        })
    }

    fn player(&self, member: &Membership) -> Result<PlayerEntry, AppError> {
        let person = self.persons.iter().find(|p| p.id == member.person_id);
        match (member.team_id == self.row.id, person) {
            (true, Some(person)) => Ok(PlayerEntry {
                id: person.id,
                name: person.name.clone(),
                role: member.role,
                number: member.number,
                deleted: member.deleted || person.deleted,
                birth_date: person.birth_date,
                height_cm: person.height_cm,
                notes: person.notes.clone(),
                nationality: person.nationality,
                dominant_hand: person.dominant_hand,
                federation_id: person.federation_id.clone(),
                email: person.email.clone(),
                phone: person.phone.clone(),
                birth_place: person.birth_place.clone(),
            })
            .map(|player| match member.deleted {
                // the person keeps them, for the other teams
                true => removed(&player),
                false => player,
            }),
            (false, _) => Err(not_consistent(format!(
                "member {} of team {}, not of team {}",
                member.person_id, member.team_id, self.row.id
            ))),
            (true, None) => Err(not_consistent(format!(
                "member {} of team {} without the person",
                member.person_id, self.row.id
            ))),
        }
    }
}

/// A match with the rosters of its teams and its sets.
#[derive(Debug, Clone, PartialEq)]
pub struct MatchRows {
    pub row: Match,
    pub roster: Vec<RosterEntry>,
    pub sets: Vec<SetRows>,
}

impl MatchRows {
    /// The match of the files, as match `id` against `team_b`, scouted on
    /// A's side; `legacy` where it was.
    pub fn of(
        entry: &MatchEntry,
        id: Uuid,
        team_b: TeamRef,
        legacy: Option<LegacyId>,
    ) -> Result<Self, AppError> {
        let team = &entry.team;
        let roster: Vec<Uuid> = match entry.roster.as_slice() {
            [] => team.active_players().iter().map(|p| p.id).collect(),
            ids => ids.to_vec(),
        };
        let roster = roster
            .iter()
            .map(|person_id| {
                team.find_player(*person_id)
                    .map(|p| RosterEntry {
                        match_id: id,
                        team_id: team.id,
                        person_id: p.id,
                        number: p.number,
                        role: p.role,
                    })
                    .ok_or_else(|| {
                        not_consistent(format!(
                            "player {person_id} of the roster of match {} not in team {}",
                            entry.id, team.id
                        ))
                    })
            })
            .collect::<Result<_, _>>()?;
        let sets = entry
            .sets
            .iter()
            .map(|s| SetRows::of(s, id))
            .collect::<Result<_, _>>()?;
        Ok(MatchRows {
            row: Match {
                id,
                team_a: team.id,
                team_b,
                home: Home::from_a(entry.home),
                scouting: ScoutingMode::A,
                start: entry.date,
                duration_min: None,
                friendly: false,
                competition_id: None,
                stage: None,
                round: None,
                max_substitutions: entry.max_substitutions,
                notes: entry.notes.clone(),
                source: entry.source,
                video_clock: entry.video_clock,
                legacy,
                venue_id: None,
                deleted: false,
            },
            roster,
            sets,
        })
    }

    /// The match from A's side: `team_a` its team A, `team_b` its team B
    /// when it's a team (for its name).
    pub fn entry(&self, team_a: &TeamEntry, team_b: Option<&Team>) -> Result<MatchEntry, AppError> {
        let opponent = match (&self.row.team_b, team_b) {
            (TeamRef::Name(name), _) => Ok(name.clone()),
            (TeamRef::Team(id), Some(b)) if b.id == *id => Ok(b.name.clone()),
            (TeamRef::Team(id), _) => Err(not_consistent(format!(
                "match {}: team B {id} not given",
                self.row.id
            ))),
        }?;
        let sets = self
            .played()
            .into_iter()
            .map(SetRows::entry)
            .collect::<Result<_, _>>()?;
        self.entry_of(
            self.row.team_a,
            team_a,
            opponent,
            self.row.home.is_a(),
            sets,
        )
    }

    /// The match from B's side, scouted on both sides: `team_a` its team A
    /// (the opponent), `team_b` its team B with the numbers and roles of
    /// the roster, its sets as B sees them (`SetRows::entry_of_b`). `None`
    /// scouting only A.
    pub fn entry_of_b(
        &self,
        team_a: &TeamEntry,
        team_b: &TeamEntry,
    ) -> Result<Option<MatchEntry>, AppError> {
        match (self.row.scouting, &self.row.team_b) {
            (ScoutingMode::A, _) => Ok(None),
            (ScoutingMode::Both, TeamRef::Team(id))
                if *id == team_b.id && team_a.id == self.row.team_a =>
            {
                let sets = self
                    .played()
                    .into_iter()
                    .map(|s| {
                        s.entry_of_b().ok_or_else(|| {
                            not_consistent(format!(
                                "set {} of match {} without the lineup of B",
                                s.row.number, self.row.id
                            ))
                        })
                    })
                    .collect::<Result<_, _>>()?;
                self.entry_of(*id, team_b, team_a.name.clone(), self.row.home.is_b(), sets)
                    .map(Some)
            }
            (ScoutingMode::Both, _) => Err(not_consistent(format!(
                "match {}: teams {} and {} given, not its teams",
                self.row.id, team_a.id, team_b.id
            ))),
        }
    }

    /// The sets played, with, for each event of B's stream, the event of
    /// A's it comes from (`SetRows::origins_in_a`). Nothing scouting only A.
    pub fn origins_of_b(&self) -> Vec<(u8, Vec<Option<usize>>)> {
        match self.row.scouting {
            ScoutingMode::A => vec![],
            ScoutingMode::Both => self
                .played()
                .into_iter()
                .map(|s| (s.row.number, s.origins_in_a()))
                .collect(),
        }
    }

    /// The sets not removed, in order.
    fn played(&self) -> Vec<&SetRows> {
        let mut sets: Vec<&SetRows> = self.sets.iter().filter(|s| !s.row.deleted).collect();
        sets.sort_by_key(|s| s.row.number);
        sets
    }

    /// The match as the team `team_id` (`team`) sees it, with its sets.
    fn entry_of(
        &self,
        team_id: Uuid,
        team: &TeamEntry,
        opponent: String,
        home: bool,
        sets: Vec<SetEntry>,
    ) -> Result<MatchEntry, AppError> {
        let team = self.team_of(team_id, team)?;
        let roster = team
            .players
            .iter()
            .map(|p| p.id)
            .filter(|id| self.in_roster_of(team_id, *id).is_some())
            .collect::<Vec<_>>();
        Ok(MatchEntry {
            opponent,
            date: self.row.start,
            id: self.row.id.to_string(),
            team: team.with_roster(&roster),
            home,
            max_substitutions: self.row.max_substitutions,
            notes: self.row.notes.clone(),
            roster,
            sets,
            source: self.row.source,
            video_clock: self.row.video_clock,
        })
    }

    fn in_roster_of(&self, team_id: Uuid, person_id: Uuid) -> Option<&RosterEntry> {
        self.roster
            .iter()
            .find(|r| r.team_id == team_id && r.person_id == person_id)
    }

    /// The team `team_id` with the numbers and roles of the roster of the
    /// match.
    fn team_of(&self, team_id: Uuid, team: &TeamEntry) -> Result<TeamEntry, AppError> {
        let missing = self
            .roster
            .iter()
            .filter(|r| r.team_id == team_id)
            .find(|r| team.find_player(r.person_id).is_none());
        match (team.id == team_id, missing) {
            (false, _) => Err(not_consistent(format!(
                "match {}: team {team_id} expected, not {}",
                self.row.id, team.id
            ))),
            (true, Some(r)) => Err(not_consistent(format!(
                "match {}: player {} of the roster not in team {}",
                self.row.id, r.person_id, team.id
            ))),
            (true, None) => Ok(TeamEntry {
                players: team
                    .players
                    .iter()
                    .map(|p| match self.in_roster_of(team_id, p.id) {
                        Some(r) => PlayerEntry {
                            number: r.number,
                            role: r.role,
                            ..p.clone()
                        },
                        None => p.clone(),
                    })
                    .collect(),
                ..team.clone()
            }),
        }
    }
}

/// A set with the lineups of its sides and its events.
#[derive(Debug, Clone, PartialEq)]
pub struct SetRows {
    pub row: MatchSet,
    pub lineups: Vec<SetLineup>,
    pub events: Vec<Event>,
}

impl SetRows {
    /// A set of match `match_id` from A's side: its lineup is A's, its
    /// events too, each with an id of its own.
    pub fn of(set: &SetEntry, match_id: Uuid) -> Result<Self, AppError> {
        let events = set
            .events
            .iter()
            .enumerate()
            .map(|(i, e)| {
                u32::try_from(i)
                    .map(|seq| Event {
                        id: Uuid::new_v4(),
                        match_id,
                        set_number: set.set_number,
                        seq,
                        side: Side::A,
                        entry: e.clone(),
                        deleted: false,
                    })
                    .map_err(|_| not_consistent(format!("event {i} of set {}", set.set_number)))
            })
            .collect::<Result<_, _>>()?;
        Ok(SetRows {
            row: MatchSet {
                match_id,
                number: set.set_number,
                serving: Side::from_a(set.serving_team),
                lineup_rules: set.lineup_rules,
                // a set in memory follows the current rules
                scouting_rules: Some(ScoutingRulesEnum::CURRENT),
                deleted: false,
            },
            lineups: vec![SetLineup {
                match_id,
                set_number: set.set_number,
                side: Side::A,
                positions: set.initial_positions,
                libero: set.libero,
                fallback_libero: set.fallback_libero,
                setter: set.setter,
            }],
            events,
        })
    }

    /// A set of match `match_id` scouted on both sides: the starts of A
    /// and B (lineup, serving team as each sees it, their events aside),
    /// the touches of the two in order, each with an id of its own.
    pub fn of_both(
        a: &SetEntry,
        b: &SetEntry,
        touches: &[(Side, EventEntry)],
        match_id: Uuid,
    ) -> Result<Self, AppError> {
        let of_a = SetRows::of(
            &SetEntry {
                events: vec![],
                ..a.clone()
            },
            match_id,
        )?;
        let lineup_b = SetLineup {
            side: Side::B,
            positions: b.initial_positions,
            libero: b.libero,
            fallback_libero: b.fallback_libero,
            setter: b.setter,
            ..of_a.lineups.first().cloned().ok_or_else(|| {
                not_consistent(format!("set {} without the lineup of A", a.set_number))
            })?
        };
        let events = touches
            .iter()
            .enumerate()
            .map(|(i, (side, e))| {
                u32::try_from(i)
                    .map(|seq| Event {
                        id: Uuid::new_v4(),
                        match_id,
                        set_number: a.set_number,
                        seq,
                        side: *side,
                        entry: e.clone(),
                        deleted: false,
                    })
                    .map_err(|_| not_consistent(format!("touch {i} of set {}", a.set_number)))
            })
            .collect::<Result<_, _>>()?;
        Ok(SetRows {
            lineups: [of_a.lineups, vec![lineup_b]].concat(),
            events,
            ..of_a
        })
    }

    /// The set from A's side.
    pub fn entry(&self) -> Result<SetEntry, AppError> {
        let lineup = self
            .lineups
            .iter()
            .find(|l| l.side == Side::A)
            .ok_or_else(|| {
                not_consistent(format!(
                    "set {} of match {} without the lineup of A",
                    self.row.number, self.row.match_id
                ))
            })?;
        Ok(SetEntry {
            set_number: self.row.number,
            serving_team: self.row.serving.to_a(),
            initial_positions: lineup.positions,
            libero: lineup.libero,
            fallback_libero: lineup.fallback_libero,
            setter: lineup.setter,
            lineup_rules: self.row.lineup_rules,
            events: self.stream_of_a().into_iter().map(|(_, e)| e).collect(),
        })
    }

    /// The set from B's side, scouted on both sides: B's lineup and the
    /// touches projected on B's side. `None` without B's lineup.
    pub fn entry_of_b(&self) -> Option<SetEntry> {
        self.start(Side::B).map(|start| SetEntry {
            events: project(&self.touches()).entries(Side::B),
            ..start
        })
    }

    /// For each event of B's stream (`entry_of_b`), the index of the event
    /// of A's stream coming from the same touch, if A's has one: the
    /// touch of A an event of B is born from, for what is saved by the
    /// events of A (the corrections of the video).
    pub fn origins_in_a(&self) -> Vec<Option<usize>> {
        let streams = project(&self.touches());
        streams
            .b
            .iter()
            .map(|b| streams.a.iter().position(|a| a.source == b.source))
            .collect()
    }

    /// The ids of the touches B's stream (`entry_of_b`) comes from, one
    /// per event: what the corrections of the video are kept by. Nothing
    /// without B's lineup.
    pub fn ids_of_b(&self) -> Vec<Uuid> {
        match self.on_both_sides() {
            false => vec![],
            true => {
                let entries = self.entries();
                let touches: Vec<(Side, EventEntry)> = entries
                    .iter()
                    .map(|(row, entry)| (row.side, entry.clone()))
                    .collect();
                project(&touches)
                    .b
                    .into_iter()
                    .filter_map(|p| entries.get(p.source).map(|(row, _)| row.id))
                    .collect()
            }
        }
    }

    /// Whether the set is scouted on both sides: B has its lineup.
    pub fn on_both_sides(&self) -> bool {
        self.lineups.iter().any(|l| l.side == Side::B)
    }

    /// The stream of A, each event with the row it comes from: the events
    /// of A, or, scouted on both sides, the touches projected on A's side
    /// (what B's touches tell A from B's rows).
    pub fn stream_of_a(&self) -> Vec<(&Event, EventEntry)> {
        let entries = self.entries();
        match self.on_both_sides() {
            true => {
                let touches: Vec<(Side, EventEntry)> = entries
                    .iter()
                    .map(|(row, entry)| (row.side, entry.clone()))
                    .collect();
                project(&touches)
                    .a
                    .into_iter()
                    .filter_map(|p| entries.get(p.source).map(|(row, _)| (*row, p.entry)))
                    .collect()
            }
            false => entries
                .into_iter()
                .filter(|(row, _)| row.side == Side::A)
                .collect(),
        }
    }

    /// The events of A not undone, in their order.
    pub fn events_of_a(&self) -> Vec<&Event> {
        self.rows()
            .into_iter()
            .filter(|e| e.side == Side::A)
            .collect()
    }

    /// The touches of both sides not undone, in their order: the sequence
    /// `rally::project` reads.
    pub fn touches(&self) -> Vec<(Side, EventEntry)> {
        self.entries()
            .into_iter()
            .map(|(row, entry)| (row.side, entry))
            .collect()
    }

    /// The rows not undone, in their order, each with its event as the
    /// current scouting rules tell it (`rules::translate`): the rows keep
    /// the rules they were saved with.
    pub fn entries(&self) -> Vec<(&Event, EventEntry)> {
        self.translated()
            .into_iter()
            .filter_map(|(row, entry)| entry.map(|entry| (row, entry)))
            .collect()
    }

    /// Every row not undone, in their order, with its event as the current
    /// scouting rules tell it, `None` when they leave it out
    /// (`rules::translate_rows`).
    pub fn translated(&self) -> Vec<(&Event, Option<EventEntry>)> {
        let rows = self.rows();
        let touches: Vec<(Side, EventEntry)> =
            rows.iter().map(|e| (e.side, e.entry.clone())).collect();
        rows.into_iter()
            .zip(translate_rows(self.row.scouting_rules, &touches))
            .map(|(row, told)| (row, told.map(|(_, entry)| entry)))
            .collect()
    }

    // the rows not undone, in their order
    fn rows(&self) -> Vec<&Event> {
        let mut events: Vec<&Event> = self.events.iter().filter(|e| !e.deleted).collect();
        events.sort_by_key(|e| e.seq);
        events
    }

    /// The start of the set as the side sees it, without its events: its
    /// lineup, the serving team from its point of view. `None` without the
    /// lineup of the side (B, scouting only A).
    pub fn start(&self, side: Side) -> Option<SetEntry> {
        self.lineups
            .iter()
            .find(|l| l.side == side)
            .map(|lineup| SetEntry {
                set_number: self.row.number,
                serving_team: match self.row.serving == side {
                    true => TeamSideEnum::Us,
                    false => TeamSideEnum::Them,
                },
                initial_positions: lineup.positions,
                libero: lineup.libero,
                fallback_libero: lineup.fallback_libero,
                setter: lineup.setter,
                lineup_rules: self.row.lineup_rules,
                events: vec![],
            })
    }

    /// The set as scouted on both sides, when B has its lineup.
    pub fn both(&self) -> Option<Touches> {
        Some(Touches {
            a: self.start(Side::A)?,
            b: self.start(Side::B)?,
            touches: self.touches(),
        })
    }

    /// The snapshots of the set, A's and B's when B has its lineup (scouted
    /// on both sides): the touches projected and replayed on each side
    /// (`rally::replay`). Scouting only A, A's events replayed as today.
    pub fn sides(&self, max_substitutions: u8) -> Result<Sides, AppError> {
        let incoherent = |e: Incoherence| {
            AppError::Match(MatchError::LoadSetError(format!(
                "set {} of match {}: {e}",
                self.row.number, self.row.match_id
            )))
        };
        match (self.start(Side::A), self.start(Side::B)) {
            (Some(a), Some(b)) => replay(&a, &b, &self.touches(), max_substitutions)
                .map(|(a, b)| Sides { a, b: Some(b) })
                .map_err(incoherent),
            (Some(_), None) => self
                .entry()?
                .compute_snapshot(max_substitutions)
                .map(|a| Sides { a, b: None }),
            (None, _) => Err(not_consistent(format!(
                "set {} of match {} without the lineup of A",
                self.row.number, self.row.match_id
            ))),
        }
    }
}

/// The snapshots of the two sides of a set, each from its point of view;
/// B's only when scouted on both sides.
#[derive(Debug, Clone)]
pub struct Sides {
    pub a: Snapshot,
    pub b: Option<Snapshot>,
}

/// The events of the sets of a match as `SetEntry` has them, by
/// `EventRef` and by id: an event B's touch tells A by the id of that
/// touch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EventRefs {
    by_ref: BTreeMap<(Side, u8, usize), Uuid>,
    by_id: BTreeMap<Uuid, EventRef>,
}

impl EventRefs {
    pub fn of(sets: &[SetRows]) -> Self {
        let played = || sets.iter().filter(|s| !s.row.deleted);
        let of_a: Vec<(EventRef, Uuid)> = played()
            .flat_map(|s| {
                s.stream_of_a()
                    .into_iter()
                    .enumerate()
                    .map(|(index, (e, _))| (EventRef::of_a(s.row.number, index), e.id))
                    .collect::<Vec<_>>()
            })
            .collect();
        let of_b: Vec<(EventRef, Uuid)> = played()
            .flat_map(|s| {
                s.ids_of_b()
                    .into_iter()
                    .enumerate()
                    .map(|(index, id)| (EventRef::of_b(s.row.number, index), id))
                    .collect::<Vec<_>>()
            })
            .collect();
        EventRefs {
            by_ref: of_a
                .iter()
                .chain(&of_b)
                .map(|(r, id)| ((r.side, r.set_number, r.index), *id))
                .collect(),
            // the touch of both streams is told by A's event
            by_id: of_b.iter().chain(&of_a).map(|(r, id)| (*id, *r)).collect(),
        }
    }

    pub fn id(&self, event: EventRef) -> Option<Uuid> {
        self.by_ref
            .get(&(event.side, event.set_number, event.index))
            .copied()
    }

    pub fn event_ref(&self, id: Uuid) -> Option<EventRef> {
        self.by_id.get(&id).copied()
    }
}

/// The video of a match with its files and its corrections: the
/// corrections in the order of the ids of their events (a set: the order
/// of the profile doesn't count).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoRows {
    pub row: MatchVideo,
    pub files: Vec<MatchVideoFile>,
    pub corrections: Vec<VideoCorrection>,
}

impl VideoRows {
    /// The profile of match `match_id`, its events those of `events`.
    /// Every event it refers to must be one of them. A correction of 0
    /// isn't one (the event where the anchor puts it); of two for the same
    /// event, the first counts (`VideoProfile::correction`).
    pub fn of(
        profile: &VideoProfile,
        match_id: Uuid,
        events: &EventRefs,
    ) -> Result<Self, AppError> {
        let id_of = |event: EventRef| {
            events.id(event).ok_or_else(|| {
                not_consistent(format!(
                    "video of match {match_id}: no event {} of set {}",
                    event.index, event.set_number
                ))
            })
        };
        let anchor = profile
            .anchor
            .as_ref()
            .map(|a| {
                a.event.map(id_of).transpose().map(|event| VideoAnchor {
                    at: a.at,
                    offset_ms: a.offset_ms,
                    event,
                })
            })
            .transpose()?;
        let files = profile
            .files
            .iter()
            .enumerate()
            .map(|(i, f)| {
                u16::try_from(i)
                    .map(|position| MatchVideoFile {
                        match_id,
                        position,
                        path: f.path.clone(),
                        name: f.name.clone(),
                        start: f.start,
                        size: f.size,
                        sha256: f.sha256.clone(),
                    })
                    .map_err(|_| not_consistent(format!("video file {i} of match {match_id}")))
            })
            .collect::<Result<_, _>>()?;
        let mut corrections: BTreeMap<Uuid, VideoCorrection> = BTreeMap::new();
        for c in &profile.corrections {
            let event_id = id_of(c.event)?;
            if let Some(by_ms) = NonZeroI64::new(c.by_ms) {
                corrections.entry(event_id).or_insert(VideoCorrection {
                    match_id,
                    event_id,
                    by_ms,
                });
            }
        }
        Ok(VideoRows {
            row: MatchVideo { match_id, anchor },
            files,
            corrections: corrections.into_values().collect(),
        })
    }

    /// The profile from A's side, its events those of `events`: the
    /// corrections in the order of their events.
    pub fn profile(&self, events: &EventRefs) -> VideoProfile {
        let mut files: Vec<&MatchVideoFile> = self.files.iter().collect();
        files.sort_by_key(|f| f.position);
        let mut corrections: Vec<Correction> = self
            .corrections
            .iter()
            .filter_map(|c| {
                events.event_ref(c.event_id).map(|event| Correction {
                    event,
                    by_ms: c.by_ms.get(),
                })
            })
            .collect();
        corrections.sort_by_key(|c| (c.event.set_number, c.event.index));
        VideoProfile {
            version: VIDEO_PROFILE_VERSION,
            files: files
                .into_iter()
                .map(|f| VideoFile {
                    path: f.path.clone(),
                    name: f.name.clone(),
                    start: f.start,
                    size: f.size,
                    sha256: f.sha256.clone(),
                })
                .collect(),
            anchor: self.row.anchor.map(|a| Anchor {
                at: a.at,
                offset_ms: a.offset_ms,
                event: a.event.and_then(|id| events.event_ref(id)),
            }),
            corrections,
        }
    }
}
