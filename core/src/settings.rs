//! The settings every app shares: the terms of use seen, the choice about
//! the statistics, the country of a new team, the pinned teams, the seconds
//! of the video. Each app keeps them in its `config.json`, along with its
//! own settings.
//!
//! The settings are of the user, in the `config.json` of the data folder,
//! but the ones telling of the teams ([`ARCHIVE_KEYS`]): those are of each
//! archive, in the `config.json` of its folder. The default archive is the
//! data folder, so its one file has both.

use crate::shapes::{
    country::{self, CountryCode},
    listed::Listed,
    team::TeamEntry,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use std::{collections::BTreeSet, ops::RangeInclusive};
use uuid::Uuid;

/// The version of the terms of use (license and data collection): raise it
/// when they change, to show them again to every user. 3: the country of
/// the team among the data sent. 4: the names of team and opponent through
/// the server, for the keys of teams and matches.
/// 5: the events of team B, when both teams are scouted.
pub const TERMS_VERSION: u8 = 5;

/// The keys of `config.json` that belong to an archive: the country of a
/// new team, the pinned and the hidden teams, the team of the tutorial.
pub const ARCHIVE_KEYS: [&str; 4] = ["country", "pinned_teams", "hidden_teams", "example_team"];

fn of_the_archive((key, _): &(String, Value)) -> bool {
    ARCHIVE_KEYS.contains(&key.as_str())
}

/// The settings of an archive beside the default one: those of the user,
/// from the data folder (`global`), with those of its own (`archive`).
pub fn joined(global: Map<String, Value>, archive: Map<String, Value>) -> Map<String, Value> {
    global
        .into_iter()
        .filter(|entry| !of_the_archive(entry))
        .chain(archive.into_iter().filter(of_the_archive))
        .collect()
}

/// The two files `settings` go back to, as `(global, archive)`: `global` and
/// `archive` are the files as they are. The data folder keeps the keys of the
/// default archive, the archive any key that isn't one of its own.
pub fn split(
    settings: Map<String, Value>,
    global: Map<String, Value>,
    archive: Map<String, Value>,
) -> (Map<String, Value>, Map<String, Value>) {
    let (own, users): (Vec<_>, Vec<_>) = settings.into_iter().partition(of_the_archive);
    (
        users
            .into_iter()
            .chain(global.into_iter().filter(of_the_archive))
            .collect(),
        archive
            .into_iter()
            .filter(|entry| !of_the_archive(entry))
            .chain(own)
            .collect(),
    )
}

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
pub struct Consent {
    #[serde(default = "default_analytics_enabled")]
    pub analytics_enabled: bool,
    /// the version of the terms of use shown to the user: older than
    /// `TERMS_VERSION` (0 if never shown), the app shows them at startup
    #[serde(default)]
    pub terms_version: u8,
}

fn default_analytics_enabled() -> bool {
    true
}

impl Default for Consent {
    fn default() -> Self {
        Self {
            analytics_enabled: default_analytics_enabled(),
            terms_version: 0,
        }
    }
}

impl Consent {
    /// Whether the user has seen the current terms of use.
    pub fn terms_seen(&self) -> bool {
        self.terms_version >= TERMS_VERSION
    }

    /// Whether analytics are uploaded: only once the user has seen the terms
    /// telling about them.
    pub fn uploads_enabled(&self) -> bool {
        self.analytics_enabled && self.terms_seen()
    }

    /// The current terms of use seen, the choice unchanged.
    pub fn with_terms_seen(self) -> Self {
        Self {
            terms_version: TERMS_VERSION,
            ..self
        }
    }
}

/// What a new team starts with: the country chosen in the settings, guessed
/// from the system on the first start (`CountryCode::guess`).
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default)]
pub struct TeamDefaults {
    #[serde(
        default,
        deserialize_with = "country::lenient",
        skip_serializing_if = "Option::is_none"
    )]
    pub country: Option<CountryCode>,
}

