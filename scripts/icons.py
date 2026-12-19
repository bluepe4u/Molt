"""Regenerate Pip's checked-in icons and animation strip. See assets/icons/README.md."""
from pathlib import Path
import subprocess
import tempfile

from PIL import Image, ImageColor, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parents[1]
ICONS = ROOT / 'assets/icons'
WEB = ROOT / 'website/public'
PIP = Image.open(ROOT / 'assets/pip.png').convert('RGBA')

# At 16 px (14 px inside Finder's margin), draw the eyes and terminal by hand.
MINI = (
    '..............',
    '....dd..dd....',
    '...dooddood...',
    '.ddokroorkod..',
    'doorkroorkord.',
    '.drrrroorrrrd.',
    'dddddrrrroorde',
    'dllllldrrdrdre',
    '.dlwlldereedre',
    '.dllwllld.d.d.',
    '.dlwlwwld.d...',
    '..ddddddd.....',
)


def pincer(angle, width=52):
    # Rotate only the colored pincer, not the tip of a motion tick, the
    # outline of Pip's back or the first row of the wrist. Ink the silhouette
    # at its final resolution so the diagonal edges stay continuous.
    claw = PIP.crop((132, 25, 184, 80))
    ImageDraw.Draw(claw).polygon([(0, 34), (12, 50), (12, 55), (0, 55)], 0)
    # The dark ink is the only opaque color with a low red channel.
    claw.putalpha(claw.getchannel('R').point(lambda r: 255 if r > 49 else 0))
    claw = claw.resize((width, round(width * 55 / 52)), Image.Resampling.NEAREST)
    claw = claw.rotate(angle, expand=True)
    ink = Image.new('RGBA', claw.size, '#311e2a')
    ink.putalpha(claw.getchannel('A').filter(ImageFilter.MaxFilter(5)))
    ink.alpha_composite(claw)
    return ink


def without_arm():
    pose = PIP.copy()
    draw = ImageDraw.Draw(pose)
    draw.polygon([(132, 0), (192, 0), (192, 96), (142, 96), (142, 79), (132, 62)], 0)
    return pose


