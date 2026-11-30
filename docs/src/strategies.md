# Strategies

galata-markets groups an account's orders by strategy: each strategy's PnL,
positions and exposure, down to each fill. A strategy is only a label: moving
an order to another strategy changes no fill, position or cash, only how the
account's results are grouped.

## Which account

- **A paper account** has its Strategies tab, marked PAPER (see
  [Paper trading](paper.md)).
- **The connected wallet** has one once it is **linked** to its galata
  account: in [Settings](settings.md), under galata-markets, choose which of
  the accounts galata-markets serves the desk this wallet is. The link is kept
  on this computer only; galata-markets is never told the wallet's address.
  Disconnecting the wallet removes it, and it can be changed or removed at any
  time. An unlinked wallet has no Strategies tab.
- **Another real account**, such as a Derive subaccount, can be chosen from
  the tab's account buttons. It is shown on the Strategies tab only: the other
  panels keep showing the connected wallet.

## What each order belongs to

An order's strategy is, in order:

1. the strategy it was moved to, if it was moved;
2. the strategy it was placed with, if it was placed with one;
3. its venue's name, `hyperliquid` or `derive-xyz`.

Orders placed outside the desk, and orders placed with the strategy field
empty, are under their venue's name until you move them.

**What the account held before its history began** is shown under
`opening`, one holding per instrument: its position now less every fill
since the history began. A token deposited later is part of it. Its entry is
the oldest the history states, or **unknown**; a close of something with no
known entry realises an unknown PnL, and no total including it is given.

## The tab

- Each strategy is listed with its total, realised and unrealised PnL, fees,
  funding and net exposure in USD, most recently traded first. The line above
  says whose figures they are, from when the history runs (or which paper
  epoch), and when galata-markets computed them.
- **24H / 7D / 30D / All**, as in [History](history.md): realised PnL, fees
  and funding over the period, by the whole history's average cost. Positions,
  unrealised PnL and exposure are always as of now, and the tab says so.
  Over a period the total is the realised PnL less fees plus funding.
- **A paper account's risk**: galata-risk measures each paper account as a
  book of its own, never part of the real book's [Risk](risk.md). Its
  Strategies tab adds each strategy's VaR alone and VaR share within the
  account, and the line above states the account's 1-day VaR at 99% and when
  it was measured. A share is negative for a strategy that hedges the rest,
  and marked as a hedge. Before the first measurement the columns show a dash;
  an account or strategy that cannot be measured says why.
- Click a strategy for its instruments, and an instrument for that strategy's
  fills in it, newest first.
- The figures are read every few seconds while the tab is shown, and at once
  after a change made from the desk. A stale or unknown figure says so.

## Changing strategies

Every change is confirmed first, and nothing is shown as moved until
galata-markets says it is.

- **Move to…**: tick one or more fills and move their orders to a strategy,
  chosen from the account's or typed. Every fill of each order moves with it.
- **Move opening…** on an instrument with an opening holding moves all of it
  to a strategy; **Return to opening** puts it back. Part of an opening
  holding cannot be moved apart from the rest.
- **Rename…** on a strategy moves everything under it to the new name, and
  says how many orders and opening holdings that is. Renaming onto a strategy
  that exists merges the two. Renaming `hyperliquid` moves today's orders;
  orders placed later with no strategy are `hyperliquid` again.
- **History** on a fill lists its order's moves: from, to, who made each and
  when.

A strategy's name holds letters, digits, `-` and `_` only, at most 64, and is
never one of galata-markets' own words (`opening`, `orders`, `move`, `rename`,
`openings`, `client-ids`, `unattributed`). A name that is not allowed is
refused before anything is sent. If galata-markets refuses a change or does
not answer, the tab says so and keeps showing what it last stated.
