# SofaDesk

Control your PC from the sofa. SofaDesk connects your Android phone and your
computers for remote mouse and keyboard (with a focus on web browser control),
file transfer, folder sync and cloud storage (rclone-like). It is written in
Rust and does not depend on KDE Connect.

Status: early development. Expect rough edges and changes between releases.

Design overview: [Connector suite design overview](https://claude.ai/artifact/Sw18bmBFhRPqUKHiLF3c1F)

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

Official releases (installers for Linux and Windows, and soon Android) are on the
[Releases page](https://github.com/oldgranola/sofadesk/releases). How to make
one: [docs/RELEASES.md](docs/RELEASES.md).

## Build

Needs Rust 1.91 or newer.

```
cargo build
cargo test
```

More detail, including how to pause the automatic tests: [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).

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
