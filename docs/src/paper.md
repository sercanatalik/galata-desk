# Paper trading

A paper account trades hypothetically. Its orders fill against the market
data Galata captures, and the account is shown like the connected one, in the
same panels, marked **PAPER** everywhere. No order goes to a venue. Nothing
is signed, and no key is read.

Paper accounts are executed by galata-paper and served by galata-markets, so
the desk needs **galata-markets connected**, in [Settings](settings.md). Until
it is, a greyed **Paper** button in the title bar says so. A paper account is
created through galata-markets (`POST /v1/paper/accounts`), not in the desk.

## Choosing an account

With galata-markets connected and a paper account served, the title bar offers
**Wallet** and each paper account, `paper/<alias>`. Choosing one rebuilds the
screen around it, in the Portfolio section:

- **PAPER** beside the app's name, and `paper/<alias>` in place of the
  address.
- Portfolio, Markets and Funding show the paper account's positions, open
  orders, balances, fills and equity, read every two seconds.
- **History is not offered**: it reads the connected wallet's own history from
  the venue, and would show real trades beside paper positions.
- Risk is the real book's, as always. galata-risk never counts a paper
  account.

Choosing **Wallet** returns to the connected account. A ticket open on the
paper account is closed, never carried over.

## The paper ticket

The order ticket on a paper account works as it does on the wallet: market or
limit, size in USD or the coin, the share and Quick buttons, reduce only, and
nothing sent until you confirm. The differences are:

- **No key and no gate.** The order goes to galata-markets' paper routes, and
  mainnet trading need not be switched on.
- **A Strategy field.** An empty field is the venue's name (`hyperliquid`).
  Every strategy the account has used is offered as a button, the ones you
  used just now first. The strategy groups the account's PnL and exposure on
  the Strategies tab.
- **No take-profit or stop-loss.** A paper order takes neither.
- The facts name the paper account and the strategy, not the network and a
  signer. The confirm button names the account: *Buy 0.5 BTC on paper/alpha*.
- **What it can trade** is the account's equity at the mid, once over. That is
  a floor, not the engine's limit. The engine judges each order against its
  simulated margin and rejects one past it, giving the reason.

After you confirm, the ticket shows the engine's answer: filled with size and
average price, partly filled, resting, or rejected with the reason.

The Orders panel cancels and amends a paper account's resting orders the same
way, through galata-markets. Positions cannot be closed from their row on a
paper account. Close one with a reduce-only order from the ticket.

## Strategies

A paper account has a fourth tab beside Balances, Positions and Open orders:
**Strategies**, marked PAPER. Each strategy is listed with its total PnL,
realised and unrealised PnL, fees, funding and net exposure in USD, for the
account's current epoch, most recently traded first. The line above the list
says which epoch and when galata-markets computed the figures.

- **Click a strategy** to see its instruments: position, entry, mark,
  unrealised PnL, and exposure in spot, perpetual and options' delta. Click an
  instrument to see that strategy's fills in it, newest first, each with its
  order.
- **Each strategy keeps its own position** in an instrument, at its own
  average entry. Two strategies on opposite sides each show their own; the
  positions add up to the account's. Funding is split between them by their
  share of the net position.
- **The figures follow the account.** They are read again with the account,
  every two seconds and at once after an order action, and a strategy you
  have open is read again with them.
- **A stale figure says stale.** Where an instrument's mark is older than a
  minute, its unrealised PnL and total are not given, and the row is dimmed.
- **Read-only.** Nothing on the tab moves an order to another strategy or
  renames one. galata-markets has the routes for it; the desk will offer them
  in a later release.

## How paper orders fill

Paper fills are simulated by galata-paper, with no queue position or depth.
A Hyperliquid limit fills when a public trade prints through its price, or at
the touch while no trade has reached the engine for a minute, as this
deployment captures none. A market order fills at the touch within 5% of the
mid. Fees are the
venue's base rates. Margin is a stated simple model (`paper-simple-v1`), and
an account below maintenance margin is flagged and never liquidated. The
galata-datawatch README's "Paper trading" section gives every rule.
