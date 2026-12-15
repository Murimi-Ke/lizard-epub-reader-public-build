# Android release guide

How to produce a signed Lizard build for Google Play. Run commands from `lizard-epub-reader/`
unless noted. App ID: `com.imirum.lizard_epub_reader` (permanent once uploaded).

## 1. Create the upload key (once)

Play App Signing: Google keeps the key that signs what users install; you keep an **upload
key** that proves uploads come from you. If the upload key is lost, Google can reset it.

Keep the keystore **outside the repo** and its passwords in a password manager. Never commit
either, and never paste the passwords into chats, tickets or scripts.

```bash
mkdir -p ~/.android-keys && chmod 700 ~/.android-keys
```

```bash
keytool -genkeypair -v -keystore ~/.android-keys/lizard-upload.jks -alias lizard-upload -keyalg RSA -keysize 4096 -validity 10000
```

`keytool` asks for the passwords and your name details interactively. Then record the
fingerprint (Play shows it back to you when you register the key):

```bash
keytool -list -v -keystore ~/.android-keys/lizard-upload.jks -alias lizard-upload | grep SHA256
```

Back up `~/.android-keys/lizard-upload.jks` somewhere safe and offline (encrypted).

## 2. Point the build at the key

Create `src-tauri/gen/android/keystore.properties` (git-ignored) with your own values:

```
storeFile=/home/<you>/.android-keys/lizard-upload.jks
storePassword=<from your password manager>
keyAlias=lizard-upload
keyPassword=<from your password manager>
```

```bash
chmod 600 src-tauri/gen/android/keystore.properties
```

Without this file, release builds are signed with the local **debug** key: fine for testing
on your own phone, but Play rejects them.

## 3. Version every upload

Play needs a higher `versionCode` for every upload. It is derived from `version` in
`src-tauri/tauri.conf.json` (e.g. `0.1.0` → 1000, `0.1.1` → 1001, `0.2.0` → 2000).
Bump `version` before each upload and note the change in `progress.md`.

## 4. Refresh licence notices

If any npm or Cargo dependency changed:

```bash
node tools/gen-licenses.mjs
```

Check the output for new licences that aren't permissive (the build ships them to users).

## 5. Build

```bash
npx tauri android build --aab
```

Output: `src-tauri/gen/android/app/build/outputs/bundle/universalRelease/app-universal-release.aab`.
For a test APK on your own phone instead: `npx tauri android build --apk`.

Checks before uploading:

```bash
$ANDROID_HOME/build-tools/37.0.0/zipalign -c -P 16 -v 4 src-tauri/gen/android/app/build/outputs/apk/universal/release/app-universal-release.apk | tail -1
```

(16 KB page alignment; should say `Verification successful`.)

### Build the Play bundle in CI

No Android SDK on your machine? Build the signed bundle in GitHub Actions instead:
[`.github/workflows/android-aab.yml`](../.github/workflows/android-aab.yml) runs only on demand
(**Actions → Android AAB (Play) → Run workflow**, usually on `prod`) and builds all four ABIs.

It signs with the **Play upload key** from step 1, read from these repository secrets (separate
from the CI test key in §8). Without them the run fails rather than producing a bundle Play would reject.

| Secret | Value |
|---|---|
| `PLAY_UPLOAD_KEYSTORE_BASE64` | output of `base64 -w0 ~/.android-keys/lizard-upload.jks` |
| `PLAY_UPLOAD_KEYSTORE_PASSWORD` | the keystore password |
| `PLAY_UPLOAD_KEY_ALIAS` | `lizard-upload` |
| `PLAY_UPLOAD_KEY_PASSWORD` | the key password |

Paste the values straight into GitHub, never into chats or files. If the upload key ever leaks,
ask Google to reset it (Play Console → Test and release → App integrity), and replace the secrets.

The run prints the signing certificate's SHA-256: check it matches the fingerprint from step 1.
Download `lizard-<version>-<commit>.aab` from the run's **Artifacts** (kept 7 days).

## 6. Play Console answers (as of this build)

| Item | Answer |
|---|---|
| Ads | No ads |
| Data safety | No data collected, no data shared. Data stays on device; users can delete it by uninstalling. |
| Permissions | `INTERNET` only, required by the Tauri framework's internal page ↔ app channel (`ipc.localhost`). Lizard makes no network requests (enforced by its Content Security Policy). |
| Backups | Android Auto Backup is disabled; users back up with Lizard's own Backup feature. |
| Target audience | Adults / general; not designed for children |
| Content rating | Reference/reading app; user supplies their own books |
| Privacy policy | Public URL required (see the plan: GitHub Pages) |
| Source code | GPL-3.0; the repository must be public before the first public release |

The store listing's full description must end with the artwork credit:
"Leaf illustration by Icons 8 Ouch! (icons8.com)".

Store screenshots must use public-domain books only (e.g. `samples/Alices Adventures in
Wonderland.epub`), never commercial titles.

## 7. Testing tracks (personal developer account)

1. **Internal testing:** upload the first AAB, install from Play on your own phone.
2. **Closed testing (alpha):** at least 12 testers opted in for 14 consecutive days before
   production access can be requested (check the current numbers in Play Console help).
3. **Open testing (beta):** optional public opt-in, then apply for production.

## 8. CI builds (GitHub Actions)

[`.github/workflows/android-apk.yml`](../.github/workflows/android-apk.yml) builds a release APK (arm64) on every push to the `mobile` branch, and on demand from any branch (**Actions → Android APK → Run workflow**). Docs-only changes (`*.md`, `docs/`) don't trigger a build.

**Get the APK:** open the run under **Actions** and download `lizard-<commit>.apk` from **Artifacts** (kept 7 days; you need to be signed in to GitHub). The download is a zip with the APK inside.

**Signing.** Without secrets, each run signs with a throwaway debug key, so a new build won't install over the previous one (uninstall first, which deletes the app's data). To keep upgrades working, give CI its own **test key**, not the Play upload key, so that a leaked CI secret can't be used to publish:

```bash
keytool -genkeypair -v -keystore ~/keys/lizard-ci-test.jks -alias lizard-ci -keyalg RSA -keysize 4096 -validity 10000
```

Then add these under **Settings → Secrets and variables → Actions → New repository secret**:

| Secret | Value |
|---|---|
| `ANDROID_KEYSTORE_BASE64` | output of `base64 -w0 ~/keys/lizard-ci-test.jks` |
| `ANDROID_KEYSTORE_PASSWORD` | the keystore password |
| `ANDROID_KEY_ALIAS` | `lizard-ci` |
| `ANDROID_KEY_PASSWORD` | the key password |

Keep the `.jks` file outside the repository, and paste the values straight into GitHub rather than into chats or files. The workflow writes the keystore to the runner's temp folder, never logs it, and deletes it after the build.

APKs signed with the CI test key, a local build and Play all have different signatures: switching between them needs an uninstall.
