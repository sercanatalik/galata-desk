<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/logo-on-dark.svg">
  <img src="assets/logo.svg" alt="" width="72" align="right">
</picture>

# galata-desk

[![MIT](https://img.shields.io/badge/licence-MIT-blue.svg)](LICENSE-MIT)
[![macOS](https://img.shields.io/badge/platform-macOS-lightgrey.svg)](#quick-start)
[![Release](https://img.shields.io/github/v/release/sercanatalik/galata-desk)](https://github.com/sercanatalik/galata-desk/releases/latest)

**The native macOS desk of a Galata stack: the whole book, its markets, its
algos and its risk, read and traded through galata-markets, signed in by
Tailscale.**

The desk finds the galata-markets environments on your tailnet, lets you open
one, and shows everything in it: every real account across venues, the
markets it captures, the algos that trade it, the book's risk and what the
watcher says. Orders you confirm are carried out by galata-exec. The desk
holds no key, no token and no wallet, and sends no request to a venue.

> **Status: 2.1, macOS only** (macOS 12 or later, Apple silicon and Intel).
> It needs a Galata stack: it does not work on its own against a venue
> account. What changed in each version is in [RELEASE-NOTES.md](RELEASE-NOTES.md).

## What it needs

- **A Galata stack** whose galata-markets
  ([galata-datawatch](https://github.com/sercanatalik/galata-datawatch))
  serves its tailnet-admitted listener, behind Tailscale Serve.
- **Tailscale** running on this Mac, logged in with an identity that
  environment admits.

Without them the desk opens to the environment chooser and says why nothing
can be opened: Tailscale stopped, signed out, nothing answering, or a login
not admitted.

## Quick start

Build from source (Rust; `rust-toolchain.toml` pins the version):

```sh
git clone https://github.com/sercanatalik/galata-desk
cd galata-desk
cargo run -p galata-desk
```

Or build the app bundle and open it:

```sh
./scripts/bundle-macos.sh
open "target/bundle/Galata Desk.app"
```

Or install the latest release, checked against its checksums:

```sh
curl -fsSL https://raw.githubusercontent.com/sercanatalik/galata-desk/main/scripts/install.sh | sh
```

or download the `.dmg` from the
[releases page](https://github.com/sercanatalik/galata-desk/releases/latest).

On first start 2.0.0 removes what 1.x kept and it no longer uses (the API
keys and tokens in the keychain, the wallet's address, the network settings)
and says once what it removed.

## Environments

```text
   this Mac                                   one of your devices
 +--------------+    Tailscale login     +---------------------------+
 | galata-desk  | ---------------------> | Tailscale Serve           |
 |              |   (no token, no key)   |   -> galata-markets       |
 +--------------+                        |        -> galata-exec     |
        |                                |        -> galata-watcher  |
        | reads Tailscale's own status   |        -> voice service   |
        v                                +---------------------------+
   your devices, online
```

- **Finding them.** The desk reads this Mac's Tailscale status and asks each
  of your online devices whether galata-markets answers there. Each that does
  is listed under the name it gives itself, with whether it trades real
  accounts, and what your login is granted there.
- **Opening one.** You choose. Its name is shown in the top bar, marked
  **REAL ACCOUNTS** where it trades them, and in every confirmation.
- **Switching.** **Switch** closes every stream and drops every section of the
  environment you leave before another opens. Nothing of one is ever shown in
  another.

## Sections

Every section reads the open environment's galata-markets and nothing else.

| Section | Shows |
|---|---|
| Portfolio | every real account's value, margin, positions by account and open orders; the value and PnL chart; who made the day's PnL; close, cancel, amend, and a position's take-profit and stop-loss |
| Markets | the instruments the environment captures by asset class, Derive options beside perpetuals, charts, live orders and trade history, the order ticket |
| Algos | the environment's algos, real and paper: their state, checks, holdings, orders, limits, params and changes |
| Risk | the book's VaR and gross against their limits, net delta, sub-books, factors, options' greeks and each strategy's share, as galata-risk measures it |
| History | what the book's accounts did and who placed it: fills, orders, transfers, and funding with each market's rate over time |
| Watcher | what galata-watcher alerts on: call levels, near liquidation, risk limits, stop alerts; and Squawk, the voice service's clips, which play whichever section is shown |

One footer under every section says how galata-markets, galata-exec, the
watcher and the voice service stand.

A paper account is shown only in Algos, with the algo that trades it.

## Orders

- **Through galata-exec.** An order, an amendment, a cancel or a close is one
  request to the environment's galata-markets, which checks it against your
  login's limits; galata-exec signs it and sends it to the venue. The desk
  signs nothing.
- **The ticket chooses the account.** The venue follows the market; you pick
  which of that venue's accounts to trade from, and the desk remembers the
  last one per venue. An algo's account is listed and cannot be chosen.
- **Take-profit and stop-loss.** An order can carry both. A position's levels
  cover the whole position whatever its size when they trigger; changing one
  amends it in place, never cancels it first.
- **Only your own orders carry actions.** An algo's order, or one placed
  outside Galata, is shown and labelled, with no control.
- **Nothing is sent until you confirm** a dialog that names what will change,
  the account and the environment. Position closes are reduce-only. Where an
  action cannot be sent (the environment not answering, an algo's account, a
  halted account) its control says why.

## Part of Galata

galata-desk is the trading screen of
[Galata](https://github.com/sercanatalik/galata-datawatch#galata-at-a-glance),
a Rust framework for algorithmic trading. It reaches every service through
galata-markets and connects to nothing else: not the bus, not a venue.

Every Galata repository is listed in
[galata-datawatch's README](https://github.com/sercanatalik/galata-datawatch#the-repositories).

## Documentation

The book in [`docs/`](docs/src/SUMMARY.md), also at
[sercanatalik.github.io/galata-desk](https://sercanatalik.github.io/galata-desk/),
describes 2.1 section by section.
[Development](docs/src/development.md) covers building and testing.

## Licence

MIT. See [LICENSE-MIT](LICENSE-MIT). Embedded fonts (Instrument Sans,
JetBrains Mono) are under the SIL Open Font License.
