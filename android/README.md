# SofaDesk for Android

The phone remote. Kotlin and Jetpack Compose screens; everything else is the
shared Rust core, packaged by `crates/mobile` and called through UniFFI.

Phase 1 focus: remote web browser control.

**Install:** the official app is `SofaDesk-<version>.apk` on the
[Releases page](https://github.com/oldgranola/sofadesk/releases). Pull
request builds are a separate app, "SofaDesk Test". See docs/RELEASES.md for
updating and the release key.

- **Devices screen:** finds PCs and phones running SofaDesk on the same Wi-Fi
  (mDNS plus a UDP search; you can also type an IP address), connects, and
  forgets paired devices. Tapping a phone pairs with it.
- **Pairing screen:** shows the 6-digit code to compare with the other device.
- **Being found:** while the app is open, other devices can find the phone
  and ask to pair; a "Pair with ...?" popup shows the code with Accept /
  Decline.
- **Remote screen:**
  - Buttons modeled on the Remote input screen of the KDE Connect fork (Back,
    Forward, Esc, F11, Zoom out, Zoom in, Lens) plus browser buttons (new tab,
    close tab, next and previous tab, reload, address bar, page up and down).
    The keys each button sends come from `crates/core/src/presets.rs`.
    The Browser tab also has Backspace and Up keys, handy for menus such as
    Kodi's; those are plain keys set in `RemoteScreen.kt`.
    Lens and Zoom control the PC's screen magnifier directly (see
    docs/DEVELOPMENT.md, "Lens and zoom buttons").
  - A touchpad: drag to move, tap to click, two-finger tap to right-click,
    two fingers to scroll.
  - A typing box: text is typed on the PC; a pasted `http(s)` link opens in
    the PC's browser instead. Enter and Backspace keys.

- **Send tab:** next to the Remote tab. Pick files to send to the PC, or
  send a link (opens in the PC's browser) or a note. Shows the build number.
- **Files from the PC:** while connected, the app listens for files the PC
  sends, asks Accept / Decline (or always accepts from that PC if chosen), and
  saves them in Downloads/SofaDesk.
- **Share menu:** SofaDesk is in Android's Share menu. A shared link opens
  in the PC's browser; files are sent to the PC's downloads folder; other
  text is saved there as a `.txt` file.

Only the layout and behaviour are modeled on KDE Connect; no KDE Connect code
is copied, because it is GPL licensed.

## Files

| Path | What it is |
| --- | --- |
| `app/src/main/java/app/sofadesk/SofaViewModel.kt` | App state; all calls into Rust, on one background thread |
| `app/src/main/java/app/sofadesk/Core.kt` | The one shared Rust core and its background thread |
| `app/src/main/java/app/sofadesk/*Screen.kt` | The devices, pairing, remote and Send screens |
| `app/src/main/java/app/sofadesk/FileSending.kt` | Copying chosen files and sending them, for the Send tab and Share menu |
| `app/src/main/java/app/sofadesk/Share.kt` | The Share menu entry and its sending screen |
| `build-rust.sh` | Builds the Rust library for phones and writes its Kotlin bindings into `app/build/generated/uniffi` |
| `app/debug.keystore` | Fixed test signing key (password `android`), so updates install over each other |

How to get the APK onto a phone and pair it: [docs/DEVELOPMENT.md](../docs/DEVELOPMENT.md#the-android-app).
