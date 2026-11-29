# Your own build

scout4all is open source, its services are not: a build of yours uses your
addresses and your server, or no server at all. Everything here is decided
**when the app is built**; the app has no setting to change it.

Mind the [LICENSE](../LICENSE) before you give your build to others.

## The variables of the build

Environment variables read by the compiler. One left unset, or empty, keeps
the value of the scout4all project, so **set them all** before you give your
build to others: otherwise your users read our contacts and send us their
reports.

| variable | what it is | when unset |
| --- | --- | --- |
| `SCOUT4ALL_REPOSITORY_URL` | the source code and license links, and the releases the desktop app updates itself from | `https://github.com/naighes/scoutforall` |
| `SCOUT4ALL_PRIVACY_URL` | your privacy notice | `https://scout4all.com/privacy/` |
| `SCOUT4ALL_SUPPORT_EMAIL` | the contact in the terms of use | `support@scout4all.com` |
| `SCOUT4ALL_REPORTS_EMAIL` | where users send the reports of problems | our issue tracker |
| `SCOUT4ALL_DATA_CONTROLLER` | who answers for the data, in the terms of use | `Nicola Baldi` |
| `SCOUT4ALL_WEBSITE` | the site at the foot of the PDF reports | `scout4all.com` |
| `ANALYTICS_UPLOAD_URL` | your server for the statistics, see below | **no server** |
| `SCOUT4ALL_APPLICATION_ID` | the Android application id | `io.github.naighes.scout4all` |

The values are in [`core/src/build_config.rs`](../core/src/build_config.rs).

The desktop app updates itself only from a repository on GitHub
(`https://github.com/<owner>/<name>`): with any other address it never looks
for updates. A build without the `self-update` feature, the default, doesn't
either.

## Building

On your machine:

```sh
export SCOUT4ALL_REPOSITORY_URL=https://github.com/you/yourfork
export SCOUT4ALL_SUPPORT_EMAIL=help@example.org
# … the others
cargo build --release --package scout4all-desktop
```

For Android the same variables apply to `./gradlew assembleRelease` (see
[android/README.md](../android/README.md) for the signing key).
`ANALYTICS_UPLOAD_URL` can also be `analytics.upload.url` in
`android/local.properties`.

`cargo run` and `cargo test` need none of them.

## In the CI of a fork

In the settings of your repository, under *Secrets and variables → Actions →
Variables*, add the variables above with the same names.
`SCOUT4ALL_REPOSITORY_URL` is the exception: the workflows set it to the
repository they run in, so a fork updates itself from its own releases.

The Android workflows also need the signing key (`UPLOAD_KEYSTORE_BASE64`,
`UPLOAD_STORE_PASSWORD`, `UPLOAD_KEY_ALIAS`, `UPLOAD_KEY_PASSWORD`, as
secrets) and, to upload to Play, `PLAY_UPLOAD=true` with
`PLAY_SERVICE_ACCOUNT_JSON`.

`cross` builds some targets in a container: a new variable of the build must
be listed in [`Cross.toml`](../Cross.toml) too.

## The server

The services of a server are all optional: the app shows only what its
provider offers
([`core/src/server_addons.rs`](../core/src/server_addons.rs)).

- **No server** (`ANALYTICS_UPLOAD_URL` unset): nothing leaves the device and
  there is no choice about the statistics.
- **A server with the same protocol**: set `ANALYTICS_UPLOAD_URL`.
- **A protocol of your own**: implement `ServerAddonsProvider` and return it
  from `built_in()`.

Today the only service is the anonymous upload of the statistics of a match.
The app does it in two requests:

1. `POST ANALYTICS_UPLOAD_URL` with JSON `{"filename": "<uuid>.zip"}`, plus a
   `match` object when the team has a country and a gender (`KeysRequest` in
   [`core/src/analytics/upload.rs`](../core/src/analytics/upload.rs)). Answer
   `201 Created` with the URL to upload to in the `Location` header; when
   `match` was sent, the body is
   `{"team_key": "…", "opponent_key": "…", "match_key": "…"}`.
2. `PUT <Location>` with the zip (`Content-Type: application/zip`). Any 2xx
   status takes the match out of the queue.

A match that can't be sent stays in the queue and is tried again. The queue
fills even without a server, if the user accepted the terms and left the
statistics on: **a later build with a server, on the same data, sends what
accumulated**.

## What the variables don't change

- **Texts**: the terms of use (`core/src/localization.rs`) describe our
  upload, also in a build without a server, and
  [DATA-PRIVACY](../DATA-PRIVACY) is our notice, with our name. If you are the
  data controller, rewrite both for what your build and your server do.
- **Name, icons and artwork**: still scout4all, including the name of the
  program and of the release assets, which the self update relies on.
- **Data folder**: the desktop app keeps its data in `~/.scout4all` (or
  `SCOUT4ALL_DATA_DIR`), shared with the scout4all app on the same computer.
- **Android**: the namespace of the code stays `io.github.naighes.scout4all`;
  the scripts for a phone (`android/push-data.sh`,
  `scripts/install-android.sh`) use it as the application id.
- **Play listing**: the texts and images in `android/fastlane/`.
- **Website**: [`web/`](../web/) is ours, with our addresses.