/// The teams kept at the top of the list: a preference of the device, not
/// of the team, so it travels neither in the archives nor in the uploads.
/// The teams created by hand start pinned, the imported ones don't.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq, Default)]
pub struct PinnedTeams {
    #[serde(
        default,
        deserialize_with = "lenient_ids",
        skip_serializing_if = "BTreeSet::is_empty"
    )]
    pub pinned_teams: BTreeSet<Uuid>,
}

/// The ids that can be read: something else in `config.json` (written by
/// hand, or by a later version) loses the pins, not the settings.
fn lenient_ids<'de, D: Deserializer<'de>>(deserializer: D) -> Result<BTreeSet<Uuid>, D::Error> {
    Ok(Option::<serde_json::Value>::deserialize(deserializer)?
        .as_ref()
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|id| id.as_str().and_then(|id| Uuid::parse_str(id).ok()))
        .collect())
}

impl PinnedTeams {
    pub fn is_pinned(&self, id: &Uuid) -> bool {
        self.pinned_teams.contains(id)
    }

    /// The pins with the team pinned or not.
    pub fn with(self, id: Uuid, pinned: bool) -> Self {
        let mut pinned_teams = self.pinned_teams;
        match pinned {
            true => pinned_teams.insert(id),
            false => pinned_teams.remove(&id),
        };
        Self { pinned_teams }
    }

    /// The teams as the list shows them: the pinned ones at the top, each
    /// group by name, case aside; an unreadable team by its folder, never
    /// pinned.
    pub fn sorted(&self, teams: Vec<Listed<TeamEntry>>) -> Vec<Listed<TeamEntry>> {
        let mut teams = teams;
        // the same name: by id, whatever order they were read in
        teams.sort_by_cached_key(|team| match team {
            Ok(team) => (
                !self.is_pinned(&team.id),
                team.name.to_lowercase(),
                team.id.to_string(),
            ),
            Err(unreadable) => (true, unreadable.id.to_lowercase(), unreadable.id.clone()),
        });
        teams
    }
}

/// Where the search of activities to copy looks (TODO/021): in every team,
/// or in the open one only. A preference of the device, remembered; it
/// travels neither in the archives nor in the uploads. Missing or
/// unreadable it's every team, so the other settings are kept.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default)]
pub struct ActivitySearch {
    #[serde(
        default,
        deserialize_with = "lenient_flag",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub activity_search_team_only: bool,
}

/// What the home shows: the teams hidden from it, with their matches and
/// appointments, and the blocks closed. A preference of the device.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq, Default)]
pub struct HomeView {
    #[serde(
        default,
        deserialize_with = "lenient_ids",
        skip_serializing_if = "BTreeSet::is_empty"
    )]
    pub hidden_teams: BTreeSet<Uuid>,
    #[serde(
        default,
        deserialize_with = "lenient_flag",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub home_week_closed: bool,
    #[serde(
        default,
        deserialize_with = "lenient_flag",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub home_matches_closed: bool,
    #[serde(
        default,
        deserialize_with = "lenient_flag",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub home_teams_closed: bool,
}

impl HomeView {
    pub fn shows(&self, team: &Uuid) -> bool {
        !self.hidden_teams.contains(team)
    }

    /// The view with the team hidden or not.
    pub fn with_hidden(self, team: Uuid, hidden: bool) -> Self {
        let mut hidden_teams = self.hidden_teams;
        match hidden {
            true => hidden_teams.insert(team),
            false => hidden_teams.remove(&team),
        };
        Self {
            hidden_teams,
            ..self
        }
    }
}

/// Whether the archives exported carry the contacts of the persons (email,
/// phone, birth place): off unless chosen. A preference of the device,
/// remembered; missing or unreadable it's off.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default)]
pub struct ArchiveContacts {
    #[serde(
        default,
        deserialize_with = "lenient_flag",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub archive_contacts: bool,
}

/// Whether the archive of a team carries its matches too: off unless
/// chosen. A preference of the device, as `ArchiveContacts`.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Default)]
pub struct ArchiveMatches {
    #[serde(
        default,
        deserialize_with = "lenient_flag",
        skip_serializing_if = "std::ops::Not::not"
    )]
    pub archive_matches: bool,
}

