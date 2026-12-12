"""Generate the shared ZipWiz app and website icons from the same artwork."""
from pathlib import Path
from PIL import Image, ImageDraw

SIZE = 1024
target = Path(__file__).resolve().parents[1] / "site" / "assets"
target.mkdir(parents=True, exist_ok=True)
image = Image.new("RGBA", (SIZE, SIZE))
draw = ImageDraw.Draw(image)
draw.rounded_rectangle((24, 24, 1000, 1000), radius=222, fill="#0e1a20", outline="#376961", width=16)
draw.rounded_rectangle((100, 100, 924, 924), radius=164, outline="#264d4b", width=5)
draw.rounded_rectangle((246, 297, 778, 776), radius=64, fill="#238072")
draw.rounded_rectangle((246, 242, 778, 715), radius=64, fill="#57dcca")
draw.rounded_rectangle((292, 291, 734, 662), radius=31, fill="#329e93")
draw.rectangle((300, 410, 728, 531), fill="#14383b")
for left in (329, 401, 473, 545, 617):
    draw.rounded_rectangle((left, 451, left + 47, 489), radius=9, fill="#57dcca")
draw.rounded_rectangle((647, 435, 734, 505), radius=14, fill="#d2fbf4")
draw.rounded_rectangle((666, 454, 715, 486), radius=5, fill="#14383b")
image.resize((256, 256), Image.Resampling.LANCZOS).save(target / "zipwiz.png", optimize=True)
image.save(target / "zipwiz.ico", sizes=[(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)])
image.save(target / "zipwiz.icns")

