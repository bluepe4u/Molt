# 0.8 development qualification

This is not a release sign-off. A source build, a CI artifact and a publisher-signed release are different things. Keep the exact revision with each result. What is left to do, in order, is in the [release checklist](releases/0.8.0-checklist.md).

## Public packaging gate (Pass 5)

**Required before distribution.** Record the reviewed commit, native CI run, platform and architecture, installed package digest, signature verification, screen-reader results and reviewer for each candidate. A skipped, failed or untested check blocks that system. Recheck replaced bytes; do not carry a pass across builds.

**0.8.0 is published for Apple silicon Macs only**, by Danil's decision of 27 December 2026. Before that decision, one missing system blocked all three. Windows and Linux builds stay development packages until each passes this gate on its own signed files. Their build, test and install jobs must still pass, because all three systems share the source.

See the [follow-up development checks and Freehand comparison](manual-tests/local-evidence.md) for additional test coverage and outstanding native/manual requirements.

### 20 December · local development check only

macOS 26.3.1 arm64, Rust 1.96.0, modified tree based on `2b82aa8a19d66aefff8638caec6aac14b09a3f68`. Local optimized **pre-packaging** executable SHA-256 `eef626a13947703e62f88250f2167c81ff12ee40d0bdd4143400222e9cf733b9`. Not a clean candidate, publisher signature or provenance record.

- Format, strict all-target Clippy, locked tests (297 including 152 desktop tests), locked optimized build, and locked headless exit (145 tests) passed locally. This includes six visual comparisons, not physical-display tests. AppKit literal review and native Deny passed at 2× on the separate fixture build. Nine offline package-policy tests passed with stubs.
- Local ad-hoc app staged twice in a disposable directory: verified payload and notices, signature consistency, visible desktop window, normal close and removal. Not the hosted-only installer job. No publisher identity, Gatekeeper or OS upgrade qualification.
- Separate interactive headless example during development: disposable loopback gateway, synthetic credential variable, temporary folders. Denial left the marker absent and ended after one inference. A new approved run wrote the expected marker and sent the end of a 50 kB log on the one follow-up. This is not an installed desktop or a hosted provider result.
- Targeted comparison with Freehand `42950cb`: checked runtime shell environment and log handling, refusal handling, session exports, draft recovery and retry. Not an exhaustive line-by-line parity audit. No live accounts, full manual matrix, physical keyboard/screen reader runs, Windows or Linux trials. **Distribution remains blocked** on the gates below.

### 19 December re-audit · distribution blocked

Local evidence only: uncommitted working tree based on `d533ba4`, macOS 26.3.1 arm64. The four local manifests under `dist` describe ad-hoc macOS builds of other revisions, not distribution candidates. No staged final artifacts, independent digests or publisher pins were provided. No installation, signing or release was performed.

| Native target | Development evidence from this run | Required on the final installed candidate |
| --- | --- | --- |
| macOS arm64 | AppKit literal review + Deny at 2× passed; six offline UI frames matched | Developer ID, notarization, provenance, install/upgrade/removal, physical displays, keyboard + VoiceOver |
| Windows x64 | Not run | Authenticode, provenance, install/upgrade/removal, physical displays, keyboard + Narrator or NVDA |
| Linux x64 | Not run | OpenPGP, provenance, install/upgrade/removal, physical displays, keyboard + Orca |

Record the clean commit, run URL, hashes, publisher identity, OS and assistive technology versions, reviewer, date and observations for each row. Keep a row open until the exact files for that system have passed.

### Offline regressions

Run `cargo test --locked --bin molt packaging_` for the visual and size matrix. Run `cargo test --locked --bin molt ui::tests::interaction` for keyboard, setup, disclosure and navigation regressions. Normal `cargo test --locked` includes them and the existing keyboard, focus, scaling, approval, contrast, scrolling and idle tests. They do not need a display, provider, user profile or real repository.

| Logical window | PNG scene, in dark and light |
| --- | --- |
| Minimum 810 × 580 | Fresh conversation, focused editor, offline setup choices |
| Standard 1280 × 840 | Models with no CLI, curl, server evidence or saved API profiles |
| Large 1920 × 1080 | 18 pt conversation, multiline draft and Activity |

