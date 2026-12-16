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

The program is then `target/release/sofadesk`. Main commands:

| Command | What it does |
| --- | --- |
| `sofadesk id` | Show this device's name and ID |
| `sofadesk listen` | Wait for other devices; approve pairing; answer pings |
| `sofadesk find` | List devices on the network and paired devices |
| `sofadesk pair <name or IP>` | Pair with a device (both show a 6-digit code) |
| `sofadesk ping <name or IP>` | Check the connection |
| `sofadesk devices` | List paired devices |
| `sofadesk unpair <name>` | Forget a paired device |

To act as a second device on the same computer, add
`--config-dir /tmp/sofadesk-test --name Test` to the command.

Network ports: UDP 47020 (encrypted connections) and UDP 47021 (search).
mDNS uses UDP 5353. If a firewall is on (`sudo ufw status`), allow them with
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
