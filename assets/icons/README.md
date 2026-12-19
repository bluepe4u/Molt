# Laptop Pip

![Pip at sunrise](128.png) ![48 px](48.png) ![32 px](32.png) ![24 px](24.png) ![16 px](16.png)

The [transparent master](../pip.png) is a 192 × 144 cutout from Molt’s [coastal illustration](../../website/public/coast.png), with the original eyes, laptop prompt and motion lines. Keep its padding: the sprite generator turns the raised claw inward for the seated pose and uses the original gesture for the review cue. Adjust the eye and shoulder coordinates in [the generator](../../scripts/icons.py) if the drawing moves.

## Regenerate from the repository root

On macOS with `iconutil` and a Python virtual environment:

```sh
python -m pip install Pillow==12.1.1
python scripts/icons.py
```

Commit `assets/pip-poses.png`, the generated icons here and the matching files in `website/public` together. Neither Rust nor Astro runs the generator.

- The [sprite sheet](../pip-poses.png) has four columns. Row one contains rest, left, right and blink. Rows two and three show Pip opening the laptop at startup, from closed to upright in reading order. The lid pivots around the base at y=130. Row four lifts the claw from the keyboard to the review pose. The last row contains the intact scallop, the first crack and two halves. The native UI rotates the halves independently and moves between cells of a cached texture. Check the welcome wave on both backgrounds and with reduced motion enabled.
- The standalone window, sidebar, setup guide and About panel use `128.png`. Linux installs numbered PNGs into `hicolor`. Windows embeds `Molt.ico` (16–256 px) in the executable and installer. `Molt.icns` includes inset 1× and 2× Finder and Dock images.
- The [website](../../website/README.md#tab-and-home-screen-icons) uses the 128 px tile as `molt.png`, matching 16/32 px PNGs, a 16–48 px `favicon.ico` and an opaque 180 px touch icon. Inspect the hand-drawn 16 px version and the corrected prompt at 24–32 px at actual size.
