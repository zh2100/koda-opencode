"""Build the desktop PNG and macOS icon assets from the high-resolution master.

Run on macOS with: uv run --with pillow python build.py

The transparent margin is cropped from the master before resizing, so the
visible mark fills each square icon canvas at every platform size.
Windows' ICO container is generated separately by the packaging workflow.
"""
import os, subprocess, tempfile
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
ART = Image.open(os.path.join(HERE, "icon-master-1254.png")).convert("RGBA")
if ART.getbbox():
    ART = ART.crop(ART.getbbox())


def resample_filter():
    return getattr(Image, "Resampling", Image).LANCZOS


def render(s):
    return ART.resize((s, s), resample_filter())


slots = {"16x16": 16, "16x16@2x": 32, "32x32": 32, "32x32@2x": 64, "128x128": 128, "128x128@2x": 256,
         "256x256": 256, "256x256@2x": 512, "512x512": 512, "512x512@2x": 1024}
with tempfile.TemporaryDirectory() as t:
    d = os.path.join(t, "icon.iconset")
    os.mkdir(d)
    for name, s in slots.items():
        render(s).save(os.path.join(d, f"icon_{name}.png"))
    subprocess.run(["iconutil", "-c", "icns", d, "-o", os.path.join(HERE, "..", "icon.icns")], check=True)
render(1024).save(os.path.join(HERE, "icon-1024.png"))
linux_dir = os.path.join(HERE, "linux")
os.makedirs(linux_dir, exist_ok=True)
for s in (16, 22, 24, 32, 48, 64, 128, 256):
    ART.resize((s, s), resample_filter()).save(os.path.join(linux_dir, f"{s}.png"), optimize=True)
