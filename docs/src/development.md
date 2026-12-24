# Development

```sh
cargo run -p galata-desk                                # the app
cargo test --workspace                                  # no network needed
cargo clippy --workspace --all-targets -- -D warnings

cargo run -p galata-desk-core --example discover        # the environments this Mac's Tailscale finds
```

## Layout

```text
crates/galata-desk-core/   no UI: the galata-markets client, Tailscale discovery,
                           figures, Squawk's rules, the store, and a stand-in
                           galata-markets for tests
crates/galata-desk/        the GPUI app
docs/                      this book (mdBook)
site/                      the landing page, and the build of both (site/README.md)
```

Everything that can be tested without a window lives in the core. Its tests
run against an in-process stand-in galata-markets. The app's tests click
through a headless window.

## Data and polling

Every section reads the open environment's galata-markets and nothing else:
the Algos section every three seconds, Risk every 30 seconds, the book's
history every five minutes, and live figures over galata-markets' streams.
The footer's services are read every 15 seconds. The History section asks for
nothing until a tab is opened. No request goes to a venue.

## Environment switches

None are needed normally.

| Variable | Effect |
|---|---|
| `GALATA_DESK_DIR` | Use this data directory instead. |
| `GALATA_DESK_SIZE` | Window size, for example `1100x700`. |

## Rendering to a file

The `shot` feature renders the window offscreen to a PNG and quits:

```sh
cargo build -p galata-desk --features shot
GALATA_DESK_SHOT=/tmp/desk.png GALATA_DESK_SHOT_AFTER_MS=5000 \
GALATA_DESK_SHOT_STATE=demo ./target/debug/galata-desk
```

`GALATA_DESK_SHOT_STATE` picks what to render, comma-separated. Each choice
opens an invented environment with invented figures: `demo` on Algos,
`book=1` on Portfolio, `history=1` on History, `funding=1` on its Funding tab,
`squawk=1` on Watcher with Squawk's panel, and `markets=1` on Markets, which
has no invented markets and shows empty; `real=1` makes the environment one
that trades real accounts. A screenshot run reads no galata-markets and remembers nothing, so a published
picture shows no account, position or figure of a real deployment.

## A packaged app

```sh
./scripts/bundle-macos.sh                # writes target/bundle/Galata Desk.app
open "target/bundle/Galata Desk.app"
```

The bundle is signed ad hoc, which is enough to run it on the machine that
built it. `--universal` builds it for Apple silicon and Intel, and
`--package` also writes the release's `.zip`, `.dmg` and `SHA256SUMS`.

## A release

Set the version in the root `Cargo.toml`, merge it, then tag that commit:

```sh
git tag v2.1.0 && git push origin v2.1.0
```

The **Release** workflow builds the universal app on macOS and attaches the
`.dmg`, the `.zip` and `SHA256SUMS` to the tag's GitHub release, creating the
release with notes from the merged pull requests. A tag that does not match
the version is refused. To build an existing tag again, run the workflow by
hand with that tag.

With a Developer ID certificate and an Apple ID in the repository's secrets
(listed at the top of `.github/workflows/release.yml`), the app is signed and
notarised, and opens without a Gatekeeper prompt. Without them it is signed
ad hoc: `scripts/install.sh` installs it without a prompt, and a browser
download needs **Open Anyway** once.

## This site

The docs are an [mdBook](https://rust-lang.github.io/mdBook/) in `docs/`,
built with the landing page into `site/_build` by `site/build.sh`; pass
`--serve` to preview the book. Every push to `main` builds the site in
GitHub Actions; running the Pages workflow by hand publishes it at
<https://sercanatalik.github.io/galata-desk/>.
