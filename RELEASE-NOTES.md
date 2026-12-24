# Release notes

## 2.1.1

galata-desk 2.1.1 fixes what 2.1.0's redesign cut off, and says what to do when
an order's outcome is unknown. It needs the same environment as 2.1.0.

### Changed

- **Unknown outcomes.** An order, a close or a take-profit or stop-loss whose
  outcome is unknown now says to check your positions and orders before sending
  it again.
- **Execution reports.** A report or a statement of capabilities from
  galata-markets in a form the desk cannot read no longer hides the order or
  the account it came with. An algo's account check says what galata-exec
  states of its TP/SL and TWAP support.
- **The book** (the documentation) describes the redesign.

### Fixed

- **Portfolio.** An account's heading shows its net and gross in full, and
  TP / SL is in view at the window's first size.
- **Squawk.** Its panel is one column that scrolls: what is speaking and the
  missed-clips notice are no longer squeezed.
- **Watcher.** The alert switches are whole in the smallest window.

## 2.1.0

galata-desk 2.1.0 is a redesign of every room. It needs the same environment as
2.0.0; some figures need a galata-markets from the same release of
galata-datawatch, and an older one shows them as unknown rather than wrong.

### Changed

- **The frame.** Six sections across the top, and one footer under each room
  saying how galata-markets, galata-exec, the watcher and the voice service
  stand, and how old the reading is.
- **Choosing an environment.** The chooser says what each environment is and
  what signing in to it allows.
- **Portfolio.** Four cards at the top; positions grouped by account, in USD
  equivalent; each open order says who placed it, and the last day's PnL is
  split by who made it: you, an algo, or outside Galata.
- **Markets.** Tiles grouped by asset class, coloured by their 24-hour PnL,
  each naming the venue its market is on. The chart draws the take profit
  dashed and the stop loss dotted and names its source and age. Live orders
  and trade history sit under the chart. Each live order says what becomes
  of it if galata-exec stops. The ticket's review says what will be sent.
- **Algos.** Real and paper algos apart. Each algo's detail has a header, its
  four checks, its controls including Halt account, and tabs for Now, Past
  trades, Limits, Params and Changes. An algo whose status is not served
  reads Unknown.
- **Risk.** The book against its limits, net delta, by sub-book, and what
  protects each position.
- **History.** Fills, orders, funding and transfers, by account, each saying
  who placed it.
- **Watcher.** Each level's mark and distance, Add a level, rows for
  positions near liquidation and for whole-book limits, and Replay last.
- **Squawk.** Four topic switches, kept per environment.

## 2.0.0

galata-desk 2.0.0 is the desk of a Galata stack. It no longer connects to a
venue on its own: it reads and trades only through an environment's
galata-markets, which admits this Mac by its Tailscale login. The desk holds no
key, no token and no wallet.

### What it needs

- A Galata stack whose galata-markets serves the tailnet-admitted listener.
- Tailscale running on this Mac, logged in with an identity that environment
  admits.

Without one, the desk opens to the environment chooser and says why nothing
can be opened. It does not work on its own against a venue account.

### Added

- **Environments by Tailscale.** At start the desk finds the galata-markets on
  your tailnet and lists each under the name it gives itself. You choose one;
  you can switch to another at any time. No address or token is entered or
  stored.
- **Algos.** The environment's algos, their state and their detail.
- **Squawk.** The environment's voice clips.
- **Risk and Watcher through the environment.** The book's risk and the
  watcher's levels and alerts are read through the open environment's
  galata-markets.
- **Orders through galata-exec.** The ticket, closes, amends and cancels,
  including the Markets panel's Cancel and Cancel all, are sent to
  galata-markets and carried out by galata-exec. The ticket can attach a take
  profit and a stop loss, and a held position's TP/SL can be set or changed.
- **First-start cleanup.** At its first start 2.0.0 removes what earlier
  versions kept and it no longer uses: the API keys and the galata-watcher and
  galata-markets tokens in the keychain, the wallet's address and its link to
  an account, and the network, mainnet switch and address settings. It says
  once what it removed. Other applications' keychain entries are not touched.

### Removed

- The wallet and WalletConnect.
- The venue connection: no request goes to a venue, and no venue stream is
  opened.
- API keys and order signing.
- The testnet/mainnet switch.
- The paper ticket. Paper accounts are traded by their algos and shown in
  Algos.
- The Strategies tab, until it returns through the environment.
- The 1Y chart period.
- Browsing any venue's markets. Markets shows the instruments the environment
  captures.
- "Available" in the order ticket. The share buttons size from this login's
  order limit, and the ticket says so; leverage is shown only where a position
  is held.

### Going back to 1.x

1.x remains installable from its release, but:

- 1.x does not read 2.0.0's settings file, so it starts from its default
  settings.
- The keychain entries the first-start cleanup removed are not restored. Enter
  an API key again to use 1.x against a venue.
