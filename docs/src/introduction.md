# galata-desk

<img src="images/logo.svg" alt="" width="72" align="right">

**The native macOS desk of a Galata stack: the whole book, its markets, its
algos and its risk, read and traded through galata-markets, signed in by
Tailscale.**

The desk finds the galata-markets environments on your tailnet, lets you open
one, and shows everything in it: every real account across venues, the
markets it captures, the algos that trade it, the book's risk and what the
watcher says. Orders you confirm are carried out by galata-exec. The desk
holds no key, no token and no wallet, and sends no request to a venue.

![Markets: market detail, chart and position panel above heatmap tiles](images/markets.png)

![Portfolio: account value, breakdown, PNL chart and positions](images/portfolio.png)

The screenshots were taken with 1.x against a public account; 2.0 lays the
sections out the same way.

The project's home page: [galata desk](../).

## Status

2.1, macOS only (macOS 12 or later, Apple silicon and Intel). It needs a
Galata stack: it does not work on its own against a venue account. What
changed from 1.x is in
[RELEASE-NOTES.md](https://github.com/sercanatalik/galata-desk/blob/main/RELEASE-NOTES.md).

## Part of Galata

galata-desk is the trading screen of Galata, a Rust framework for algorithmic
trading. It reaches every service through one: **galata-markets**, in
[galata-datawatch](https://github.com/sercanatalik/galata-datawatch). Through
it the desk reads the accounts, markets, risk and algos, sends orders that
galata-exec carries out, and reaches
[galata-watcher](https://github.com/sercanatalik/galata-watcher) and the voice
service. It connects to nothing else: not the bus, not a venue.

Every Galata repository is listed in
[galata-datawatch's README](https://github.com/sercanatalik/galata-datawatch#the-repositories).

The source is on [GitHub](https://github.com/sercanatalik/galata-desk), under
the MIT licence.
