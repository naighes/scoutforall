#!/usr/bin/env python3
"""The screenshots of the Play listing, in every language, from the phone.

The app takes them itself on the phone connected with USB debugging: the
instrumented test `PlayScreenshots` (android/app/src/androidTest) reaches
the screens as the user does, by the words on them, and saves each one
without the bars of the system, at most twice as tall as wide. For each
language: the example matches (`~/scout4all-esempi/dati/<lang>/scout4all`,
national teams only) copied into the debug app in place of its data, the
language of the app chosen, the test run, the PNGs copied into
`android/fastlane/metadata/android/<locale>/images/phoneScreenshots/`.

    scripts/generate_phone_screenshots.py [--out DIR] [--langs it,en]
    scripts/generate_phone_screenshots.py --site --video-match 2026-11-06_japan

With `--site` also the phone of the site (`web/src/assets/screens/<lang>/
phone-*.webp`, laid over the desktop window of each feature): four
captures of the listing, the month of the training calendar, the video
screen, and a rally scouted with a disc on each touch
(`web/public/media/<lang>/phone-scouting.mp4`, `.webm` and the poster).
The instrumented test `SiteShots` takes them on data prepared as
`generate_screenshots.py` does for the desktop (whose functions it uses):
the example matches migrated by the desktop app with their training plan,
and a copy of the data of the match of the video (`--video-match`,
`--video-data`) with its video copied into the app and the other teams
left out. Without `--video-match`, no video screen.

Options: `--out` the PNGs in another folder (`<locale>/` each), to look at
them before they replace the listing's; `--langs` fewer languages;
`--examples` another folder of example matches (one `<lang>/scout4all`
each); `--serial` the phone, when more than one is connected; `--no-build`
the apps already installed.

The data of the debug app on the phone are replaced (the example matches
of the last language stay); its language is set back as it was. On a
Xiaomi phone the app may start its own screens from the test (MIUI blocks
it otherwise): set back as it was too.
Needs: adb (the Android SDK), the NDK and cargo-ndk as for any build;
with `--site` also cargo (the desktop app), ffmpeg and node with the
packages of `web`.
"""

import argparse
import json
import os
import shutil
import sqlite3
import subprocess
import sys
import tempfile
from pathlib import Path

# the desktop's: the data prepared the same way for the site
sys.path.insert(0, str(Path(__file__).resolve().parent))
import generate_screenshots as desktop  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
ANDROID = ROOT / "android"
LISTING = ANDROID / "fastlane" / "metadata" / "android"
APP = "io.github.naighes.scout4all"
RUNNER = f"{APP}.test/androidx.test.runner.AndroidJUnitRunner"
TEST = f"{APP}.PlayScreenshots"
# where the test saves them, in the files of the app
SHOTS = "files/play-shots"
# the language of the data and of the app, the locale of the listing
LOCALES = {"en": "en-US", "it": "it-IT", "pt": "pt-BR", "pl": "pl-PL", "ja": "ja-JP"}
NAMES = [
    "1_scouting",
    "2_evaluation",
    "3_live_stats",
    "4_distribution",
    "5_detail",
    "6_trend",
    "7_analysis",
    "8_home",
]
# MIUI: the app may start an activity from the background (the test)
MIUI_BACKGROUND_START = "10021"

# the site: its test, where it saves, the recording, the video of the match
SITE_TEST = f"{APP}.SiteShots"
SITE_SHOTS = "files/site-shots"
RECORDING = "/data/local/tmp/site-scouting.mp4"
SITE_VIDEO = "files/site-video"
# the captures on the site, by their name there: some of the listing's,
# the others of `SiteShots`
SITE_FROM_PLAY = {
    "2_evaluation": "phone-evaluation",
    "5_detail": "phone-detail",
    "7_analysis": "phone-analysis",
    "8_home": "phone-home",
}
SITE_OWN = {"site_training": "phone-training", "site_video": "phone-video"}
SITE_WIDTH = 720
# the recording on the site: as wide as the phone is shown, twice for Retina
SITE_VIDEO_WIDTH = 540


def fail(message):
    sys.exit(f"generate_phone_screenshots: {message}")


def run(command, **kwargs):
    print("+", " ".join(str(c) for c in command), flush=True)
    return subprocess.run(command, check=True, **kwargs)