The separate interaction matrix uses **all three sizes × both themes × (14 pt normal motion, 16 pt reduced, 18 pt reduced)**. It clicks through setup, checks missing-provider feedback and disabled listing, dismisses setup and types without changing the route or sending. Reduced motion also suppresses a requested mascot wave.

The six [PNG baselines](../tests/visual) sample egui's clipped triangles and textures at 1× with nearest filtering, the Mac window-button inset and reduced motion, omitting only the platform-specific New/Search modifier legends. This is a deterministic visual comparison, **not** a screenshot of the window server. Size differences, missing images or more than 32 pixels differing by over 4 in any channel fail the test. Compare `target/visual/` (CI: `molt-visual-<OS>`) with the checked-in frames. Inspect clipping, copy, contrast, focus and spacing before copying **only** intentionally changed PNGs into `tests/visual/` and rerunning. Never auto-accept CI output or substitute personal captures.

Both **Change default** and **Claude Code** at 810 × 580 and 1280 × 840 passed with absent and fixture CLIs. Missing: **Save preference only** stayed in Models; Send, Enter and direct submission started no job and preserved the draft. Found: applying the default returned focus to Message and enabled Send after typing. No inference was used. At 810 × 580 automatic collapse increased the composer card from 526 to 746 logical points. Tests also exercise explicit toggles, drawer restoration and keyboard disclosure of full names.

### Publisher-signed rehearsal

Normal pushes and PRs exercise native release-profile builds and disposable **development** installations. The macOS job also runs the AppKit review probe below. To test the final package use **Actions → Native builds → Run workflow** on upstream `main` at the candidate commit. This runs the native matrix first, then `staged`, which copies the signed files from an unpublished draft release, then `signed-smoke` on a new hosted Mac. There is no signing, release upload or publishing step. `staged` holds a token that can write, because GitHub shows a draft to no other; it runs no project code.

