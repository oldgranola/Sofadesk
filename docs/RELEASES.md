# Making a release

An official release is a page on the repository's **Releases** page
(https://github.com/oldgranola/sofadesk/releases) with the installers attached.
It is made by the **Release** workflow (`.github/workflows/release.yml`) when a
version tag such as `v0.2.0` is pushed.

The test builds on every pull request and every change to main keep working
as before; they are separate from releases.

## What a release contains

| System  | File                              | Status        |
|---------|-----------------------------------|---------------|
| Linux   | `sofadesk_<version>-1_amd64.deb`  | ready         |
| Windows | `SofaDesk-Setup-<version>.exe`    | ready         |
| Android | `SofaDesk-<version>.apk`          | ready (needs the key secrets below) |

## Steps

### 1. Set the new version

The version lives in one place: `version = "..."` under `[workspace.package]`
in `Cargo.toml`. Changing it also needs `Cargo.lock` refreshed, so do it on a
branch and merge it like any other change (or ask Claude for a
"prepare release 0.2.0" PR):

```
cd ~/Projects/sofadesk && git checkout main && git pull && git checkout -b release-0.2.0 && sed -i '0,/^version = ".*"/s//version = "0.2.0"/' Cargo.toml && cargo update -w && git commit -am "Release 0.2.0" && git push -u origin release-0.2.0
```

Then merge that branch into main.

### 2. Tag main and push the tag

The tag must be `v` plus the version in `Cargo.toml`, or the workflow stops
with an error and publishes nothing.

```
cd ~/Projects/sofadesk && git checkout main && git pull && git tag -a v0.2.0 -m "SofaDesk 0.2.0" && git push origin v0.2.0
```

### 3. Wait for the build

Open the **Actions** tab > **Release**. When it is green (about 10 to 15
minutes), the new release is on the Releases page and marked "Latest".

## If something goes wrong

- **"Tag does not match Cargo.toml version":** delete the tag, fix the
  version or the tag name, and push again:
  `git tag -d v0.2.0 && git push origin :refs/tags/v0.2.0`
- **A build step failed:** fix it on a branch, merge, then delete and re-push
  the tag as above. If a release page was already created, delete it on the
  Releases page first.

## The Android release key

Official APKs are signed with a private release key. Android only installs an
update if it is signed with the same key as the installed app, so **if the key
is lost, the app can never be updated again, only uninstalled and installed
fresh.** Keep a backup copy offline (USB stick, password manager).

- Key file: `sofadesk-release.p12` (PKCS12), alias `sofadesk`, owner
  "John Marken", valid until 2054.
- The Release workflow reads it from four repository secrets
  (Settings > Secrets and variables > Actions):
  `ANDROID_KEYSTORE_BASE64` (the key file in base64, one line),
  `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS` (`sofadesk`),
  `ANDROID_KEY_PASSWORD` (same as the keystore password).
- Without them, a tag release stops with an error, and pull request checks
  build an unsigned APK only.
- To make the base64 line again from the key file:
  `base64 -w0 sofadesk-release.p12`

The version code of a release comes from the version: 0.2.0 is 2000, 1.4.3 is
1004003. It always goes up with the version, so each release is an update.

## Updating the phone app

Download the new APK from the Releases page on the phone (signed in to
GitHub) and tap it. Or use the free **Obtainium** app, which watches the
Releases page and offers updates: add the app with the URL
`https://github.com/oldgranola/sofadesk`, and, while the repository is
private, a GitHub personal access token (fine-grained, read-only access to
this repository's Contents) in Obtainium's GitHub settings.

## Updating SofaDesk on Linux

`sofadesk-update` (in the .deb since 0.1.1) installs the newest release from
the command line. Setup and GitHub access: docs/INSTALL-LINUX.md, "Updating
from the command line". Release .debs are `<version>-1`; test builds are
`<version>~testN`, which apt always sorts below the release.

## Downloads from a private repository

While the repository is private, release files can only be downloaded by
someone signed in to GitHub with access to it (on the phone too: sign in to
github.com in the phone's browser first).
