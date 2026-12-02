<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/logo-on-dark.svg">
  <img src="assets/logo.svg" alt="" width="72" align="right">
</picture>

# galata-desk

[![MIT](https://img.shields.io/badge/licence-MIT-blue.svg)](LICENSE-MIT)
[![macOS](https://img.shields.io/badge/platform-macOS-lightgrey.svg)](#quick-start)
[![Release](https://img.shields.io/github/v/release/sercanatalik/galata-desk)](https://github.com/sercanatalik/galata-desk/releases/latest)

**A native macOS multi-venue aggregator: your Hyperliquid account and your
Derive options in one desk, with the whole book's risk across venues.**

Portfolio, markets, funding and history for Hyperliquid, with orders and
positions you manage from the same window. Derive options watched alongside,
with their charts, greeks and your positions summed over every subaccount.
Risk for the whole book, every venue, as
[galata-markets](https://github.com/sercanatalik/galata-datawatch) serves it.
Live trading is on Hyperliquid only; everything from other venues is read only.

> **Status: 0.x, macOS only** (macOS 12 or later, Apple silicon and Intel).
> Documentation: [the book, in `docs/`](docs/src/SUMMARY.md), also at
> [sercanatalik.github.io/galata-desk](https://sercanatalik.github.io/galata-desk/).

![Markets in fullscreen: Hyperliquid and Derive in one workspace](assets/screenshots/workspace.png)

Markets in fullscreen: the watchlist with Derive options beside Hyperliquid
perpetuals, an option's detail and its mark candles with implied volatility,
and a Hyperliquid position and chart. The account shown is one of
Hyperliquid's own public vaults.

## Quick start

Install the latest release (macOS 12 or later, Apple silicon or Intel):

```sh
curl -fsSL https://raw.githubusercontent.com/sercanatalik/galata-desk/main/scripts/install.sh | sh
```

Run it again to update. Or download the `.dmg` from the
[latest release](https://github.com/sercanatalik/galata-desk/releases/latest),
open it and drag **Galata Desk** to Applications. To build
from source instead, you need Rust (`rust-toolchain.toml` pins the version):

```sh
git clone https://github.com/sercanatalik/galata-desk
cd galata-desk
cargo run -p galata-desk
```

Press **Connect wallet**, pick a wallet in the page that opens and sign the
message. It is not a transaction and grants no permission to trade.

## Derive options

With [galata-markets](https://github.com/sercanatalik/galata-datawatch) set in
**Settings**, the watchlist also follows options on
[Derive](https://derive.xyz). They are watched here, never traded: no panel
offers an order control for an option, and the order ticket never takes one.

- **Add one** from **+ Add market**: an underlying, an expiry, then a strike's
  call or put. Its tile shows the price, mark, implied volatility, delta and
  time left; an expired one stays, greyed, until you remove it.
- **Detail**: bid and ask with sizes, implied volatilities, the greeks as
  Derive prints them, the underlying's index, open interest and expiry.
- **Chart**: the mark as candles with the implied volatility as a line on its
  own axis, at 3m, 7D or 30D, the newest candle following the live mark. Your
  trades from the last 31 days are marked **B** and **S** on their candles.
  History begins where galata-markets started recording the option.
- **Position**, read only, summed over every Derive subaccount the
  galata-markets token can read: size, unrealised PNL as a share of premium
  or cost, average entry, break-even at expiry, moneyness, delta in percent
  and in USD, gamma, vega and theta, margin for a short, the split by
  subaccount, recent trades and resting orders. It needs a token with account
  access, and says so without one.

More in [Markets › Options in the workspace](docs/src/markets.md#options-in-the-workspace).

## Trading safeguards

- Trading needs an API wallet key, saved in **Settings** and kept in the macOS
  Keychain. Nothing is sent until you confirm, and mainnet also needs **Allow
  trading on mainnet**, off by default.
- Every action passes one gate in the core (`trade::gate`) that checks the
  network, the key and that the key is an approved API wallet of the account.
- Position closes are reduce-only. The app never retries an order on its own.

## In the book

[Portfolio](docs/src/portfolio.md) · [Markets](docs/src/markets.md) · [Funding](docs/src/funding.md) ·
[History](docs/src/history.md) · [Risk](docs/src/risk.md) · [Watcher](docs/src/watcher.md) ·
[Trading](docs/src/trading.md) · [Settings and storage](docs/src/settings.md) ·
[Development](docs/src/development.md) · [Not built yet](docs/src/roadmap.md)

Part of the Galata trading framework, alongside
[galata-datawatch](https://github.com/sercanatalik/galata-datawatch),
[galata-tower](https://github.com/sercanatalik/galata-tower),
[galata-vault](https://github.com/sercanatalik/galata-vault) and
[galata-watcher](https://github.com/sercanatalik/galata-watcher). It depends on none of them.

## Licence

MIT. See [LICENSE-MIT](LICENSE-MIT). Embedded fonts (Instrument Sans,
JetBrains Mono) are under the SIL Open Font License.
