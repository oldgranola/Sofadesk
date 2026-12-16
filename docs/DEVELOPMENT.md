# Development guide

## Build and test

Needs Rust 1.91 or newer (install from https://rustup.rs).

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

This makes two programs in `target/release/`:

- `sofadeskd`: the PC service. Run it on the PC to be controlled. It asks you
  to approve pairing, then lets paired devices move the mouse, press keys,
  type and open links, and saves files they send in `~/Downloads/SofaDesk`
  (change with `--downloads <folder>`). Add `--dry-run` to print input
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
mDNS uses UDP 5353. Remote mouse and keyboard need an X11 desktop session
(Linux Mint Cinnamon's normal session); Wayland is not supported yet. If a firewall is on (`sudo ufw status`), allow them with
`sudo ufw allow 47020:47021/udp`.

## Where things are documented

- **Pull requests** carry the record of each change: what it does, how to try
  it, and decisions made. The template in `.github/pull_request_template.md`
  fills in the headings.
- **This `docs/` folder** holds things that stay true across many changes,
  such as this guide.
- **The design overview** (Claude Doc) holds the overall plan and phases.

## Automatic tests

GitHub runs the "Tests" workflow (`.github/workflows/ci.yml`) on every pull
request and every change to `main`: formatting check, lint, then tests.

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

## Merging a pull request from a terminal

One-time setup on Linux Mint: `sudo apt install gh`, then `gh auth login`
(choose GitHub.com, SSH, and sign in through the browser).

Then, for pull request number 2 for example:
`gh pr merge 2 --merge -R oldgranola/sofadesk`
