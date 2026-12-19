"""Regenerate the checked-in Pip family. Maintainers only: see assets/icons/README.md."""
from io import BytesIO
from pathlib import Path
import subprocess
import tempfile

from PIL import Image, ImageColor
from resvg_py import svg_to_bytes

ROOT = Path(__file__).resolve().parents[1]
ICONS = ROOT / 'assets/icons'
WEB = ROOT / 'website/public'

# A 14-pixel sprite fits both a 16 px tab and the inset 16 px Finder icon.
# Keep one whole pixel of sky between the tips of each claw.
SPRITE = (
    '.............o',
    'o..........o.o',
    'o.o.oo..oo.oro',
    'oro.ww..ww.rrr',
    'rrrwkwoowkw.r.',
    '.r.wkwoowkw.r.',
    '.rroooooooorr.',
    '..rookookoor..',
    '.rroookkooorr.',
    'r..rrrrrrrr..r',
    '..rr......rr..',
)


def pip(size, *, touch=False):
    # Render curves above the target resolution before filtering onto the pixel grid.
    style = ''
    if touch:
        style = '#bleed { display:inline } #edge { display:none }'
    elif size <= 16:
        style = '.detail, #pip { display:none }'
    elif size <= 32:
        style = '.detail { display:none } #smile { stroke-width:4 } #legs { stroke-width:5 }'
    if size <= 48:
        # Hold the rim near half a physical pixel, even on a dark tab strip.
        style += f' #edge {{ stroke:#928aa7; stroke-width:{80 / size:.2f} }}'
    png = svg_to_bytes(svg_path=str(ICONS / 'pip.svg'), style_sheet=style,
                       width=min(2048, size * 4), skip_system_fonts=True)
    image = Image.open(BytesIO(png)).resize((size, size), Image.Resampling.LANCZOS)
    if size <= 16:
        colors = {'o': '#ff8961', 'r': '#ff593b', 'w': '#fff9ec', 'k': '#26192a'}
        dx, dy = (size - len(SPRITE[0])) // 2, (size - len(SPRITE)) // 2
        for y, row in enumerate(SPRITE):
            for x, c in enumerate(row):
                if c != '.':
                    image.putpixel((x + dx, y + dy), ImageColor.getrgb(colors[c]))
    return image


def mac_icon():
    # iconutil includes the 1x Finder representations omitted by Pillow's ICNS writer.
    with tempfile.TemporaryDirectory() as tmp:
        folder = Path(tmp) / 'Molt.iconset'
        folder.mkdir()
        for points in (16, 32, 128, 256, 512):
            for scale in (1, 2):
                size = points * scale
                inset = 1 if size == 16 else round(size * .1)
                canvas = Image.new('RGBA', (size, size))
                canvas.alpha_composite(pip(size - 2 * inset), (inset, inset))
                suffix = '@2x' if scale == 2 else ''
                canvas.save(folder / f'icon_{points}x{points}{suffix}.png')
        subprocess.run(['iconutil', '-c', 'icns', folder, '-o', ICONS / 'Molt.icns'], check=True)


def main():
    icons = {s: pip(s) for s in (16, 24, 32, 48, 64, 128, 256, 512)}
    for size, image in icons.items():
        image.save(ICONS / f'{size}.png', optimize=True)
    for path, largest in [(ICONS / 'Molt.ico', 256), (WEB / 'favicon.ico', 48)]:
        frames = [im for s, im in icons.items() if s <= largest]
        frames[-1].save(path, sizes=[im.size for im in frames], append_images=frames[:-1])
    (WEB / 'molt.svg').write_bytes((ICONS / 'pip.svg').read_bytes())
    for size in (16, 32):
        (WEB / f'favicon-{size}.png').write_bytes((ICONS / f'{size}.png').read_bytes())
    pip(180, touch=True).convert('RGB').save(WEB / 'apple-touch-icon.png', optimize=True)
    mac_icon()


if __name__ == '__main__':
    main()
