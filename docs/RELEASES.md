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
| Windows | installer `.exe`                  | coming next   |
| Android | signed `.apk`                     | coming next   |

## Steps

### 1. Set the new version (skip for the very first release, 0.1.0)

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

## Downloads from a private repository

While the repository is private, release files can only be downloaded by
someone signed in to GitHub with access to it (on the phone too: sign in to
github.com in the phone's browser first).
