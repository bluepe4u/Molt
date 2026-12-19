# Molt website

Static Astro site for the [Molt harness](../README.md), separate from the Rust build. The architecture comparison uses the [reviewed Freehand revision](https://github.com/microsoft/FreeHand/tree/f0e2395f46d07c3b55b51c285fd200db9df9979c). The demo renders fixed examples without running scripts, reading projects or contacting providers.

## Harbor walkthrough

`#demo` starts at `#explore` (inspect Harbor’s staged retry fix). Continue to `#repeat` (review the same test twice) and `#context` (edit the working transcript). Each chapter is also a standalone example. Opening Context directly starts from the fixed, successful sample turns, not the visitor’s decisions in other chapters. No decisions persist.

`src/harbor.ts` supplies both the simulated reviews and the earlier transcript in `ContextMap.astro`. Each earlier turn contains a question, two command/output pairs and an answer. The example removes those eight command/output entries from the model’s working copy only. Counts exclude the current turn, and are **not** token counts. The simulation assumes a successful edit and follow-up, as described in the [harness contract](../docs/implementation.md#independent-harness-before-streaming). Before/After only switches snapshots. Keep all commands literal, selectable and inert.

## Welcome wave

The sunset hero plays one short wave on arrival without JavaScript. With reduced motion, the browser loads only the still. Regenerate both images using the [desktop artwork generator](../assets/icons/README.md).

## Tab and home-screen icons

Use the [desktop icon source and export instructions](../assets/icons/README.md) for the favicon and Apple touch icon. The generator also copies the 128 px tile to `public/molt.png` for the header and footer. After building with `BASE_PATH=/Molt/`, run `BASE_PATH=/Molt/ npx playwright test -g 'tab and home screen'` to check the subdirectory links.

## Desktop captures

The gallery shows the [0.7 development workbench at 4e833cc](https://github.com/bluepe4u/Molt/tree/4e833cc096c4ef01ed313d646051406bba6c6727), not the older README image. It uses a synthetic conversation and a staged diff from a disposable Rust project. No model or approved command is involved.

For a refresh, render the native `Molt::show` in test mode with personal storage disabled, bundled fonts, dark theme, 16 pt chat and 3 physical pixels per point. Use the actual egui/Glow output, not a scaled screenshot. Export lossless WebP files to `src/assets/` before resizing for display. Current frames and crops in logical points (left, top, width, height):

| View | Window | Crop |
| --- | --- | --- |
| Overview | 1440 × 900 | Entire frame |
| Projects | 1440 × 900 | 0, 204, 264, 440 |
| Git diff | 1440 × 900 | 836, 0, 604, 676 |
| Review | 810 × 580 | 11, 293, 448, 252 |

Check the panel edges and captions, update the version and source link in `Desktop.astro`, then run the browser tests. The gallery uses each file’s intrinsic aspect ratio and links to the original pixels.

### Walkthrough and size evidence

`#walkthrough` starts with the gallery. The 40-second silent film is an edited sequence of native captures with close-ups and an illustrative pointer, not a live session or timing measurement. It follows one test review, not the two runs in the interactive example. Render the review, settled reply, expanded command, Settings → Context and Inspect input states using offline model and shell replies. Never dispatch the test job or record a real workspace. The context inspector shows six entries before edits. Return to the expanded command in the last shot.

Export `public/harbor.mp4` (H.264, fast start) and `public/harbor.webm` (VP9) at 1600 × 1000, 24 fps, 4:2:0. Keep `src/assets/harbor.vtt` in sync: simple English cues without markup or IDs, separated by blank lines. `Walkthrough.astro` uses the same cues for the static transcript, the high-contrast strip below the inline player and the native fullscreen track. Check all cues after seeking, including on narrow phones. Check that captions avoid the focal area and the two media files are not requested before play.

The size is **not** measured from the instrumented test renderer. On 2026-12-19 a clean export of the same 4e833cc revision on macOS 26.3.1 arm64 (Rust 1.99.0) built with `cargo build --release --locked --offline`. The stripped `target/release/molt` file length from `stat -f %z target/release/molt` was 8,943,856 bytes (8.53 MiB). This excludes external programs and models. No CPU or memory measurement was performed. Keep the [measurement record](../docs/performance.md), gallery, video and source link aligned; setup builds the default branch instead.

## Provider guide

`#providers` shows setup instructions for a subscription CLI, local Ollama, direct HTTPS or a loopback gateway. Selection only switches local panels. Never accept credentials, perform connection tests or initiate sign-in here. Keep instructions consistent with the default branch’s [model setup](https://github.com/bluepe4u/Molt#connect-a-model). Without JavaScript, all four paths remain readable.

## Local development

Use Node.js 24 LTS and npm. From the repository root:

```sh
cd website
npm ci
npm run dev
```

Open the local URL printed by Astro. `npm run build` creates `website/dist/`; `npm run preview` serves that build locally.

## Checks

From `website/`, install the Chromium test browser once and run the browser suite:

```sh
npx playwright install chromium --only-shell
npm test
```

The tests build the site and serve it on `127.0.0.1:4387`. They cover mobile navigation to the demo, panel selection, opt-in video playback, captions, platform guidance, clipboard contents, command wrapping, each demo decision and reset. Before publishing, also check the copied commands against the [quick start](../README.md#quick-start), the full-size screenshot link and the [binary-size measurement](../docs/performance.md). The copy button needs HTTPS or localhost; the commands are always selectable.

## Production: Cloudflare Pages

[moltharness.dev](https://moltharness.dev/) is published from `bluepe4u/Molt` through the Cloudflare Pages GitHub integration (project `moltharness-web`). Production tracks `main`; use a branch for previews. The project root is `website`, the build command is `npm run build` and the output directory is `dist`. Use Node 24 and `SITE_URL=https://moltharness.dev`. Watch `website/*` from the repository root. [Pages uses a single wildcard](https://developers.cloudflare.com/pages/configuration/build-watch-paths/) to include nested directories. No API key, deployment token or manual ZIP upload is needed.

Only the exact production hostname `moltharness-web.pages.dev` redirects to `https://moltharness.dev/` (Cloudflare Bulk Redirect, 301, preserve path and query, no subdomains). Branch and deployment previews stay accessible. The homepage declares the official URL as canonical even in preview builds. Cloudflare Web Analytics is configured on the official domain, not in the static site.

Run `npm test` from `website/` before publishing. Check the Pages build for the expected Git commit and verify the inline architecture icons, captions and context demo at the custom domain. Keep the DNS record attached to the Git-connected project. If a website push fails to start a build, check that the GitHub **Cloudflare Workers and Pages** installation still includes `bluepe4u/Molt` under selected repositories. A successful initial clone alone does not verify push delivery.

To check phone playback, seek to 00:19 in the deployed walkthrough. The caption should describe the passing test even with the `.vtt` request blocked. The inline player buffers the small clip on demand so seeking works on hosts that ignore HTTP range requests. Fullscreen playback still uses the native WebVTT track.

## Static hosting

Set `SITE_URL` to the public origin when building so sharing metadata uses absolute URLs. For a subdirectory, also use the same `BASE_PATH` at build and preview time. For example, replace the origin below with the actual host:

```sh
SITE_URL=https://example.org BASE_PATH=/Molt/ npm run build
BASE_PATH=/Molt/ npm run preview
```

Publish only the contents of `dist/`. No Node.js server is needed. The site bundles Geist and Geist Mono locally via Fontsource ([SIL Open Font License](public/fonts-OFL.txt)). The logo, coast, Pip illustrations, diagram icons and share card are original artwork for Molt. See the repository [license](../LICENSE) and [credits](../README.md#credit-and-license).
