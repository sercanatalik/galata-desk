# Portfolio

![Portfolio](images/portfolio.png)

Every real account the open environment trades, on every venue, in one view.
The figures in the picture are invented.

## The cards

- **Account value**, with how many accounts on how many venues, and each
  account's value beneath.
- **PnL, 24 hours**, and as a share of the book's value a day ago.
- **Margin used**, as a share of the value, with the nearest liquidation: how
  far away it is and in which market.
- **Protective orders** resting, by kind: stops and take-profits.

A figure that cannot be worked out reads **unknown** and says why. Beside the
cards is a chart of value or PNL over 24 hours, 7 days or 30 days; it opens on
value over 30 days, and says where the history begins when that is inside the
period.

## The tabs

- **Positions**, grouped by account. Each group is headed by its account,
  marked REAL, with its venue, whether it is the master or a sub-account, and
  its net and gross. It ends with a **Net** row, and the table with a
  **Whole book** line. Each position has its **TP / SL** and **Close**, and
  **Close all** is above the table.
- **Open orders**, with **Cancel**, **Cancel all** and **Amend**. Each order
  says who placed it, and **If exec stops**: whether it keeps resting or is
  cancelled when galata-exec stops
  ([Orders](orders.md#what-protects-an-order)).
- **Balances**.
- **Who made it, 24 hours**: the closed PnL, less fees, of the last day's
  fills, by who placed the order: by hand from the desk, the real algos, or
  outside Galata. Fills whose maker is not stated are counted apart as
  unknown. Unrealised PnL is not counted: it has no maker.
- **Algo performance**: each real algo's state, account, PnL over 24 hours, a
  week, a month and all time, its trades and what it holds now, then the
  total. **Open Algos** opens that section.

**USD equivalent** counts a perpetual at its full size, and an option at its
size times its delta times the underlying's mark, so a long put counts as
short. An option whose delta or underlying mark is not stated is left out of
net and gross, and the group's heading says so.

Only your own orders and levels carry controls. An algo's order, or one
placed outside Galata, is shown and labelled, with no control. What the
controls do is under [Orders](orders.md).

A paper account is not part of the book: it is shown in [Algos](algos.md),
with the algo that trades it.
