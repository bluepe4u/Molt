# Installing Molt

## Apple Silicon Mac · 0.8.0

Download `molt-v0.8.0-aarch64-apple-darwin.zip`, `build.json` and `SHA256SUMS` from the [GitHub release](https://github.com/bluepe4u/Molt/releases/tag/v0.8.0) into a new folder. In that folder run `shasum -a 256 -c SHA256SUMS`. Both files must pass. Extract the ZIP and run `spctl --assess --type execute --verbose=4 Molt.app`. Expect **accepted** and **Notarized Developer ID**. Do not bypass a macOS warning.

Quit Molt before replacing it. Back up `~/.molt` if upgrading, then move the entire `Molt.app` into Applications using Finder. Replace rather than merge app contents. Open Molt and choose a project. To uninstall, remove just the app; projects and your profile stay in place.

## Development packages only

These are **test artifacts**, not published releases. Use only builds from a trusted commit in [bluepe4u/Molt](https://github.com/bluepe4u/Molt). The Mac bundle has an ad-hoc integrity signature, not Developer ID or notarization. Windows and Debian packages are unsigned. Do not disable platform protections; if blocked, use the source build or wait for signed distribution.

## Obtain and verify a development package

Download the native CI artifact for the right host, extract the outer Actions archive and open its directory. Compare `build.json` with the exact run's commit, OS, architecture and version. Require `dirty: false` for CI. The file records the toolchain, lockfile digest, executable digest and signing state. Verify **both** files below before installing. A checksum supplied alongside an artifact detects corruption, not a malicious publisher; these are not cryptographic provenance attestations.

- macOS: `shasum -a 256 -c SHA256SUMS`
- Linux: `sha256sum -c SHA256SUMS`
- Windows PowerShell:

  ```powershell
  Get-Content SHA256SUMS | ForEach-Object {
      if ($_ -notmatch '^([0-9a-f]{64})  ([A-Za-z0-9._-]+)$') { throw 'Bad checksum line' }
      if ((Get-FileHash -LiteralPath $Matches[2] -Algorithm SHA256).Hash -ne $Matches[1]) { throw 'Checksum mismatch' }
  }
  ```

## Verify GitHub build provenance

For a **new upstream `main` build after the provenance job is deployed**, require a successful `provenance` job in addition to the native build and installation jobs. Extract only the outer Actions archive. Use a trusted checkout of this repository, Python 3.11+ and a recent [GitHub CLI](https://cli.github.com/). Obtain the full 40-character commit independently from the reviewed commit on `main`, not the downloaded `build.json`.

```sh
python3 scripts/verify-package.py /path/to/inner-package FULL_COMMIT_SHA
```

Use the actual `.zip`, `.deb` or `.exe` path. Keep `build.json` and `SHA256SUMS` beside it. The verifier checks the package name, clean source revision and exact checksums, then runs `gh attestation verify` on **each of the three files**. It requires a GitHub-hosted runner, repository `bluepe4u/Molt`, workflow `.github/workflows/ci.yml`, ref `refs/heads/main` and the supplied revision. The verification uses GitHub's attestation service. Branch previews, local builds and older packages do not acquire provenance retroactively. Missing attestations, an unavailable verifier or any mismatch mean **not verified**. Do not run a package that failed verification.

This establishes build origin, not a security audit, Apple notarization, Authenticode identity or a published release. The attesting job has no source checkout and never runs package code. Public distribution still needs platform signing, approved release policy and an end-to-end rehearsal with the final artifacts. If signing changes the bytes, produce checksums and attest the **final** package, not the earlier preview.

## Install, replace or remove

Quit Molt before replacing or removing it. Stop active work first; closing a job cannot undo writes. Back up the entire private `.molt` directory under your home folder (`%USERPROFILE%` on Windows), including any recovery journals. 0.8 reads the same schema 1 as 0.7. Never downgrade by editing a schema number. Restore a backup with Molt closed. Keep backups private: transcripts and drafts are plaintext.

- **macOS, Apple Silicon:** extract the inner zip, then move `Molt.app` into `~/Applications`. Replace the bundle for upgrades. Trash only the bundle to uninstall. The package builder can also run on an Intel Mac, but Intel is not in the CI matrix.
- **Windows x64:** run the inner `.exe` as your normal user. The default location is `%LOCALAPPDATA%\Programs\Molt`. Launch from Start. Run a newer installer over the same location to upgrade. Remove via Installed apps. Windows PowerShell and ConPTY are needed for Terminal; the desktop uses OpenGL.
- **Linux x86-64:** on the Ubuntu version used for the build, run `sudo apt install ./<package>.deb` with the actual filename. Repeat with the newer package to upgrade. Remove with `sudo apt remove molt-desktop`. This is not a portable Linux binary. Use a graphical session with OpenGL, X11 or Wayland and a working desktop portal backend. `bash` is required for Terminal.

From a GUI launcher, choose a trusted project or cancel to exit. From a terminal pass the project folder as the first argument. Open a diff without any account. Git workbench actions need Git 2.31+. For ChatGPT install the official Codex CLI and open **Settings → Models → Codex / ChatGPT → Check sign-in**. Install Claude Code separately for a Claude subscription, or Ollama and `curl` for local models. Direct API use requires the OS credential store, including an unlocked Secret Service on Linux. No provider, credential or model is bundled. Removing the application leaves projects, worktrees, the private profile and OS credentials untouched. Use the official CLI to manage subscription sign-in and Molt’s Direct API settings to remove saved API keys if desired. Deleting a profile also deletes its recovery data.

## Building packages

From a checkout with Rust, Python 3.11+ and the native tools, run `python3 scripts/package.py` (Windows: `py -3 scripts/package.py`). Use Command Line Tools on macOS, `dpkg-deb` on Linux or Inno Setup 6 on Windows. Outputs are in `dist/<host triple>/`. A local build may be dirty; only a clean source commit identifies an exact source revision. This does not tag, publish, sign as a publisher or enable updates.