class Phone:
    def __init__(self, serial):
        sdk = Path(os.environ.get("ANDROID_HOME", Path.home() / "Library/Android/sdk"))
        found = shutil.which("adb") or str(sdk / "platform-tools" / "adb")
        if not Path(found).exists():
            fail("no adb: set ANDROID_HOME")
        self.adb = [found] + (["-s", serial] if serial else [])
        devices = [
            line.split()[0]
            for line in self.output("devices").splitlines()[1:]
            if line.strip().endswith("device")
        ]
        match (serial, devices):
            case (None, [one]):
                self.serial = one
            case (None, []):
                fail("no phone connected (USB debugging on?)")
            case (None, _):
                fail(f"more phones connected, choose one with --serial: {', '.join(devices)}")
            case (s, _) if s in devices:
                self.serial = s
            case (s, _):
                fail(f"{s} not connected")

    def output(self, *args):
        return subprocess.run(self.adb + list(args), check=True, capture_output=True, text=True).stdout

    def shell(self, *args):
        return self.output("shell", *args)

    def app_locales(self):
        # "Locales for <app> for user 0 are [it-IT]"
        line = self.shell("cmd", "locale", "get-app-locales", APP)
        return line.strip().rsplit("[", 1)[-1].rstrip("]")

    def set_app_locales(self, locales):
        self.shell("cmd", "locale", "set-app-locales", APP, "--locales", locales)

    def miui(self):
        return bool(self.shell("getprop", "ro.miui.ui.version.name").strip())

    def background_start(self):
        # "MIUIOP(10021): ignore; rejectTime=..."
        mode = self.shell("appops", "get", APP, MIUI_BACKGROUND_START)
        return mode.split(":", 1)[-1].split(";", 1)[0].strip() or "default"

    def set_background_start(self, mode):
        self.shell("appops", "set", APP, MIUI_BACKGROUND_START, mode)

    def push_data(self, data):
        """As android/push-data.sh: the data in place of the app's."""
        tmp = "/data/local/tmp/scout4all"
        self.shell("rm", "-rf", tmp)
        run(self.adb + ["push", str(data), tmp], stdout=subprocess.DEVNULL)
        self.shell("run-as", APP, "sh", "-c",
                   f"'rm -rf files/scout4all && mkdir -p files && cp -r {tmp} files/scout4all'")
        self.shell("rm", "-rf", tmp)
        self.shell("am", "force-stop", APP)

    def instrument(self, test=TEST, **arguments):
        print("+ am instrument", test, arguments or "", flush=True)
        extra = [a for k, v in arguments.items() for a in ("-e", k, v)]
        result = subprocess.run(
            self.adb + ["shell", "am", "instrument", "-w", "-e", "class", test] + extra + [RUNNER],
            capture_output=True, text=True, timeout=600,
        )
        return result.stdout + result.stderr

    def read(self, path):
        """A file of the app, its bytes."""
        return subprocess.run(self.adb + ["exec-out", "run-as", APP, "cat", path],
                              check=True, capture_output=True).stdout

    def pull(self, name, to, folder=SHOTS):
        png = self.read(f"{folder}/{name}.png")
        if not png.startswith(b"\x89PNG"):
            return False
        to.write_bytes(png)
        return True

    def files_dir(self):
        """Where the files of the app are, as a path on the phone."""
        return self.shell("run-as", APP, "sh", "-c", "'cd files && pwd'").strip()

    def push_into_app(self, source, folder, name):
        """`source` copied among the files of the app (`folder/name`), unless
        already there with its size."""
        size = source.stat().st_size
        there = self.shell("run-as", APP, "sh", "-c",
                           f"'stat -c %s {folder}/{name} 2>/dev/null || true'").strip()
        if there == str(size):
            return
        tmp = f"/data/local/tmp/{name}"
        run(self.adb + ["push", str(source), tmp], stdout=subprocess.DEVNULL)
        self.shell("run-as", APP, "sh", "-c", f"'mkdir -p {folder} && cp \"{tmp}\" {folder}/'")
        self.shell("rm", "-f", f'"{tmp}"')


def install():
    gradlew = ANDROID / ("gradlew.bat" if os.name == "nt" else "gradlew")
    run([str(gradlew), "-q", "installDebug", "installDebugAndroidTest"], cwd=ANDROID)


def prepare(examples, lang, into):
    """The example matches of `lang` in a copy, the terms accepted, nothing
    sent."""
    source = examples / lang / "scout4all"
    if not (source / "config.json").exists():
        fail(f"{source}: no example matches")
    data = into / "scout4all"
    shutil.copytree(source, data)
    config_path = data / "config.json"
    config = json.loads(config_path.read_text())
    config.update({"language": lang, "analytics_enabled": False, "terms_version": 99})
    config_path.write_text(json.dumps(config, indent=2))
    return data