fn lenient_flag<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    Ok(Option::<serde_json::Value>::deserialize(deserializer)?
        .as_ref()
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false))
}

/// How far the video jumps back and forward (← →, the buttons), in
/// seconds: at least one, to move at all.
pub const STEP_SECONDS: RangeInclusive<u32> = 1..=30;

/// How long before an event the video goes to it, out of clip mode (the
/// serve seen coming), in seconds: in clip mode the margin before the
/// action takes its place.
pub const LEAD_SECONDS: RangeInclusive<u32> = 0..=10;

/// The seconds of the video of a match, the same for every match: each in
/// its bounds, the default when missing or unreadable (a `config.json` from
/// before them, or written by hand), so the other settings are kept; left
/// out when the default.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
pub struct VideoSeconds {
    #[serde(
        default = "default_step_s",
        deserialize_with = "lenient_step",
        skip_serializing_if = "is_default_step"
    )]
    pub step_s: u32,
    #[serde(
        default = "default_lead_s",
        deserialize_with = "lenient_lead",
        skip_serializing_if = "is_default_lead"
    )]
    pub lead_s: u32,
}

fn default_step_s() -> u32 {
    5
}

fn default_lead_s() -> u32 {
    2
}

fn is_default_step(seconds: &u32) -> bool {
    *seconds == default_step_s()
}

fn is_default_lead(seconds: &u32) -> bool {
    *seconds == default_lead_s()
}

impl Default for VideoSeconds {
    fn default() -> Self {
        Self {
            step_s: default_step_s(),
            lead_s: default_lead_s(),
        }
    }
}

/// A number of seconds as read: in `bounds`, `default` when not a number.
fn lenient_seconds<'de, D: Deserializer<'de>>(
    deserializer: D,
    bounds: RangeInclusive<u32>,
    default: u32,
) -> Result<u32, D::Error> {
    Ok(Option::<serde_json::Value>::deserialize(deserializer)?
        .as_ref()
        .and_then(serde_json::Value::as_u64)
        .map_or(default, |s| {
            u32::try_from(s)
                .unwrap_or(u32::MAX)
                .clamp(*bounds.start(), *bounds.end())
        }))
}

fn lenient_step<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    lenient_seconds(deserializer, STEP_SECONDS, default_step_s())
}

fn lenient_lead<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    lenient_seconds(deserializer, LEAD_SECONDS, default_lead_s())
}

impl VideoSeconds {
    /// In their bounds: the ones an app saves, whatever it was given.
    pub fn bounded(self) -> Self {
        Self {
            step_s: self
                .step_s
                .clamp(*STEP_SECONDS.start(), *STEP_SECONDS.end()),
            lead_s: self
                .lead_s
                .clamp(*LEAD_SECONDS.start(), *LEAD_SECONDS.end()),
        }
    }

    /// How far the video jumps, in milliseconds.
    pub fn step_ms(&self) -> u64 {
        u64::from(self.step_s) * 1000
    }

    /// How long before an event the video goes to it, out of clip mode, in
    /// milliseconds.
    pub fn lead_ms(&self) -> i64 {
        i64::from(self.lead_s) * 1000
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn map(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn an_archive_joins_the_settings_of_the_user_with_its_own() {
        let global = map(json!({ "language": "it", "country": "IT", "pinned_teams": ["a"] }));
        let archive = map(json!({ "country": "PL", "language": "en" }));

        assert_eq!(
            joined(global, archive),
            map(json!({ "language": "it", "country": "PL" }))
        );
    }

    #[test]
    fn the_settings_go_back_to_their_files() {
        let global = map(json!({ "language": "it", "country": "IT", "last_archive": "x" }));
        let archive = map(json!({ "pinned_teams": ["b"], "of_a_later_version": 1 }));
        // the pins removed, the country chosen, the last archive forgotten
        let settings = map(json!({ "language": "en", "country": "PL" }));

        let (global, archive) = split(settings, global, archive);

        assert_eq!(global, map(json!({ "language": "en", "country": "IT" })));
        assert_eq!(
            archive,
            map(json!({ "country": "PL", "of_a_later_version": 1 }))
        );
    }
}
