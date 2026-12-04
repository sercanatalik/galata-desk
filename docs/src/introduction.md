# galata-desk

<img src="images/logo.svg" alt="" width="72" align="right">

**A native macOS multi-venue desk: your Hyperliquid account and your Derive
options in one window, with the whole book's risk across venues.**

Portfolio, markets, funding and history for Hyperliquid, with orders and
positions you manage from the same window. With galata-markets connected,
Derive options are watched alongside, and the book's risk, paper accounts and
strategies have sections of their own. Live trading is on Hyperliquid only;
everything from other venues is read only.

You prove you own an address by signing a message in your browser wallet.
From then on the app reads public data. It signs nothing unless you save an
API key and confirm an action.

![Markets: market detail, chart and position panel above heatmap tiles](images/markets.png)

![Portfolio: account value, breakdown, PNL chart and positions](images/portfolio.png)

The account shown is a public Hyperliquid vault.

The project's home page, with every screenshot and the trading safeguards
on one page: [galata desk](../).

## Status

0.x, macOS only. It can place orders from the Markets section, amend and
cancel them, close positions, and set their take-profit and stop-loss.

## Part of Galata

Galata is a Rust framework for algorithmic trading. The desk trades
Hyperliquid directly, and reads the rest of Galata from two services, both
optional:

- **galata-markets**, in
  [galata-datawatch](https://github.com/sercanatalik/galata-datawatch): Derive
  options, the shared watchlist, the book's [risk](risk.md),
  [paper accounts](paper.md) and [strategies](strategies.md);
- **[galata-watcher](https://github.com/sercanatalik/galata-watcher)**: the
  Telegram alerts sent while the desk is closed, edited in
  [Watcher](watcher.md).

The algos are run from another screen,
[galata-controlroom](https://github.com/sercanatalik/galata-controlroom).
Every Galata repository is listed in
[galata-datawatch's README](https://github.com/sercanatalik/galata-datawatch#the-repositories).

The source is on [GitHub](https://github.com/sercanatalik/galata-desk), under
the MIT licence.
