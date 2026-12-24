# Getting started

## What it needs

- **A Galata stack** whose galata-markets
  ([galata-datawatch](https://github.com/sercanatalik/galata-datawatch))
  serves its tailnet-admitted listener, behind Tailscale Serve.
- **Tailscale** running on this Mac, logged in with an identity that
  environment admits.

Without them the desk opens to the environment chooser and says why nothing
can be opened. See [Environments](environments.md).

## Install

Galata Desk runs on macOS 12 or later, on Apple silicon and Intel Macs. Each
[release](https://github.com/sercanatalik/galata-desk/releases) carries the
app. Install the latest with:

```sh
curl -fsSL https://raw.githubusercontent.com/sercanatalik/galata-desk/main/scripts/install.sh | sh
```

It checks the download against the release's checksums and puts
**Galata Desk** in Applications. Run it again to update; your settings are
kept. `GALATA_DESK_VERSION=1.0.0` before `sh` installs that version instead.

Or download the `.dmg` from the release, open it and drag **Galata Desk** to
Applications. Unless the release is notarised, macOS stops the first launch
of a downloaded app: open **System Settings › Privacy & Security** and choose
**Open Anyway**. The install script's copy is not stopped.

## Build and run from source

You need macOS and Rust. `rust-toolchain.toml` pins the version, and `rustup`
installs it for you.

```sh
git clone https://github.com/sercanatalik/galata-desk
cd galata-desk
cargo run -p galata-desk
```

The first build takes a few minutes.

## First start

The desk asks for nothing: no address, no token, no key. It reads this Mac's
Tailscale status, lists the environments it finds, and waits for you to open
one.

Starting 2.0 for the first time removes what 1.x kept and 2.0 no longer uses:
the API keys and the galata-watcher and galata-markets tokens in the
keychain, the wallet's address and its link to an account, and the network,
mainnet switch and address settings. It says once what it removed. Other
applications' keychain entries are not touched.

## Reading the screen

- The top bar has six sections: [Portfolio](portfolio.md),
  [Markets](markets.md), [Algos](algos.md), [Risk](risk.md),
  [History](history.md) and [Watcher](watcher.md). [Funding](funding.md) is a
  tab of History, and [Squawk](squawk.md)'s panel is in Watcher.
- The open environment's name is in the top bar, marked **REAL ACCOUNTS**
  where it trades them and **NOT ANSWERING** while it does not answer.
- What the desk cannot read says **unknown**, never zero and never ok.
- Gains are blue and losses orange, and every signed figure carries a `+` or
  `-`.
- While data is loading, placeholders stand in, never zeros.
- If the environment stops answering, the last figures stay on screen with
  their time, and actions that would send something are disabled.

## The footer

One footer stays under every section:

- **Squawk on** or **Squawk muted**, with the last clip spoken and when.
  Pressing it opens Watcher, where Squawk is controlled.
- **galata-markets**: how long ago it answered, amber past 30 seconds.
- **galata-exec**: `ok`, or its state on each venue.
- **watcher** and **voice**: whether each service answers.

A filled dot is ok, a triangle is a warning or a service that is down, and a
hollow ring is unknown.
