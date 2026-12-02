use crate::{
    localization::{Labels, Language, labels},
    providers::sqlite::{
        Database,
        matches::{SqliteMatchReader, SqliteMatchWriter},
        sets::SqliteSetWriter,
        teams::{SqliteTeamReader, SqliteTeamWriter},
    },
    shapes::enums::LanguageEnum,
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

mod analysis_tests;
mod archive_assets_tests;
mod archive_tests;
mod assets_tests;
mod ball_tests;
mod benchmark_tests;
pub(crate) mod clock;
mod competition_filter_tests;
mod config_tests;
mod country_tests;
mod cover_tests;
mod db_tests;
mod domain_tests;
mod dot_env_tests;
mod dvw_both_tests;
mod dvw_decide_tests;
mod dvw_import_tests;
mod dvw_tests;
mod dvw_translate_tests;
mod edit_event_tests;
mod event_validation_tests;
mod example_tests;
mod faces_tests;
mod fault_tests;
mod finished_match_tests;
mod flags_tests;
mod freeball_tests;
mod language_tests;
mod legacy_archive_tests;
mod legacy_data_tests;
mod legacy_fixtures_tests;
mod legacy_tests;
mod libero_for_tests;
mod libero_out_tests;
mod lineup_scenario_tests;
mod lineup_tests;
mod local_archives_tests;
pub(crate) mod logos;
mod match_form_tests;
mod migrate_tests;
mod pinned_teams_tests;
mod player_form_tests;
mod player_profile_tests;
mod point_sequence_tests;
mod point_without_cause_tests;
mod provider_tests;
pub(crate) mod rally_fuzz_tests;
mod rally_tests;
mod report_tests;
mod rules_tests;
mod schema_tests;
mod scouting_tests;
mod set_start_tests;
mod situation_tests;
mod snapshot_tests;
mod sqlite_archive_tests;
mod sqlite_competition_tests;
mod sqlite_match_form_tests;
mod sqlite_person_tests;
mod sqlite_played_tests;
mod sqlite_removal_tests;
mod sqlite_roster_number_tests;
mod sqlite_sides_tests;
mod sqlite_tests;
mod sqlite_upload_tests;
mod sqlite_video_tests;
mod stats_tests;
mod storage_tests;
mod substitution_tests;
mod summary_tests;
mod team_form_tests;
mod technique_tests;
mod training_activity_tests;
mod training_agenda_tests;
mod training_archive_tests;
mod training_attendance_tests;
mod training_cycle_duplicate_tests;
mod training_cycle_tests;
mod training_duplicate_tests;
mod training_form_tests;
mod training_overlap_tests;
mod training_schema_tests;
mod training_series_tests;
mod training_session_tests;
mod training_sheet_tests;
mod training_status_tests;
mod training_totals_tests;
mod training_venue_tests;
mod upload_queue_tests;
mod upload_tests;
mod video_seconds_tests;
mod video_tests;
mod whole_archive_round_trip_tests;
mod whole_archive_tests;

/// The core writes in the language it's given: the tests read English.
pub(crate) const EN: &Labels = labels(LanguageEnum::En);

/// A database in memory, set up and migrated.
pub(crate) fn database() -> Database {
    Database::new(crate::db::open_in_memory().expect("a database in memory"))
}

/// The gym called "Gym" of the database: the one there, else a new one.
pub(crate) fn gym(db: &Database) -> uuid::Uuid {
    use crate::{providers::sqlite::venues::SqliteVenues, training::venue::VenueInput};
    let venues = SqliteVenues::new(db.clone());
    match venues
        .venues()
        .ok()
        .and_then(|all| all.into_iter().find(|v| v.name == "Gym"))
    {
        Some(venue) => venue.id,
        None => venues.create(VenueInput::named("Gym").unwrap()).unwrap().id,
    }
}

/// The providers over a database, in English.
pub(crate) struct Sqlite {
    pub db: Database,
    pub team_reader: SqliteTeamReader,
    pub team_writer: SqliteTeamWriter,
    pub match_reader: SqliteMatchReader,
    pub match_writer: SqliteMatchWriter,
    pub set_writer: SqliteSetWriter,
}

impl Sqlite {
    pub(crate) fn new() -> Self {
        Self::on(database())
    }

    pub(crate) fn on(db: Database) -> Self {
        let language = Language::default();
        Sqlite {
            team_reader: SqliteTeamReader::new(db.clone()),
            team_writer: SqliteTeamWriter::new(db.clone()),
            match_reader: SqliteMatchReader::new(db.clone(), language.clone()),
            match_writer: SqliteMatchWriter::new(db.clone()),
            set_writer: SqliteSetWriter::new(db.clone(), language),
            db,
        }
    }
}

/// The versions of the legacy fixtures (`fixtures/legacy`, see its
/// README): each one where the saved data changed (v0.10.0, v0.14.0 and
/// v0.17.0 save as the one before them).
pub(crate) const LEGACY_VERSIONS: [&str; 8] = [
    "v0.9.0", "v0.10.1", "v0.11.0", "v0.12.0", "v0.13.0", "v0.15.0", "v0.16.0", "v0.18.0",
];

/// The fixtures of a version: `data/` and `export/`.
pub(crate) fn legacy_fixtures(version: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/tests/fixtures/legacy")
        .join(version)
}

pub(crate) fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        match entry.file_type().unwrap().is_dir() {
            true => copy_dir(&entry.path(), &target),
            false => {
                std::fs::copy(entry.path(), target).unwrap();
            }
        }
    }
}

