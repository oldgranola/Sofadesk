# Going public checklist

What was checked before making the SofaDesk repository public, and the steps
that have to be done by hand on GitHub.

## Already checked (December 2026)

- [x] **License chosen:** MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`),
      copyright John Marken. Every Rust part declares it in `Cargo.toml`.
- [x] **Rust libraries:** all use licenses that fit MIT OR Apache-2.0. The
      "License check" job in the Tests workflow keeps checking this
      (`deny.toml`, see docs/DEVELOPMENT.md).
- [x] **Android libraries:** AndroidX, Jetpack Compose and Kotlin coroutines
      are Apache-2.0; JNA is Apache-2.0 OR LGPL (Apache-2.0 used).
- [x] **No KDE Connect code:** KDE Connect is GPL. The Android app was
      compared line by line with the KDE Connect fork; only standard Android
      boilerplate (imports, manifest permissions) matches. Only the button
      layout and behaviour are modeled on it.
- [x] **No secrets in the git history:** all commits on all branches were
      scanned with gitleaks; nothing found.
- [x] **Test signing key:** `android/app/debug.keystore` is committed on
      purpose. Its password is the public default `android`, so it is only for
      test APKs. Official Android releases must use a separate private key
      that is never committed.
- [x] **Commit email:** older commits show the author's personal email.
      Decision: leave them as they are; new commits use the GitHub private
      address (step 1 below).
- [x] **Name:** a web search found no other app called "SofaDesk" (similar
      names exist: "Sofa" remote for macOS and Linux, "SofaDeck", "Sofdesk").
      This was not a formal trademark search.

## Steps to do by hand

1. **Use your GitHub private email for new commits.**
   - On GitHub: profile picture > **Settings** > **Emails**. Tick **Keep my
     email addresses private** and **Block command line pushes that expose my
     email**.
   - In a terminal on each PC you commit from:
     `git config --global user.email "10489686+oldgranola@users.noreply.github.com"`
2. **Merge this checklist pull request** so the license is in place first.
3. **Change the visibility:** repository > **Settings** > **General** > scroll
   to **Danger Zone** > **Change repository visibility** > **Public**.
4. **Turn on private security reports** (needed for SECURITY.md to work):
   **Settings** > **Advanced Security** (called **Code security** on some
   accounts) > **Private vulnerability reporting** > **Enable**.
5. **Turn on free security helpers** on the same page: **Secret
   Protection / secret scanning** with **Push protection**, and
   **Dependabot alerts**.
6. **Optional, protect `main`:** **Settings** > **Branches** (or **Rules**) >
   add a rule for `main` that requires the Tests workflow to pass.
7. **Design overview link:** the README links to a Claude Doc that only you
   can open. Either share it publicly or remove the link.

## Later, for releases (optional)

- **Windows:** unsigned installers show "Windows protected your PC"; people
  can still click **More info** > **Run anyway**. Free code signing for open
  source projects exists (for example SignPath Foundation).
- **Android:** keep a backup of the release signing key. If it is lost, new
  versions cannot install over old ones.
- **Linux:** nothing needed.