def shoot(phone, examples, lang, out, work):
    locale = LOCALES[lang]
    phone.push_data(prepare(examples, lang, work / lang))
    phone.set_app_locales(locale)
    report = phone.instrument()
    if "OK (1 test)" not in report:
        failed = work / f"{lang}-failed.png"
        seen = f"; the screen then: {failed}" if phone.pull("failed", failed) else ""
        print(report, file=sys.stderr)
        fail(f"{lang}: the test failed{seen}")
    folder = out / locale / ("images/phoneScreenshots" if out == LISTING else "")
    folder.mkdir(parents=True, exist_ok=True)
    for old in folder.glob("*.png"):
        old.unlink()
    missing = [name for name in NAMES if not phone.pull(name, folder / f"{name}.png")]
    if missing:
        fail(f"{lang}: not taken: {', '.join(missing)}")
    print(f"{lang}: {len(NAMES)} screenshots in {folder}", flush=True)
    return folder


def instrumented(phone, lang, test, work, **arguments):
    """One test of `SiteShots`, or the run stops with the screen it was on."""
    report = phone.instrument(f"{SITE_TEST}#{test}", **arguments)
    if "OK (1 test)" not in report:
        failed = work / f"{lang}-{test}-failed.png"
        seen = f"; the screen then: {failed}" if phone.pull("failed", failed, SITE_SHOTS) else ""
        print(report, file=sys.stderr)
        fail(f"{lang}: {test} failed{seen}")


def site_examples(app, tool, examples, lang, work):
    """The example matches of `lang` as the desktop shows them: migrated,
    with the training plan of the team."""
    data = work / lang / "site-data"
    desktop.copy_data(examples / lang / "scout4all", data)
    desktop.set_language(data, lang)
    desktop.migrated(app, data, work)
    desktop.training_plan(tool, data, lang)
    return data


def site_video_data(phone, app, args, lang, work):
    """The data of the match of the video, its video in the app: only that
    match and its teams left, the opponent's name to find it by."""
    data = work / lang / "video-data"
    _, match = desktop.video_data(app, args.video_data, args.video_match, args.video,
                                     lang, data, work)
    files = desktop.query(data, "SELECT position, path FROM match_video_files"
                          " WHERE match_id = ? ORDER BY position", match)
    if len(files) != 1:
        fail(f"{args.video_match}: {len(files)} video files, one expected")
    video = Path(files[0][1])
    phone.push_into_app(video, SITE_VIDEO, video.name)
    # a path of the app, as the app keeps it (a content:// or a path, no file://)
    path = f"{phone.files_dir()}/{SITE_VIDEO.removeprefix('files/')}/{video.name}"
    with sqlite3.connect(data / desktop.DATABASE) as db:
        db.execute("UPDATE match_video_files SET path = ? WHERE match_id = ?", (path, match))
        only_match(db, match)
    opponent = desktop.query(data, "SELECT coalesce(t.name, m.team_b_name) FROM matches m"
                             " LEFT JOIN teams t ON t.id = m.team_b WHERE m.id = ?", match)[0][0]
    return data, opponent


def only_match(db, match):
    """All but `match` and its teams removed, as the app would: no match nor
    training left to a removed team (such data can't be exported)."""
    db.execute("UPDATE matches SET deleted = 1 WHERE id <> ?", (match,))
    db.execute("UPDATE teams SET deleted = 1 WHERE id NOT IN ("
               "SELECT team_a FROM matches WHERE id = ?1 UNION "
               "SELECT team_b FROM matches WHERE id = ?1 AND team_b IS NOT NULL)", (match,))
    for table in ("training_programs", "mesocycles", "microcycles", "training_sessions"):
        db.execute(f"UPDATE {table} SET deleted = 1"
                   " WHERE team_id IN (SELECT id FROM teams WHERE deleted = 1)")


def to_site_webp(pngs, dest):
    """The captures, by their name on the site, as WebP (sharp, from `web`)."""
    dest.mkdir(parents=True, exist_ok=True)
    script = (
        "const sharp = require('sharp');"
        "const [w, ...pairs] = process.argv.slice(1);"
        "Promise.all(pairs.map(p => { const [src, dst] = p.split('=>');"
        " return sharp(src).resize(+w).webp({ quality: 85 }).toFile(dst) }))"
        ".catch(e => { console.error(e); process.exit(1) });"
    )
    pairs = [f"{src}=>{dest / name}.webp" for src, name in pngs]
    run(["node", "-e", script, str(SITE_WIDTH)] + pairs, cwd=ROOT / "web")


