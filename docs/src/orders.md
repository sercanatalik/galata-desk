# Orders

Every order, amendment, cancel and close is one request to the open
environment's galata-markets. It checks the request against your login's
limits; galata-exec signs it and sends it to the venue. The desk signs
nothing and holds no key.

**Nothing is sent until you confirm** a dialog that names what will change,
the account and the environment. Where an action cannot be sent (the
environment not answering, an algo's account, a halted account) its control
says why.

## Order ticket

**Buy / Long** and **Sell / Short** in the [Markets](markets.md) section open
the order ticket. It is the one control in the app that can open or add to a
position. Options are watched in Markets, not traded.

- **The account.** The venue follows the market; you choose which of that
  venue's accounts to trade from, and the desk remembers the last one per
  venue. Each is marked **REAL**. An algo's account is listed and cannot be
  chosen. Where no account on the venue takes your login's orders, the ticket
  says so.
- **Market** fills at once at no worse than 5% from the mid, or not at all.
  **Limit** rests at your price (**Mid** fills in the mid).
- Size is entered in **USD** by default, or in the coin. Dollars become a
  coin size rounded down to the market's size step, and that coin size is
  what is sent.
- **The share buttons** (25/50/75/100%) size from your login's order limit,
  which the ticket states. Where the environment states no order limit for
  your login, they are disabled and the ticket says why.
- **Quick** buttons ($5k, $10k and $25k unless changed in
  [Settings](settings.md)) fill in that many dollars of order value.
- **Reduce only**, and an optional **take-profit / stop-loss** carried by the
  order and taking effect once it fills.
- **Strategy**: the name the order is booked under. Left empty, the order is
  **By hand (desk)**, filed under the venue's name. A name holds letters,
  digits, `-` and `_` only, at most 64.
- The ticket shows the position, the leverage where one is held, the order's
  value and its share of your login's order and holding limits. It checks
  the size step, price precision, the venue's minimum and the take-profit and
  stop-loss sides before sending. One line says exactly what will be sent, and
  the button names it in dollars: **Review: Buy $10,000 BTC**.
- After you confirm, the ticket shows the answer: filled with its average
  price, resting, refused with the reason, or unknown. Where it is unknown,
  check your positions and orders before sending it again. Each order carries an
  id of its own, so an order sent again under the same id is not placed
  twice.

## Open orders

From the Portfolio **Open orders** tab, **Live orders** in Markets, or a
market's position panel:

- **Cancel** an order, or **Cancel all**. In the position panel, Cancel all
  covers only that market.
- **Amend** a limit order's price and size, checked as a new order is.

Only your own orders carry these controls. An algo's order, or one placed
outside Galata, is shown and labelled, with no control.

## Positions

From the Portfolio **Positions** tab, or a market's position panel. A close
is one reduce-only order on the position's own account, so it can never add
to a position or reverse it.

- **Market** closes at once, at no worse than 5% from the mid. The dialog
  shows that worst price.
- **Limit** places a resting close at your price.
- Close part or all of a position, by size or 25/50/75/100%.
- **Close all** closes every position of an account at market, reported
  together.
- **TP/SL** sets one take-profit and one stop-loss per position. Each covers
  the whole position, whatever its size when it triggers, and closes it at
  market. Changing a level amends it in place, never cancelling it first, so
  the position is never left without its stop. Clearing one cancels it. Only
  the desk's own levels can be changed here; one an algo or someone outside
  Galata placed is shown and left as it is.

## What protects an order

- galata-markets checks each request against your login's limits: its order
  size, its holding per instrument, its price band and its rate.
- A take-profit or stop-loss you place keeps resting through galata-exec's
  restarts, its guard and a halt of the account.
- **If exec stops**, on every open order, says what becomes of it when
  galata-exec stops. Your take-profits and stop-losses on a shared account
  keep resting, and so does an order placed outside Galata. Every other
  Galata order is cancelled, and on an algo's account all of them are.
- The desk shows the answer it gets. When none comes back, it says the
  outcome is unknown and reloads. It never retries on its own. The order may
  have gone through, so check your positions and orders before you send it
  again.
