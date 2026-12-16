# SofaDesk for Android

Placeholder. The Android app will have native Kotlin (Jetpack Compose) screens
and call the shared Rust core (`crates/core`) through UniFFI.

Phase 1 focus: remote web browser control. A touchpad plus buttons modeled on
the Remote input screen of the KDE Connect fork (Back, Forward, Esc, F11, Zoom
in, Zoom out, Lens) and browser buttons (tabs, reload, address bar), all with
editable shortcuts. Only the layout and behaviour are modeled on KDE Connect;
no KDE Connect code is copied, because it is GPL licensed.
