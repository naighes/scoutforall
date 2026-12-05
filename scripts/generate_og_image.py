#!/usr/bin/env python3
"""The preview of the site on the social networks (`web/public/1200x630.jpg`,
og:image and twitter:image of `web/src/layouts/Layout.astro`).

A page of 1200 x 630 made from what the site already has, photographed by
Chrome without a window: the ball of the site (`theme-images/logo.svg`), its
fonts (`web/src/assets/fonts`) and colors, and the screenshot of the scouting
of an attack (`web/src/assets/screens/en/scouting-attack.webp`, made by
`generate_screenshots.py`): run this after the screenshots change.

    scripts/generate_og_image.py [--out FILE] [--keep]

`--keep` keeps the page (printed) to look at it in a browser.
Needs: Google Chrome (or `CHROME` its path), ImageMagick.
"""

import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WEB = ROOT / "web"
FONTS = WEB / "src" / "assets" / "fonts"
LOGO = WEB / "src" / "assets" / "theme-images" / "logo.svg"
SHOT = WEB / "src" / "assets" / "screens" / "en" / "scouting-attack.webp"
OUT = WEB / "public" / "1200x630.jpg"
SIZE = (1200, 630)
# the colors of the site (web/src/assets/css/global.css)
SURFACE = "#121212"
ACCENT = "#FCD34D"

PAGE = """<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<style>
@font-face {{ font-family: Inter; font-weight: 400; src: url("{fonts}/Inter-Regular.woff2"); }}
@font-face {{ font-family: InterDisplay; font-weight: 600; src: url("{fonts}/InterDisplay-SemiBold.woff2"); }}
@font-face {{ font-family: Plex; font-weight: 400; src: url("{fonts}/IBMPlexMono-Regular.ttf"); }}
html, body {{ margin: 0; width: {w}px; height: {h}px; overflow: hidden; }}
body {{
  position: relative; color: #fff; font-family: Inter;
  background:
    radial-gradient(ellipse 620px 420px at 240px 40px, rgba(252, 211, 77, 0.10), transparent 70%),
    radial-gradient(ellipse 700px 500px at 1150px 600px, rgba(252, 211, 77, 0.05), transparent 70%),
    {surface};
}}
.brand {{ position: absolute; left: 64px; top: 64px; display: flex; align-items: center; gap: 14px; }}
.brand svg {{ width: 44px; height: 44px; }}
.brand svg path, .brand svg g {{ fill: {accent} !important; }}
.brand span {{ font-family: InterDisplay; font-weight: 600; font-size: 30px; letter-spacing: -0.01em; }}
h1 {{
  position: absolute; left: 64px; top: 168px; margin: 0; width: 470px;
  font-family: InterDisplay; font-weight: 600; font-size: 61px; line-height: 67px; letter-spacing: -0.025em;
}}
h1 em {{ font-style: normal; color: {accent}; }}
p {{
  position: absolute; left: 64px; top: 386px; margin: 0; width: 480px;
  font-size: 21px; line-height: 32px; color: #a8a8b0;
}}
.chips {{ position: absolute; left: 64px; top: 539px; display: flex; gap: 10px; }}
.chips span {{
  font-family: Plex; font-size: 15px; padding: 7px 12px; border-radius: 6px;
  border: 1px solid rgba(255, 255, 255, 0.14); background: rgba(255, 255, 255, 0.04); color: #eee;
}}
.shot {{
  position: absolute; left: 580px; top: 97px; width: 900px; border-radius: 12px; overflow: hidden;
  border: 1px solid rgba(255, 255, 255, 0.14); box-shadow: 0 30px 80px rgba(0, 0, 0, 0.6);
}}
.shot img {{ display: block; width: 100%; }}
</style>
</head>
<body>
<div class="brand">{logo}<span>scout4all</span></div>
<h1>Volleyball <em>scouting</em> &amp; statistics</h1>
<p>Record the events fast, designed for the keyboard. Statistics and analysis, during and after the match.</p>
<div class="chips"><span>Windows</span><span>macOS</span><span>Linux</span><span>Free &amp; open source</span></div>
<div class="shot"><img src="{shot}" alt=""></div>
</body>
</html>
"""


def chrome():
    for candidate in (os.environ.get("CHROME"),
                      "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
                      shutil.which("google-chrome"), shutil.which("chromium")):
        if candidate and Path(candidate).exists():
            return candidate
    sys.exit("generate_og_image: no Chrome: set CHROME")


def logo():
    """The ball of the site, inline (its fill set by the page)."""
    svg = LOGO.read_text()
    svg = re.sub(r"<\?xml[^>]*\?>", "", svg)
    return re.sub(r"<!--.*?-->", "", svg, flags=re.S).strip()


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--out", type=Path, default=OUT)
    parser.add_argument("--keep", action="store_true")
    args = parser.parse_args()
    work = Path(tempfile.mkdtemp(prefix="og-image-"))
    page = work / "og.html"
    page.write_text(PAGE.format(fonts=FONTS.as_uri(), shot=SHOT.as_uri(), logo=logo(),
                                surface=SURFACE, accent=ACCENT, w=SIZE[0], h=SIZE[1]))
    png = work / "og.png"
    subprocess.run([chrome(), "--headless=new", "--disable-gpu", "--hide-scrollbars",
                    "--force-device-scale-factor=1", "--allow-file-access-from-files",
                    f"--window-size={SIZE[0]},{SIZE[1]}", "--virtual-time-budget=3000",
                    f"--screenshot={png}", page.as_uri()],
                   check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    subprocess.run(["magick", str(png), "-crop", f"{SIZE[0]}x{SIZE[1]}+0+0", "+repage",
                    "-strip", "-quality", "88", str(args.out)], check=True)
    if args.keep:
        print(page)
    else:
        shutil.rmtree(work)
    print(f"preview in {args.out}")


if __name__ == "__main__":
    main()