def to_site_video(recording, bars, dest):
    """The recording without the bars, at most twice as tall as wide like
    the captures, as MP4 and WebM for the site, the poster from its start."""
    dest.mkdir(parents=True, exist_ok=True)
    top, bottom = (int(n) for n in bars.split())
    # the height left, then cut to twice the width from both ends
    crop = (f"crop=iw:ih-{top}-{bottom}:0:{top},"
            "crop=iw:'min(ih,2*iw)':0:'(ih-min(ih,2*iw))/2',"
            f"scale={SITE_VIDEO_WIDTH}:-2,setsar=1,fps=30")
    base = ["ffmpeg", "-v", "error", "-y", "-i", str(recording), "-an", "-vf", crop]
    run(base + ["-c:v", "libx264", "-crf", "24", "-preset", "slow", "-pix_fmt", "yuv420p",
                "-movflags", "+faststart", str(dest / "phone-scouting.mp4")])
    run(base + ["-c:v", "libvpx-vp9", "-crf", "36", "-b:v", "0", "-row-mt", "1",
                "-deadline", "good", "-cpu-used", "2", str(dest / "phone-scouting.webm")])
    run(base + ["-ss", "0.5", "-frames:v", "1", "-q:v", "3", str(dest / "phone-scouting-poster.jpg")])


def site(phone, app, tool, args, lang, play, work):
    """The phone of the site in `lang`: the captures and the recording."""
    locale = LOCALES[lang]
    shots = work / lang / "site-png"
    shots.mkdir(parents=True, exist_ok=True)
    phone.push_data(site_examples(app, tool, args.examples, lang, work))
    phone.set_app_locales(locale)
    instrumented(phone, lang, "training", work)
    instrumented(phone, lang, "scouting", work)
    recording = work / lang / "site-scouting.mp4"
    run(phone.adb + ["pull", RECORDING, str(recording)], stdout=subprocess.DEVNULL)
    phone.shell("rm", "-f", RECORDING)
    bars = phone.read(f"{SITE_SHOTS}/bars.txt").decode()
    own = ["site_training"]
    if args.video_match:
        data, opponent = site_video_data(phone, app, args, lang, work)
        phone.push_data(data)
        # the match plays with its sound: none from the phone
        phone.shell("cmd", "media_session", "volume", "--stream", "3", "--set", "0")
        instrumented(phone, lang, "video", work, opponent=opponent)
        own.append("site_video")
    missing = [name for name in own if not phone.pull(name, shots / f"{name}.png", SITE_SHOTS)]
    if missing:
        fail(f"{lang}: not taken: {', '.join(missing)}")
    pngs = [(play / f"{name}.png", named) for name, named in SITE_FROM_PLAY.items()]
    pngs += [(shots / f"{name}.png", SITE_OWN[name]) for name in own]
    to_site_webp(pngs, ROOT / "web" / "src" / "assets" / "screens" / lang)
    to_site_video(recording, bars, ROOT / "web" / "public" / "media" / lang)
    print(f"{lang}: the phone of the site, {len(pngs)} captures and the recording", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", type=Path, default=LISTING)
    parser.add_argument("--langs", default=",".join(LOCALES))
    parser.add_argument("--examples", type=Path, default=Path.home() / "scout4all-esempi" / "dati")
    parser.add_argument("--serial")
    parser.add_argument("--no-build", action="store_true")
    parser.add_argument("--site", action="store_true", help="also the phone of the site")
    parser.add_argument("--video-match", help="with --site: the match of the video screen")
    parser.add_argument("--video-data", type=Path, default=Path.home() / ".scout4all",
                        help="the data of the match of the video")
    parser.add_argument("--video", type=Path, help="another file for the video of the match")
    args = parser.parse_args()
    langs = [lang.strip() for lang in args.langs.split(",") if lang.strip()]
    unknown = [lang for lang in langs if lang not in LOCALES]
    if unknown:
        fail(f"unknown languages: {', '.join(unknown)} (known: {', '.join(LOCALES)})")
    out = args.out.resolve()
    if args.site and not shutil.which("ffmpeg"):
        fail("ffmpeg missing (the recording of the site)")
    if args.site and not (ROOT / "web" / "node_modules" / "sharp").exists():
        fail("web/node_modules/sharp missing: npm install in web")

    phone = Phone(args.serial)
    if not args.no_build:
        install()
    # the desktop app migrates the data of the site, the example writes the plan
    app, tool = (desktop.build(), desktop.build_training_plan()) if args.site else (None, None)
    locales = phone.app_locales()
    background = phone.background_start() if phone.miui() else None
    try:
        if background is not None:
            phone.set_background_start("allow")
        # kept if a test fails: the screen it was on
        work = Path(tempfile.mkdtemp(prefix="phone-shots-"))
        for lang in langs:
            play = shoot(phone, args.examples, lang, out, work)
            if args.site:
                site(phone, app, tool, args, lang, play, work)
        shutil.rmtree(work)
    finally:
        phone.set_app_locales(locales)
        if background is not None:
            phone.set_background_start(background)
    if out == LISTING:
        run([sys.executable, "-I", str(ANDROID / "fastlane" / "check.py")])


if __name__ == "__main__":
    main()
