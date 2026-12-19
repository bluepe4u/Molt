# Pip at dusk

![Pip waving](128.png) ![48 px](48.png) ![32 px](32.png) ![24 px](24.png) ![16 px](16.png)

[Pip’s vector master](pip.svg) uses the desktop mascot’s coral shell, split claws and raised right claw. One glint balances the wave. At 24–32 pixels, omit the glint, reflections and third leg pair; at 16, draw the face and open pincers on the pixel grid in [the generator](../../scripts/icons.py). Check both light and dark backgrounds at actual size before accepting changes.

## Regenerate from the repository root

On macOS with Python 3 and `iconutil`, in a disposable virtual environment:

```sh
python -m pip install Pillow==12.1.1 resvg-py==0.5.0
python scripts/icons.py
```

Commit the generated resources here and in `website/public` together. Neither Rust nor Astro runs the generator.

- The standalone window, sidebar, setup guide and About panel share `128.png`. Linux installs the numbered PNGs into the `hicolor` theme; Windows embeds `Molt.ico` (16–256 px) into the executable and installer.
- `Molt.icns` includes inset 1× and 2× Finder and Dock images. Let the installed Mac app use its bundle icon instead of replacing it at launch.
- The [website](../../website/README.md#tab-and-home-screen-icons) uses the vector master as `molt.svg` in the header and footer, matching 16/32 px PNGs, a 16–48 px `favicon.ico`, and an opaque, square 180 px touch icon. The system applies its own corner mask.
