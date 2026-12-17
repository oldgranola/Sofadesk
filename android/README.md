# SofaDesk for Android

The phone remote. Kotlin and Jetpack Compose screens; everything else is the
shared Rust core, packaged by `crates/mobile` and called through UniFFI.

Phase 1 focus: remote web browser control.

- **Devices screen:** finds PCs running `sofadeskd` on the same Wi-Fi (mDNS
  plus a UDP search; you can also type an IP address), connects, and forgets
  paired PCs.
- **Pairing screen:** shows the 6-digit code to compare with the PC.
- **Remote screen:**
  - Buttons modeled on the Remote input screen of the KDE Connect fork (Back,
    Forward, Esc, F11, Zoom out, Zoom in, Lens) plus browser buttons (new tab,
    close tab, next and previous tab, reload, address bar, page up and down).
    The keys each button sends come from `crates/core/src/presets.rs`.
  - A touchpad: drag to move, tap to click, two-finger tap to right-click,
    two fingers to scroll.
  - A typing box: text is typed on the PC; a pasted `http(s)` link opens in
    the PC's browser instead. Enter and Backspace keys.

Only the layout and behaviour are modeled on KDE Connect; no KDE Connect code
is copied, because it is GPL licensed.

## Files

| Path | What it is |
| --- | --- |
| `app/src/main/java/app/sofadesk/SofaViewModel.kt` | App state; all calls into Rust, on one background thread |
| `app/src/main/java/app/sofadesk/*Screen.kt` | The three screens |
| `build-rust.sh` | Builds the Rust library for phones and writes its Kotlin bindings into `app/build/generated/uniffi` |
| `app/debug.keystore` | Fixed test signing key (password `android`), so updates install over each other |

How to get the APK onto a phone and pair it: [docs/DEVELOPMENT.md](../docs/DEVELOPMENT.md#the-android-app).