/// The scores of the sets of every match, by match id.
pub(crate) type LegacyScores = BTreeMap<String, Vec<(u8, u8)>>;

/// The scores of the sets of every legacy match, by match id, as the version
/// of the fixture scouted them (printed by its generator): the finished
/// match, the one in progress, the one without sets, then those of the
/// later versions (from DataVolley, on the video, of the U19).
pub(crate) fn legacy_scores(version: &str) -> LegacyScores {
    let (finished, in_progress, later): (_, _, &[(&str, &[(u8, u8)])]) = match version {
        "v0.9.0" | "v0.10.1" => (
            &[(13, 25), (21, 25), (21, 25)][..],
            &[(24, 26), (3, 4)],
            &[],
        ),
        "v0.11.0" => (
            &[(13, 25), (17, 25), (26, 24), (16, 25)][..],
            &[(20, 25), (1, 4)],
            &[],
        ),
        "v0.12.0" => (
            &[(22, 25), (15, 25), (15, 25)][..],
            &[(14, 25), (1, 2)],
            &[DVW],
        ),
        "v0.13.0" => (
            &[(13, 25), (17, 25), (21, 25)][..],
            &[(20, 25), (3, 1)],
            &[DVW],
        ),
        "v0.15.0" => (
            &[(13, 25), (17, 25), (21, 25)][..],
            &[(20, 25), (3, 1)],
            &[DVW, ("2025-11-08_pallavolo_prato", &[(19, 25), (3, 0)])],
        ),
        "v0.16.0" => (
            &[(12, 25), (25, 27), (20, 25)][..],
            &[(25, 20), (1, 1)],
            &[DVW, ("2025-11-08_pallavolo_prato", &[(19, 25), (0, 2)])],
        ),
        _ => (
            &[(12, 25), (25, 27), (20, 25)][..],
            &[(25, 20), (1, 1)],
            &[
                DVW,
                ("2025-11-08_pallavolo_prato", &[(19, 25), (0, 2)]),
                ("2025-11-15_rivali_pisa_u19", &[(15, 25)]),
            ],
        ),
    };
    [
        ("2025-10-04_rivali_pisa", finished),
        ("2025-10-11_polisportiva_lucca", in_progress),
        ("2025-10-18_volley_siena", &[][..]),
    ]
    .iter()
    .chain(later)
    .map(|(id, scores)| (id.to_string(), scores.to_vec()))
    .collect()
}

/// The match imported from DataVolley (`three_sets.dvw`).
const DVW: (&str, &[(u8, u8)]) = ("2025-10-25_visiting", &[(25, 0), (25, 0), (25, 0)]);