1. Independently review the source and [build origin](install.md#verify-github-build-provenance). The publisher signs outside this workflow, on their own computer: for macOS with [`sign-macos.py`](../scripts/sign-macos.py), as the [release checklist](releases/0.8.0-checklist.md#signing-on-macos) shows. Attach its three files to the unpublished draft release: the package named by [release policy](versioning.md), `build.json` in the [package builder](../scripts/package.py) format and `SHA256SUMS`. For another system record the **post-signing** executable digest and `signing` value below. Regenerate sums over final package then metadata (lowercase SHA-256, two spaces, basename and LF per line).
2. Set the trusted repository variable below independently of the downloaded files. Supply the draft's tag and the independently approved SHA-256 digest of the final `SHA256SUMS` file as dispatch inputs. Do not copy identity pins from an unverified download. The run covers macOS only. The checks for Windows and Linux exist in `test-package.py --signed`; before either is published, add its row to the workflow and give its files in the draft names of their own, because `build.json` and `SHA256SUMS` would collide. Neither a signing certificate's private key nor an account is required by the jobs.

| Host | `signing` and trusted variable | Additional requirements |
| --- | --- | --- |
| macOS | `developer-id` · `MOLT_APPLE_TEAM_ID` | Developer ID Application for Molt’s bundle identifier, stapled notarization ticket and Gatekeeper acceptance. Verify each extraction before launch. |
| Windows | `authenticode` · `MOLT_WINDOWS_CERT_SHA256` | SHA-256 of the DER leaf certificate. Timestamped, valid Authenticode on **both** installer and installed `molt.exe`. |
| Linux | `openpgp` · `MOLT_LINUX_KEYRING_SHA256` | Include `publisher.gpg` (binary public keyring containing only the approved release key, pinned by file SHA-256) and `SHA256SUMS.sig` (detached OpenPGP signature). `gpgv` verifies the exact sums before apt runs. |

3. Require a successful `signed-smoke` job for every system being published, with the approved revision and hashes. It verifies the manifest and installed payload, reinstalls, launches with a fresh temporary profile, closes, uninstalls and checks the prior profile marker. Windows UI Automation and Linux AT-SPI must expose Message and three first-run buttons on the installed desktop. Linux also checks real X11 typing and shortcut isolation. macOS checks a visible installed window and clean quit; its separate native review probe uses a disposable build. Missing signing material, display support or accessibility services are **not** passes. `python3 scripts/test-signed-package.py` and `python3 scripts/test-sign-macos.py` test policy with stubs only.
4. Complete the manual gates below on every system being published, including actual screen-reader navigation (VoiceOver, Narrator/NVDA and Orca), quarantine/SmartScreen, multi-display and previous-version upgrade checks. Same-version replacement is not upgrade evidence. Record final provenance separately: push attestations of development files never attest changed signed bytes.

## Build origin

The [offline verifier suite](../scripts/test-verify-package.py) tests the expected CLI policy and failure cases with a stub. A separate real GitHub CLI check against the unprivileged `3b3d0f2` QA archive passed both file hashes but failed closed when GitHub returned no attestation. Positive verification of a protected distribution candidate is still pending. Never use the download itself to determine the expected revision.

See [the matched hosted results](performance.md#08-macos-qualification--separate-from-07-results) for the specific published revision measured.

## macOS accessibility

On an Apple Silicon M2 Pro with macOS 26.3.1, the working desktop passed the AppKit review test at a native **2×** backing scale. This tested the actual accessibility hierarchy of a window in a disposable development build, not speech output. It found the prompt, `/bin/bash` and 17-second limit, the canonical folder, the literal string `echo '**literal**'`, and distinct Run once and Deny buttons. It pressed **only Deny** through the native accessibility action. The session ended with `Command denied.`, no job launched and the temporary project remained empty.

Reproduce from the repository root with Command Line Tools, Python 3, Rust dependencies already cached and an interactive desktop:

```sh
cargo test --locked --bin molt native_scale_changes
python3 scripts/access-macos.py
```

The Python driver copies source and bundled assets into a temporary build, injects a synthetic pending review, and links a test-only Objective-C observer. It opens only its own window, uses a temporary home and project, and does not require system-wide Accessibility permission or a model account. Neither fixture is linked into distributed builds.

The offline test moves one egui context through 1× → 1.25× → 1.5× → 2× → 1× at 810 × 580 logical points. Both appearances exercise the welcome actions, setup controls and Escape dismissal with reduced motion and the maximum conversation font setting. Review checks cover literal AccessKit values, control visibility, focus remaining on Deny, and cancellation without execution. Simulated scaling is not a physical multi-display test.

## Manual gates still open

- On each platform before it is published, with its screen reader enabled by the tester, navigate a fresh profile by keyboard. Verify the names, roles and reading order of setup, Settings, the editor and review actions. Confirm that only masked text is spoken for a synthetic key. Use a synthetic command in an empty project. Verify that Enter outside a focused action does not approve; F6 selects Deny, Escape dismisses, and no grant survives reopening.
- Use Tab and Shift+Tab for the two setup paths above. Check the announced missing-tool state, **Save preference only**, disabled Send, rescan and return focus. Toggle the sidebar with Command/Ctrl+B, check the spoken full project and branch names and ensure the text caret returns to the draft. Check that Direct API and gateway labels remain identifiable after typing. Cancel key deletion and paid verification without saving, deleting, signing in or sending anything.
- Move the installed app between physical Retina and non-Retina displays. Try the smallest supported window, both appearances and maximum text size. Check clipping, scroll reachability, focus rings and icon fidelity. Repeat with reduced motion enabled.
- Verify publisher identity, notarization, quarantine launch and replacement with a signed candidate once certificates are available. Do not disable Gatekeeper. Verify [build provenance](install.md#verify-github-build-provenance) using a trusted commit before installation. The local verifier tests use a stub, not a live attestation.
- Separate platform sign-off: [Windows #2](https://github.com/bluepe4u/Molt/issues/2) and [Linux #3](https://github.com/bluepe4u/Molt/issues/3). Live API qualification remains [#1](https://github.com/bluepe4u/Molt/issues/1).
