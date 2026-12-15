# Desktop builds

[`.github/workflows/desktop.yml`](../.github/workflows/desktop.yml) builds Lizard for Linux, Windows and macOS on every push to the `desktop` branch, and on demand from any branch (**Actions → Desktop → Run workflow**). Docs-only changes (`*.md`, `docs/`) don't trigger a build.

## Get the installers

Open the run under **Actions** and download from **Artifacts** (kept 30 days; you need to be signed in to GitHub). Each download is a zip:

| Artifact | Contains | Install |
|---|---|---|
| `lizard-Linux-<commit>` | `.deb`, `.rpm`, `.AppImage` | `sudo apt install ./Lizard_*.deb`, or `chmod +x` the AppImage and run it |
| `lizard-Windows-<commit>` | `.msi`, `*-setup.exe` | run either installer |
| `lizard-macOS-<commit>` | `.dmg` (Apple silicon) | open the dmg and drag Lizard to Applications |

## Unsigned builds

The builds aren't code-signed, so the first launch warns:

- **Windows:** SmartScreen shows "Windows protected your PC". Choose **More info → Run anyway** on a personal PC. Managed PCs with Smart App Control or similar policies may block unsigned apps outright; follow your organisation's policy and don't try to get around it.
- **macOS:** Gatekeeper says the app can't be checked. Control-click Lizard in Applications, choose **Open**, then **Open** again.
- **Linux:** no warning.

Signing (a Windows code-signing certificate, an Apple Developer ID with notarisation) would remove these warnings. Add it before sharing builds widely.

## Build locally

From `lizard-epub-reader/`, run `npm install` and then `npm run tauri build`. Installers are written to `src-tauri/target/release/bundle/`.
