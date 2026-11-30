//! The values of the build (docs/your-own-build.md), baked into the binary:
//! from the environment or, for those it doesn't have, from the `.env` file
//! at the root of the workspace.

mod dot_env;

use dot_env::value_in;
use std::{env, fs, path::Path};

const VARIABLES: [&str; 7] = [
    "ANALYTICS_UPLOAD_URL",
    "SCOUT4ALL_REPOSITORY_URL",
    "SCOUT4ALL_PRIVACY_URL",
    "SCOUT4ALL_SUPPORT_EMAIL",
    "SCOUT4ALL_REPORTS_EMAIL",
    "SCOUT4ALL_DATA_CONTROLLER",
    "SCOUT4ALL_WEBSITE",
];

fn main() {
    let file = Path::new("../.env");
    // watched only when there: cargo would take a missing file as changed at
    // every build (scripts/pull-env.sh touches this script when it creates it)
    if file.exists() {
        println!("cargo:rerun-if-changed={}", file.display());
    }
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=dot_env.rs");
    let written = fs::read_to_string(file).unwrap_or_default();
    for name in VARIABLES {
        println!("cargo:rerun-if-env-changed={name}");
        if let Some(value) = env::var(name).ok().or_else(|| value_in(&written, name)) {
            println!("cargo:rustc-env={name}={value}");
        }
    }
}
