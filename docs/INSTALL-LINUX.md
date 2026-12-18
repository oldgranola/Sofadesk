# Installing SofaDesk on Linux Mint, Ubuntu or Debian

SofaDesk comes as one installer file, `sofadesk_<version>_amd64.deb`. It is
built on Ubuntu 22.04, so it works on Linux Mint 21.x (21.3 included),
Linux Mint 22.x, Ubuntu 22.04 and newer, and Debian 12 and newer (64-bit PCs).

It installs:

- the **SofaDesk** window, with an entry in the menu (Accessories or Internet),
- `sofadeskd`, the background service on its own (the window already runs it,
  so most people never need this),
- `sofadesk`, the command-line tool,
- `sofadesk-start-at-login`, to start SofaDesk when you log in (off by default).

## 1. Get the installer

From a pull request or from the **Linux installer** run on GitHub: open the
**Checks** tab (or **Actions** > **Linux installer** > the latest run), scroll
to **Artifacts**, and download **sofadesk-deb**. It arrives as a zip file in
Downloads.

## 2. Install it

Unzip it if needed (double-click the zip, or `unzip sofadesk-deb.zip`), then:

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

The file appears in `target/deb/`. A file built on a newer system (for
example Mint 22) may not install on Mint 21, so the official one is built on
Ubuntu 22.04 by GitHub Actions.
