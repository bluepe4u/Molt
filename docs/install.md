# Installing a Molt development build

These are **test artifacts**, not published releases. Use only builds from a trusted commit in [bluepe4u/Molt](https://github.com/bluepe4u/Molt). The Mac bundle has an ad-hoc integrity signature, not Developer ID or notarization. Windows and Debian packages are unsigned. Do not disable platform protections; if blocked, use the source build or wait for signed distribution.

## Obtain and verify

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
- **Windows x64:** run the inner `.exe` as your normal user. The default location is `%LOCALAPPDATA%\Programs\Molt`. Launch from Start. Run a newer installer over the same location to upgrade. Remove via Installed apps. If Setup or the uninstaller can't replace or remove Molt, finish any running work and quit Molt if it's open. Close any other program using the file, then choose **Retry**. Choose **Cancel** at this prompt to leave the installation unchanged. If Setup says the program is read-only, choose **Remove the read-only attribute and try again** to upgrade. Windows PowerShell and ConPTY are needed for Terminal; the desktop uses OpenGL.
- **Linux x86-64:** on the Ubuntu version used for the build, run `sudo apt install ./<package>.deb` with the actual filename. Repeat with the newer package to upgrade. Remove with `sudo apt remove molt-desktop`. This is not a portable Linux binary. Use a graphical session with OpenGL, X11 or Wayland and a working desktop portal backend. `bash` is required for Terminal.

Molt resumes your last chat or opens in **Chat only** without a folder. To work in a project, use **Open folder** (⌘O / Ctrl+O) or pass a trusted folder as the first terminal argument. Canceling the picker leaves your current chat open.

Open a diff without any account. Git workbench actions need Git 2.31+. For ChatGPT, open **Settings → Models → ChatGPT plan → Check sign-in → Continue with ChatGPT**. No CLI is required. Use a provider API key for Claude or install Ollama and `curl` for local models. The plan and direct API routes require the native OS credential store, including an unlocked Secret Service on Linux. No provider, credential or model is bundled. Removing the app leaves the profile, worktrees and OS entries untouched. Sign out of the plan and remove saved direct API keys in Settings before uninstalling if desired. Deleting a profile also deletes its recovery data.

## Building packages

From a checkout with Rust, Python 3.11+ and the native tools, run `python3 scripts/package.py` (Windows: `py -3 scripts/package.py`). Use Command Line Tools on macOS, `dpkg-deb` on Linux or Inno Setup 6 on Windows. Outputs are in `dist/<host triple>/`.

Each package includes `THIRD-PARTY-NOTICES.txt`, the license texts of the libraries inside Molt, beside Molt's own license and the font notices. Packaging stops if that file doesn't match `Cargo.lock` or the active Rust version, which has to be the one named in the file. After changing locked dependencies or the pinned Rust toolchain, run `cargo fetch --locked` and `python3 scripts/notices.py`, review the notices and commit the regenerated file.

A local build may be dirty; only a clean source commit identifies an exact source revision. This does not tag, publish, sign as a publisher or enable updates.