def lowered_claw(x=110, y=105, angle=100, width=39):
    pose = without_arm()
    claw = pincer(angle, width)
    pose.alpha_composite(claw, (x - claw.width // 2, y - claw.height // 2))
    return pose


def raised_claw(angle):
    # Assemble the inked claw and forearm first. Swing both from the shoulder
    # behind the shell, so the wrist never slides or opens up during the wave.
    arm = Image.new('RGBA', PIP.size)
    arm.paste(PIP.crop((141, 80, 167, 97)), (141, 80))
    ImageDraw.Draw(arm).ellipse((145, 75, 163, 82), '#311e2a')
    arm.alpha_composite(pincer(0), (134, 25))
    pose = arm.rotate(angle, center=(141, 90))
    pose.alpha_composite(without_arm())
    draw = ImageDraw.Draw(pose)
    x = 160 - round(0.65 * angle)
    draw.line((x + 13, 20, x + 19, 10), '#311e2a', 2)
    draw.line((x + 19, 25, x + 26, 18), '#311e2a', 2)
    return pose


def at_keyboard(pose):
    # Let the near claw rest just above the lid rather than mirroring the wave.
    pose = pose.copy()
    pose.paste(0, (13, 50, 57, 80))
    pose.alpha_composite(PIP.crop((14, 52, 57, 67)), (14, 65))
    return pose


def shell_poses():
    # Pixel scallop: each rib fans out from the hinge, with a stepped rim,
    # warm backlight and a sliver of pearl along the sunlit side.
    shell = Image.new('RGBA', (96, 72))
    draw = ImageDraw.Draw(shell)
    ink = '#311e2a'
    draw.polygon([(13, 32), (47, 18), (82, 32), (72, 50), (71, 61), (25, 61), (24, 50)], ink)
    draw.polygon([(28, 47), (68, 47), (69, 58), (27, 58)], '#bb3331')
    ribs = [(-39, 31, 8), (39, 31, 8), (-31, 21, 9), (31, 21, 9),
            (-17, 14, 10), (17, 14, 10), (0, 11, 11)]
    for dx, y, r in ribs:
        x = 48 + dx
        # The far ribs sit in shadow below the crest.
        outer = abs(dx) >= 31
        for inset, tip, color in [(0, 63, ink), (2, 60, '#bb3331'), (3, 55, '#ff5530'),
                                  (4, 43, '#ff8043'), (5, 31, '#ffbd75')]:
            if tip < y or (outer and inset == 5):
                continue
            left, right = x - r + inset, x + r - inset
            bottom = 48 + round(dx * .21)
            draw.polygon([(left, y), (right, y), (bottom + 5 - inset, tip),
                          (bottom - 5 + inset, tip)], color)
            draw.ellipse((left, y - r + inset, right, y + r - inset), color)
        draw.arc((x-r+3, y-r+3, x+r-3, y+r-3), 196, 278, '#fff2b9', 2)
    draw.polygon([(35, 57), (48, 52), (61, 57), (59, 63), (52, 67), (44, 67), (37, 63)], ink)
    draw.polygon([(38, 58), (48, 55), (58, 58), (55, 63), (41, 63)], '#df3729')
    draw.line([(40, 58), (48, 55), (54, 57)], '#ffbd75', 2)
    for x, y in [(19, 36), (32, 28), (61, 22), (73, 33), (51, 30)]:
        draw.rectangle((x, y, x+1, y+1), '#ffedab')

    def cell(sprite):
        frame = Image.new('RGBA', PIP.size)
        frame.paste(sprite, (48, 36))
        return frame

    yield cell(shell)
    crack = [(51, 0), (43, 16), (51, 23), (44, 34), (52, 43), (45, 51), (50, 67)]
    draw.line(crack[:4], ink, 4, joint='curve')
    draw.line(crack[:4], '#ffe195', 2)
    draw.line([(51, 23), (57, 21), (59, 24)], ink, 2)
    yield cell(shell)
    draw.line(crack, ink, 5, joint='curve')
    draw.line(crack, '#ffda9b', 3, joint='curve')
    draw.line(crack, '#fff9eb', 1)
    left = Image.new('L', shell.size)
    ImageDraw.Draw(left).polygon([(0, 0), *crack, (50, 71), (0, 71)], 255)
    for side in (left, left.point(lambda p: 255 - p)):
        half = Image.new('RGBA', shell.size)
        half.paste(shell, mask=side)
        yield cell(half)


def landscape(size, dark=False):
    # Work on Pip's pixel grid, including the stepped horizon and distant clouds.
    small = size <= 32
    sky = Image.new('RGBA', (192, 192), '#202337' if dark else '#fff8e9')
    draw = ImageDraw.Draw(sky)
    draw.rectangle((0, 115, 191, 191), '#34334f' if dark else '#ffefd2')
    draw.ellipse((12, 16, 179, 183), '#65618c' if dark else '#ffda9b')
    if not small:
        for x, y, length in [(0, 86, 32), (2, 84, 16), (148, 39, 43), (160, 37, 22),
                             (0, 131, 42), (145, 133, 49), (157, 131, 37)]:
            draw.rectangle((x, y, x + length, y + 1), '#414061' if dark else '#fff8e9')
        for x, y, c in [(43, 53, '#e45c35'), (115, 38, '#fff8e9'), (157, 149, '#e45c35')]:
            star = '#ffda9b' if dark else c
            draw.rectangle((x - 1, y - 4, x, y + 4), star)
            draw.rectangle((x - 4, y - 1, x + 4, y), star)
        draw.ellipse((19, 151, 154, 163), '#242338' if dark else '#d89c64')
    # Center the smaller, seated silhouette over the horizon.
    seated = at_keyboard(lowered_claw()).crop((6, 40, 164, 138))
    sky.alpha_composite(seated.resize((180, 112), Image.Resampling.NEAREST), (6, 47))
    return sky


def pip(size, *, touch=False, dark=False):
    if size <= 16:
        image = Image.new('RGBA', (size, size), '#ffda9b')
        palette = {'d': '#311e2a', 'o': '#ff8043', 'r': '#ff5530', 'e': '#c72924',
                   'k': '#181927', 'l': '#3b4057', 'w': '#fff9eb'}
        for y, row in enumerate(MINI):
            for x, color in enumerate(row):
                if color != '.':
                    image.putpixel((x + (size - 14) // 2, y + (size - 12) // 2), ImageColor.getrgb(palette[color]))
    else:
        # Preserve stepped pixels in large icons; area-filter only below source size.
        mode = Image.Resampling.NEAREST if size >= 192 else Image.Resampling.LANCZOS
        image = landscape(size, dark).resize((size, size), mode)
        if size <= 32:
            # Restore the single-pixel prompt and catchlights lost to downsampling.
            draw = ImageDraw.Draw(image)
            x, y = round(size * .29), round(size * .65)
            draw.rectangle((x - 2, y - 2, x + 4, y + 2), '#32364b')
            for dx, dy in [(-1, -1), (0, 0), (-1, 1), (1, 1), (2, 1)]:
                draw.point((x + dx, y + dy), '#fff8e9')
            for eye in (80, 121):
                draw.point((int(eye * size / 192), int(72 * size / 192)), '#fff8e9')
    if not touch:
        mask = Image.new('L', (size * 4, size * 4))
        ImageDraw.Draw(mask).rounded_rectangle((0, 0, mask.width - 1, mask.height - 1), size * .9, 255)
        image.putalpha(mask.resize(image.size, Image.Resampling.BOX))
    return image


def opening_poses():
    # The master is already open. Paint in the shell hidden by the lid, keeping
    # the base, far claw and legs anchored in all the startup frames.
    body = lowered_claw()
    draw = ImageDraw.Draw(body)
    draw.rectangle((0, 50, 56, 79), 0)
    shell = Image.new('RGBA', PIP.size)
    shading = ImageDraw.Draw(shell)
    for inset, bottom, color in [(0, 124, '#311e2a'), (3, 120, '#a3292b'),
                                  (4, 116, '#df3729'), (5, 111, '#ff5530')]:
        shading.ellipse((39 + inset, 67, 143, bottom), color)

    # The lid is the leftmost object on each scanline. Its navy outline
    # separates it from the shell and the silver base at the hinge.
    lid = PIP.crop((10, 80, 94, 130))
    for y in range(lid.height):
        edge = max(x for x in range(lid.width) if lid.getpixel((x, y))[:3] == (24, 25, 39))
        lid.paste(0, (edge + 1, y, lid.width, y + 1))
        line = (10, y + 80, 11 + edge, y + 81)
        body.paste(shell.crop(line), line)
    draw.rounded_rectangle((22, 125, 112, 133), 4, '#181927')
    draw.rectangle((27, 127, 107, 129), '#626079')

    # Project the lid from the same hinge (y=130) at each angle. The near
    # claw follows the leading edge, passing behind Pip's eye as it rises.
    claw = PIP.crop((14, 52, 57, 80))
    for top, left in [(121, 39), (119, 39), (114, 38), (106, 36),
                      (97, 32), (89, 26), (83, 19), (80, 13)]:
        pose = body.copy()
        pose.alpha_composite(claw, (left + 4, top - claw.height + max(0, 93 - top)))
        pose.alpha_composite(body.crop((57, 50, 90, 80)), (57, 50))
        height = 130 - top
        face = lid.transform((114, height), Image.Transform.AFFINE,
                             (1, (left - 10) / height, -left, 0, 50 / height, 0))
        pose.alpha_composite(face, (0, top))
        yield pose


def wave_poses():
    yield at_keyboard(lowered_claw())
    for angle in (7, -5, 0):
        pose = raised_claw(angle)
        if not angle:
            draw = ImageDraw.Draw(pose)
            for x in (72, 108):
                draw.ellipse((x - 8, 52, x + 8, 76), '#ff5530')
                draw.line([(x - 7, 66), (x - 3, 69), (x + 3, 69), (x + 7, 66)], '#181927', 3)
        yield at_keyboard(pose)


def arm_lift():
    return [lowered_claw(128, 100, 75, 41), lowered_claw(142, 94, 48, 44),
            lowered_claw(156, 78, 25, 47), raised_claw(0)]


def coast():
    # Pip's original cutout starts at (452, 36). Restore the arc of the sun
    # behind the raised claw and its motion ticks, leaving the birds intact.
    scene = Image.open(ROOT / 'assets/coast.png').convert('RGB')
    sky = Image.new('RGB', scene.size, '#fff8e9')
    ImageDraw.Draw(sky).ellipse((463, 34, 635, 206), '#ffda9b')
    # Include the cropped tick and the little patch of cloud inside the pincer.
    mask = PIP.getchannel('A').crop((132, 0, 192, 97))
    draw = ImageDraw.Draw(mask)
    draw.rectangle((52, 18, 53, 20), 255)
    draw.rectangle((5, 38, 37, 52), 255)
    scene.paste(sky.crop((584, 36, 644, 133)), (584, 36), mask)

    def frame(pose):
        image = scene.copy()
        claw = pose.crop((84, 0, 192, 132))
        image.paste(claw, (536, 36), claw)
        return image

    rest, inward, outward, _ = wave_poses()
    low, mid, high, raised = arm_lift()
    poses, durations = zip(
        (rest, 420), (low, 55), (mid, 55), (high, 55),
        (raised, 65), (inward, 100), (raised, 60), (outward, 110),
        (raised, 60), (inward, 95), (raised, 65),
        (high, 60), (mid, 60), (low, 60), (rest, 100),
    )
    still, *wave = map(frame, poses)
    # Keep scene files under src so Astro fingerprints them on each art change.
    scenes = ROOT / 'website/src/assets'
    still.save(scenes / 'coast.png', optimize=True)
    # APNG stores only changed rectangles. One play, ending on the still.
    still.save(scenes / 'coast-wave.png', save_all=True, append_images=wave, loop=1,
               duration=durations)


def animation():
    # Four cells per row. The last two rows hold the arm lift and scallop.
    lift = arm_lift()
    poses = [*wave_poses(), *opening_poses(), *map(at_keyboard, lift), *shell_poses()]
    sheet = Image.new('RGBA', (PIP.width * 4, PIP.height * 5))
    for frame, pose in enumerate(poses):
        # A thin warm keyline keeps the laptop visible on dark backgrounds.
        outline = Image.new('RGBA', pose.size, '#ffda9b')
        outline.putalpha(pose.getchannel('A').filter(ImageFilter.MaxFilter(3)))
        outline.alpha_composite(pose)
        sheet.paste(outline, (PIP.width * (frame % 4), PIP.height * (frame // 4)))
    sheet.save(ROOT / 'assets/pip-poses.png', optimize=True)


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
    pip(128, dark=True).save(ROOT / 'assets/pip-dusk.png', optimize=True)
    for path, largest in [(ICONS / 'Molt.ico', 256), (WEB / 'favicon.ico', 48)]:
        frames = [im for s, im in icons.items() if s <= largest]
        frames[-1].save(path, sizes=[im.size for im in frames], append_images=frames[:-1])
    animation()
    coast()
    (WEB / 'molt.png').write_bytes((ICONS / '128.png').read_bytes())
    for size in (16, 32):
        (WEB / f'favicon-{size}.png').write_bytes((ICONS / f'{size}.png').read_bytes())
    pip(180, touch=True).convert('RGB').save(WEB / 'apple-touch-icon.png', optimize=True)
    mac_icon()


if __name__ == '__main__':
    main()
