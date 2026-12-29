# SofaDesk

Control your PC from the sofa. SofaDesk connects your Android phone and your
computers for remote mouse and keyboard (with a focus on web browser control),
file transfer, folder sync and cloud storage (rclone-like). It is written in
Rust and does not depend on KDE Connect.

Status: early development. Expect rough edges and changes between releases.

## Features

### Phone as a remote for your PC

The Android app turns your phone into a touchpad and keyboard for your
computer, built mainly for watching and browsing from the sofa.

- **Touchpad:** drag to move the pointer, tap to click, two-finger tap to right-click, two fingers to scroll,
  with Left and Right buttons. Tap action, scroll direction and speeds are
  adjustable under Touchpad settings.
- **Browser buttons:** one tap for Back, Forward, Esc, full screen (F11),
  zoom in and out, the screen magnifier lens, new tab, close tab, next and
  previous tab, reload, the address bar, and Page Up / Page Down.
- **Live typing:** type on the phone keyboard and the letters appear on the PC
  as you type, including Enter and Backspace.
- **Open links:** paste a web link and it opens in the PC's browser.

<p>
  <img src="docs/screenshots/android-remote.png" alt="Android app: Remote tab with touchpad and browser buttons" width="240">
  <img src="docs/screenshots/android-browser.png" alt="Android app: Browser tab with tab and page buttons and a typing box" width="240">
  <img src="docs/screenshots/android-touchpad-settings.png" alt="Android app: Touchpad settings" width="240">
</p>

The desktop app has the same Remote tab, so one PC can control another.

![Remote tab in the desktop app: browser buttons, touchpad and typing box](docs/screenshots/desktop-remote.png)

### Send files and text

- Send files from the phone to the PC, from the PC to the phone, and between
  PCs, all from inside the SofaDesk app (no Share menu needed). On Android,
  "Share to SofaDesk" from other apps works too.
- Send a short text or note; it is saved as a text file on the other device.
  A web link opens in the other device's browser instead.
- The receiving device asks before accepting a file, with an "always accept
  from this device" option.
- Choose where received files go, sort them into folders by type, or keep a
  separate folder for each device (Settings tab).

<p>
  <img src="docs/screenshots/android-send.png" alt="Android app: Send tab" width="240">
</p>

![Send tab in the desktop app](docs/screenshots/desktop-send.png)

![Settings tab: where received files are saved](docs/screenshots/desktop-settings.png)

### Pairing and devices

- Devices on the same network find each other automatically; you can also
  type an IP address.
- Pairing shows the same 6-digit code on both devices, so you can check you
  are pairing with the right one. Phone to PC and PC to PC both work.
- Connections are encrypted end to end. Each device has its own key, and only
  paired devices can control a PC or send it files.
- The Devices tab lists paired devices with buttons to connect, open the
  remote, send, or forget a device.

<p>
  <img src="docs/screenshots/android-devices.png" alt="Android app: Devices tab with paired PCs" width="240">
</p>

![Pairing two PCs: both windows show the same code](docs/screenshots/desktop-pairing.png)

![Devices tab on two paired PCs](docs/screenshots/desktop-devices.png)

### Desktop app and installers

- One window with Devices, Remote, Send, Activity (a log of what happened)
  and Settings tabs. It runs the background service that receives files and
  performs remote input.
- Installers: a `.deb` for Linux (Debian, Ubuntu, Linux Mint), a setup `.exe`
  for Windows, and an `.apk` for Android. A `sofadesk` command-line tool
  is included in the Linux package for scripting.

### Coming later

Folder-tree sync, clipboard sharing, cloud storage (OneDrive first), media
controls and notifications. See [Phases](#phases) below.

## Platforms

| Platform | Status |
| --- | --- |
| Linux (X11) | Works. |
| Linux (Wayland) | Works on Linux Mint 27 (Cinnamon), including the phone's mouse and keyboard. Other Wayland desktops have not been tested. |
| Windows | Works (installer on the Releases page). |
| Android | Works. |
| macOS | Not supported yet. |
| iPhone and iPad (iOS) | Not supported yet. |

**Lens button does nothing?** In version 0.1.4 and earlier on Linux Mint, Lens
has no visible effect while the desktop's zoom is at 1. Press **Zoom in** on
the phone once, or open System Settings > Accessibility > Visual tab, turn the
zoom toggle on, and raise the zoom from 1 to 1.5 or more. Later versions do
this for you.

**Help wanted on Apple devices.** macOS and iOS apps are planned but need
someone who can build and test on their own Mac, iPhone or iPad. If that is
you, please start a conversation in
[Discussions](https://github.com/oldgranola/sofadesk/discussions) first, so we
can agree on the approach before any code is written.

## Layout

| Folder | What it is |
| --- | --- |
| `crates/core` | Shared engine: identity, pairing, connections, messages, transfer, sync |
| `crates/service` | PC service, as a library and the `sofadeskd` terminal program: receives files, performs remote input |
| `crates/cli` | Command-line tool (`sofadesk`) |
| `crates/desktop` | Desktop window (`sofadesk-desktop`, egui): runs the service, pairing popup, paired devices, activity |
| `crates/mobile` | The core packaged for Android (UniFFI) |
| `android/` | Android app: Kotlin and Jetpack Compose screens over `crates/mobile` |

## Phases

1. **Connect, send, control.** Pairing, file sending, Android remote with browser buttons, Linux PC service.
2. **Sync and command line.** Folder-tree sync between devices, clipboard, CLI, Windows support, MCP access.
3. **Cloud storage.** OneDrive first, through Apache OpenDAL.
4. **Extras.** Media controls, notifications, macOS, connecting away from home, optional KDE Connect bridge.

## Download

Official releases (Linux, Windows and Android) are on the
[Releases page](https://github.com/oldgranola/sofadesk/releases). How to make
one: [docs/RELEASES.md](docs/RELEASES.md).

## Build

Needs Rust 1.91 or newer.

```
cargo build
cargo test
```

More detail, including how to pause the automatic tests: [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

## Contributing

Contributions are welcome. Please **open an issue before starting a pull
request**, so we can agree on the change first. For larger ideas or
questions, use [Discussions](https://github.com/oldgranola/sofadesk/discussions).

**AI-assisted code is welcome.** Much of SofaDesk itself was written with AI
help. If you use AI tools, please say so in your pull request, make sure you
understand every line you submit, test it on a real device, and be ready to
answer questions about it. You are responsible for the code, whoever or
whatever wrote it.

## Security

To report a security problem privately, see [SECURITY.md](SECURITY.md).

## License

SofaDesk is licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution you intentionally
submit for inclusion in SofaDesk, as defined in the Apache-2.0 license, shall
be dual licensed as above, without any additional terms or conditions.
