# Installing SofaDesk on Linux Mint, Ubuntu or Debian

SofaDesk comes as one installer file, `sofadesk_<version>-1_amd64.deb`. It is
built on Ubuntu 22.04, so it works on Linux Mint 21.x (21.3 included),
Linux Mint 22.x, Ubuntu 22.04 and newer, and Debian 12 and newer (64-bit PCs).

It installs:

- the **SofaDesk** window, with an entry in the menu (Accessories or Internet),
- `sofadeskd`, the background service on its own (the window already runs it,
  so most people never need this),
- `sofadesk`, the command-line tool,
- `sofadesk-start-at-login`, to start SofaDesk when you log in (off by default),
- `sofadesk-update`, to update SofaDesk from the command line.

## 1. Get the installer

Official versions: download the `.deb` from the
[Releases page](https://github.com/oldgranola/sofadesk/releases) (sign in to
GitHub first while the repository is private).

Test builds: from a pull request or from the **Linux installer** run on
GitHub, open the **Checks** tab (or **Actions** > **Linux installer** > the
latest run), scroll to **Artifacts**, and download **sofadesk-deb**. It
arrives as a zip file in Downloads; unzip it (double-click, or
`unzip sofadesk-deb.zip`). Test builds are numbered like `0.1.1~test57`, which
apt always counts as older than the `0.1.1-1` release.

## 2. Install it

```
cd ~/Downloads && sudo apt install ./sofadesk_*.deb
```

`apt` asks for your password and fetches anything missing. Installing a newer
file the same way updates SofaDesk and keeps your pairings (they are stored in
your home folder, not in the package).

If you installed SofaDesk earlier with `cargo install`, remove that copy so the
menu shows only one SofaDesk:

```
rm -f ~/.local/share/applications/sofadesk.desktop ~/.cargo/bin/sofadesk-desktop
```

## Updating from the command line

```
sofadesk-update
```

It checks the newest release on GitHub, and if it is newer than what you have,
downloads it and installs it with apt (asking for your password). Pairings
are kept. If SofaDesk is running, it closes the old copy after installing and
starts the new one. `sofadesk-update --check` only checks.

If SofaDesk ever says **"SofaDesk is already running"**, an older copy is
still open (for example after installing a .deb by double-clicking it).
Close it, or run `pkill -f sofadesk-desktop`, then open SofaDesk again.

**GitHub access (needed while the repository is private).** One of these, once:

- If you use the GitHub command `gh` and are signed in (`gh auth login`),
  nothing else is needed.
- Otherwise save a read-only token:
  1. Open https://github.com/settings/personal-access-tokens/new
  2. Name: `sofadesk-update`. Expiration: your choice (up to a year; make a
     new one when it runs out).
  3. Repository access: **Only select repositories** > `oldgranola/sofadesk`.
  4. Permissions > Repository permissions > **Contents: Read-only**.
  5. Click **Generate token** and copy it.
  6. Run `sofadesk-update --set-token` and paste it. It is saved in
     `~/.config/sofadesk/github-token`, readable only by you.

## 3. Start it

Open the menu and type **SofaDesk**, or run `sofadesk-desktop` in a terminal.

## Start at login (optional)

```
sofadesk-start-at-login on
```

To turn it off again: `sofadesk-start-at-login off`. Once it is on, it also
appears in Mint's **Startup Applications**, where you can switch it off too.

## Uninstall

```
sudo apt remove sofadesk
```

Your pairings and received files stay in your home folder.

## Building the installer yourself

On a PC with Rust installed, from the repository folder:

```
cd ~/Projects/sofadesk && packaging/linux/build-deb.sh
```

The file appears in `target/deb/` (version `<version>~local`). A file built on a newer system (for
example Mint 22) may not install on Mint 21, so the official one is built on
Ubuntu 22.04 by GitHub Actions.
