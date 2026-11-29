# Risk

The whole book's risk across every venue, as galata-markets serves it. The
desk computes no risk figure and asks no venue for one: galata-risk measures
the book, and the section shows its newest measurement. The section only
reads data: it has no control that trades.

**Connect galata-markets first**, in [Settings](settings.md), with its address
and the desk's token. Until then the section says where to do it.

## What it shows

- **1-day VaR 99%**: how much the book could lose in a day at 99%, from
  galata-quant's EWMA covariance (λ 0.94) over the held factors' daily
  returns.
- **Gross exposure**: every position across every venue, before netting.
- **Largest factor**: the factor with the largest share of the VaR.
- **Factors**: every position on one underlying, netted across venues, with
  its exposure, its component of the VaR and its share. A Derive option
  counts by its stated delta, which Derive states per contract.
- **Limits**: each limit's state (`not set`, `within`, `breached` or
  `unmeasured`). Limits are set on the galata-datawatch machine, not here.
- **When it was measured.** galata-risk measures when a position changes and
  at least every five minutes. A measurement more than fifteen minutes old
  says galata-risk may have stopped.

## A book that cannot be measured

When a held market has no daily history, or no price, the book is not
measured: the section names each position and why, and shows no VaR.

## Reading

The section asks galata-markets every 30 seconds while an account is
connected. When an answer fails, the last measurement stays on screen with
the reason; with none yet, the section says why there is nothing to show:
galata-markets did not answer, refused the token, or has no measurement yet.
