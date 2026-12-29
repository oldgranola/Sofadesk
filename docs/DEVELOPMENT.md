# Development guide

## Build and test

Needs Rust 1.92 or newer (install from https://rustup.rs).

```
cargo build
cargo test
cargo clippy --all-targets
cargo fmt
```

## Trying SofaDesk on your PC

Build the command-line tool once (from the repository folder):

```
cargo build --release
```

This makes three programs in `target/release/`:

- `sofadesk-desktop`: the SofaDesk window (see "The desktop window" below).
- `sofadeskd`: the same PC service in a terminal. Run it on the PC to be controlled. It asks you
  to approve pairing, then lets paired devices move the mouse, press keys,
  type and open links, and saves files they send in `~/Downloads/SofaDesk`
  (or the folders chosen on the window's Settings tab; `--downloads <folder>`
  overrides the main one). Add `--dry-run` to print input
  instead of doing it.
- `sofadesk`: the command-line tool. Main commands:

| Command | What it does |
| --- | --- |
| `sofadesk id` | Show this device's name and ID |
| `sofadesk find` | List devices on the network and paired devices |
| `sofadesk pair <name or IP>` | Pair with a device (both show a 6-digit code) |
| `sofadesk ping <name or IP>` | Check the connection |
| `sofadesk devices` | List paired devices |
| `sofadesk unpair <name>` | Forget a paired device |
| `sofadesk send <files...>` | Send files; the PC saves them in `~/Downloads/SofaDesk` |
| `sofadesk buttons` | List the default remote buttons |
| `sofadesk press <button>` | Press a default button, e.g. `lens`, `zoom-in`, `next-tab` |
| `sofadesk key <shortcut>` | Press a shortcut, e.g. `alt+super+8` or `f11` |
| `sofadesk type "<text>"` | Type text |
| `sofadesk click [left\|middle\|right] [--double]` | Click |
| `sofadesk move <dx> <dy>` | Move the pointer by pixels |
| `sofadesk scroll <steps>` | Scroll (negative = up) |
| `sofadesk open <url>` | Open a web link in the PC's browser |

With more than one paired device, add `--to <name>` to the sending commands.

To act as a second device on the same computer, add
`--config-dir /tmp/sofadesk-test --name Test` to the command.

Network ports: UDP 47020 (encrypted connections) and UDP 47021 (search).
mDNS uses UDP 5353. If a firewall is on (`sudo ufw status`), allow them with
`sudo ufw allow 47020:47021/udp`.

Remote mouse and keyboard work on X11, and on Wayland on Linux Mint 27
(Cinnamon). Other Wayland desktops have not been tested.

## Lens and zoom buttons

The phone's **Lens**, **Zoom in** and **Zoom out** buttons control the
desktop's screen magnifier directly. No custom keyboard shortcut or script
is needed.

- **Lens** turns the magnifier on and off. If the zoom is at 1x (normal size,
  the Cinnamon default), turning it on also raises the zoom to 1.5x, because at
  1x nothing would look different. A higher zoom stays as it is.
- **Zoom in** / **Zoom out** change the magnification in steps of 0.5x,
  from 1x to 10x. They do not turn the lens on by themselves.
- On Cinnamon (Linux Mint) and GNOME this works through the desktop's own
  settings (`gsettings`). You can watch it with
  `gsettings get org.cinnamon.desktop.a11y.magnifier mag-factor`.
- On other desktops, and if the settings can't be changed, SofaDesk falls
  back to the old shortcuts (Alt+Super+8 for Lens, Alt+Super+= and
  Alt+Super+- for zoom).

An old Alt+Super+8 custom shortcut from the KDE Connect setup does no harm
but is no longer needed. On Windows, see "SofaDesk on Windows" below.

In version 0.1.4 and earlier, Lens has no visible effect while the zoom is at
1x. Press **Zoom in** on the phone once, or open System Settings >
Accessibility > Visual tab, turn the zoom toggle on, and raise the zoom to 1.5
or more.

## The desktop window

`sofadesk-desktop` is the easiest way to run SofaDesk on the PC. It runs the
same service as `sofadeskd` inside a window, so no terminal is needed:

- The top shows this PC's name and where received files go, with an **Open
  downloads folder** button. Below it are the tabs, and a "Connected: ..."
  line that names the connected devices on every tab:
- **Devices:** paired and nearby devices in one list. **Search** looks for
  PCs and phones running SofaDesk (type an IP address if one isn't found).
  Each row has the buttons that fit: **Pair** (shows the 6-digit code here
  and asks the other device), **Connect** (to a paired PC), **Remote** and
  **Send** (once connected), and **Forget** (asks first). A phone can be
  found while the SofaDesk app is open on it, and connects by itself when
  the app is open.
- **Remote:** controls another connected PC: the phone's buttons (Back,
  Forward, Esc, F11, Lens, zoom, tab buttons...), a touchpad area (drag to
  move, click, right-click, mouse wheel to scroll) and a typing box (a web
  link opens in that PC's browser instead).
- **Send:** choose a connected device. **Add files...** (the desktop's own
  file picker: any folder, mounted drive or network share; Ctrl or Shift
  picks several) or dragging files onto the window puts them on a **Files to
  send** list. If the file window never appears, **Stop waiting** brings the
  button back. On the list, remove any with the cross, then **Send N files**. While
  sending it shows "File 2 of 5" with a bar for the file and one for the
  batch, then "Waiting for (device) to confirm it arrived". When the batch
  ends, a banner under the tabs (on every tab) says how many arrived and
  names any that did not; it stays until closed. Also **Send text**
  (arrives as a text file) or **Open link** (PCs only). Below is a list of
  what was sent and received. A file arriving on this PC shows a bar under
  the tabs.
- **Activity:** everything that happened, newest first.
- **Settings:** where received files are saved: the main folder, an optional
  **Sort by type** (pictures, videos, music and documents each to their own
  folder; anything else to the main folder) and an optional **Separate
  folder for each device**. Changes apply to the next file and are kept in
  `save-folders.json` in the settings folder (`sofadeskd` uses it too).
- If a PC you connected to with **Connect** drops by itself, the window
  reconnects once.
- Pairing requests from other devices appear as a popup with the code and
  **Accept** / **Decline**, whatever tab is showing.

Closing the window stops SofaDesk. Run either the window or `sofadeskd`, not
both: they use the same network ports.

To try it from the repository folder:

```
cd ~/Projects/sofadesk && cargo run --release -p sofadesk-desktop
```

### Adding it to the Mint menu

This installs the program into `~/.cargo/bin` and adds **SofaDesk** to the
menu (under Accessories or Internet):

```
cd ~/Projects/sofadesk && cargo install --path crates/desktop && mkdir -p ~/.local/share/applications && sed "s|@BIN@|$HOME/.cargo/bin/sofadesk-desktop|" crates/desktop/sofadesk.desktop > ~/.local/share/applications/sofadesk.desktop
```

Run the same command again after merging a new version to update it.

### Starting it at login (optional)

```
mkdir -p ~/.config/autostart && cp ~/.local/share/applications/sofadesk.desktop ~/.config/autostart/
```

To stop starting it at login:

```
rm ~/.config/autostart/sofadesk.desktop
```

## SofaDesk on Windows

Windows 11 is the target; Windows 10 works too. Official versions come as an
installer on the [Releases page](https://github.com/oldgranola/sofadesk/releases).
GitHub also builds a test installer for every pull request (the "Windows"
workflow, `.github/workflows/windows.yml`), after running the lint and tests
on Windows. The installer recipe is `packaging/windows/sofadesk.iss`
(Inno Setup), built by `packaging/windows/build-installer.ps1`.

1. Download `SofaDesk-Setup-<version>.exe` from the Releases page, or for a
   test build: pull request > **Checks** > **Windows** > **Summary** >
   **sofadesk-windows-installer** under Artifacts (it arrives as a zip; open
   it and take out the .exe).
2. Run it. "Windows protected your PC": click **More info**, then
   **Run anyway** (the installer is not code-signed yet). Windows then asks
   for permission to make changes: click **Yes**.
3. Optional ticks: a desktop icon, and "Start SofaDesk when I sign in".
   The installer also adds the firewall rule (private networks) so the phone
   can find the PC, a Start menu entry, and an uninstaller in
   Settings > Apps.
4. Pair the phone as on Linux. Received files go to `Downloads\SofaDesk`
   unless changed in the Settings tab.

**Updating:** run the newer installer. It closes SofaDesk if it is running,
replaces the program, and keeps pairings and settings (they live in
`%APPDATA%\sofadesk`, which uninstalling also leaves in place).

**Lens and zoom on Windows** use Windows' built-in Magnifier, with no
AutoHotkey or PowerToys:

- **Lens** opens Magnifier, or closes it if it is open (Windows+Esc).
- **Zoom in / Zoom out** while Magnifier is open press Windows+Plus /
  Windows+Minus. While it is closed they change the zoom it opens with
  (Magnifier's own setting), so zoom never opens the lens by itself.
- Magnifier's full-screen view follows the mouse pointer, including when the
  phone moves it. Its step size is Magnifier's own setting (Settings >
  Accessibility > Magnifier > Zoom increment).

## The Android app

The app's screens are Kotlin (Jetpack Compose) in `android/`. Everything else
(finding PCs, pairing, sending input) is the Rust core, packaged by
`crates/mobile` and called through UniFFI. See `android/README.md`.

### Official app and test app

- **SofaDesk** (app id `app.sofadesk`): the official app, from the
  [Releases page](https://github.com/oldgranola/sofadesk/releases), signed
  with the private release key (see docs/RELEASES.md). A newer release
  installs over it as an update.
- **SofaDesk Test** (app id `app.sofadesk.test`): the test APK built for every
  pull request. It is a separate app, so both can be on the phone at once;
  each has its own pairings.

### Getting the test APK onto your phone

GitHub builds the test APK on every pull request ("Android APK" workflow).

1. On the pull request page, open the **Checks** tab, then **Android APK** in
   the left list, then **Summary**. Under **Artifacts**, click
   **sofadesk-android-apk** to download a zip.
2. Unzip it; it holds `sofadesk-test.apk`:
   ```
   cd ~/Downloads && unzip -o sofadesk-android-apk.zip
   ```
3. Find your phone's name in KDE Connect:
   ```
   kdeconnect-cli -l
   ```
4. Send the APK to the phone (put your phone's name in the quotes):
   ```
   kdeconnect-cli -n "Your phone name" --share ~/Downloads/sofadesk-test.apk
   ```
5. On the phone, tap the KDE Connect notification (or open the file from
   Downloads) and tap **Install**. The first time, Android asks you to allow
   installing apps from KDE Connect or Files: allow it.

Each test APK is signed with the same test key (`android/app/debug.keystore`),
so a new one installs over the old one and keeps your pairing.

### Pairing the phone with your PC

1. On the PC, open SofaDesk from the menu (see "Adding it to the Mint
   menu"), or start it from the repository folder:
   ```
   cd ~/Projects/sofadesk && cargo run --release -p sofadesk-desktop
   ```
2. On the phone, open SofaDesk. Your PC appears in the list (if not, type the
   PC's IP address and tap **Search**; `hostname -I` shows it).
3. Tap the PC. The phone shows a 6-digit code, and a popup on the PC shows a
   code too. If they match, click **Accept** on the PC. (With `sofadeskd` in a
   terminal, type `y` and press Enter instead.)
4. The remote screen opens. Next time the app connects to that PC by itself.

Pairing works from either side, and between any two devices:

- **From the PC:** in the window, open the **Devices** tab and click **Search**,
  then **Pair** next to the phone or other PC. With the SofaDesk app open on
  the phone, it shows "Pair with ...?" and the code: tap **Accept**.
- **PC to PC:** the same, with SofaDesk open on both PCs; accept in the
  other PC's window.
- **Phone to phone:** tap the other phone in the list; accept on that phone.
  (Phone-to-phone pairing is ready for later features; the remote screen is
  only for PCs.)

### Sending from the phone

In SofaDesk, open the **Send** tab (next to **Remote**):

- **Add files** opens the phone's file picker (press and hold to pick
  several); tap it again to add files from other folders. Remove any with
  the cross, then tap **Send N files**. Progress shows "File 2 of 5" and a
  small bar on every tab; at the end a pop-up message and a card say how
  many arrived. Files are saved in `~/Downloads/SofaDesk` on the PC.
- Type or paste a link and tap **Send** to open it in the PC's browser; other
  text is saved there as a note (`Shared text <date and time>.txt`).

The build number is at the bottom of the Send tab and the devices screen,
such as "SofaDesk 0.1.0 (build 12)"; it goes up with every GitHub build.

### Receiving files from the PC

While SofaDesk is open and connected on the phone, the PC window's **Send
files...** button can send files to it. The phone asks **Accept** or
**Decline** for each file (tick **Always accept from this PC** to stop
asking; **Ask again** on the Send tab undoes that). Accepted files are saved
in the phone's **Downloads/SofaDesk** folder, visible in the Files app.

SofaDesk is also in Android's Share menu, as **SofaDesk: send to PC**, for
apps that have a Share button:

- A web page or link opens in the PC's browser.
- Photos and other files are saved in `~/Downloads/SofaDesk` on the PC (each
  is checked on arrival).
- Other text is saved there as `Shared text <date and time>.txt`.

It goes to the PC you used last; with several paired PCs and none used yet,
it asks which. `sofadeskd` must be running on the PC.

### Building the APK yourself (optional)

Needs Android Studio (or the Android SDK and NDK), Java 17, and
`cargo install cargo-ndk`, plus `rustup target add aarch64-linux-android`.

```
cd ~/Projects/sofadesk && android/build-rust.sh && cd android && ./gradlew assembleDebug
```

The APK is then in `android/app/build/outputs/apk/debug/`.

## The app icon

The icon (black love seat with a blue mouse pointer) lives in `assets/icon/`:

- `sofadesk.svg` is the master drawing. Everything else is made from it.
- `png/` holds sizes 16 to 512 px (Linux menu and panel, desktop window).
- `sofadesk.ico` is the Windows icon, built into `sofadesk-desktop.exe` by
  `crates/desktop/build.rs` and used for the installer.
- The Android launcher icon is
  `android/app/src/main/res/drawable-nodpi/ic_launcher_foreground.png` on a
  white background (`res/mipmap-anydpi/ic_launcher.xml`).

After changing the SVG, remake the other files and commit them:

```
pip install cairosvg pillow && python3 assets/icon/make-icons.py
```

## Where things are documented

- **Pull requests** carry the record of each change: what it does, how to try
  it, and decisions made. The template in `.github/pull_request_template.md`
  fills in the headings.
- **This `docs/` folder** holds things that stay true across many changes,
  such as this guide.
- **The design overview** (Claude Doc) holds the overall plan and phases.

## Automatic tests

GitHub runs the "Tests" workflow (`.github/workflows/ci.yml`) on every pull
request and every change to `main`: formatting check, lint, then tests. The
"Android APK" workflow (`.github/workflows/android.yml`) builds the phone app
alongside it; pause or restart it the same way, using the name `"Android APK"`
(for example `gh workflow disable "Android APK" -R oldgranola/sofadesk`).
The "Windows" workflow (`.github/workflows/windows.yml`) tests on Windows and
builds the Windows installer; pause or restart it the same way with the name
`Windows`.

### Pausing automatic tests

Either way works; nothing is deleted.

- On the website: repository > **Actions** tab > **Tests** in the left list >
  **...** menu (top right) > **Disable workflow**.
- In a terminal (with the GitHub CLI installed and signed in):
  `gh workflow disable Tests -R oldgranola/sofadesk`

### Restarting automatic tests

- On the website: **Actions** tab > **Tests** > **Enable workflow**.
- In a terminal: `gh workflow enable Tests -R oldgranola/sofadesk`

To run the tests once by hand (while enabled): **Actions** tab > **Tests** >
**Run workflow**, or `gh workflow run Tests -R oldgranola/sofadesk`.

### License check

The "Tests" workflow also has a **License check** job. It uses cargo-deny to
make sure every Rust library SofaDesk uses has a license listed in
`deny.toml`, so the project can stay MIT OR Apache-2.0. If it fails after a
new library is added, read that library's license before adding it to the
list. GPL and LGPL only libraries are left out on purpose.

To run it on your own PC: `cargo install cargo-deny --locked && cargo deny check licenses`

## Merging a pull request from a terminal

One-time setup on Linux Mint: `sudo apt install gh`, then `gh auth login`
(choose GitHub.com, SSH, and sign in through the browser).

Then, for pull request number 2 for example:
`gh pr merge 2 --merge -R oldgranola/sofadesk`
