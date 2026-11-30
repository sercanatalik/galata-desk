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
- **Gross exposure**: every holding across every venue, before netting:
  perpetuals, options by their delta, and spot balances and collateral.
- **Largest factor**: the factor with the largest share of the VaR.
- **Factors**: every position on one underlying, netted across venues, with
  its exposure, its component of the VaR and its share. A Derive option
  counts by its stated delta, which Derive states per contract.
- **Strategies**: each strategy across the book's accounts, summed by its
  name, with its VaR alone (as if it were the whole book) and its share of
  the book's VaR, in USD and as a percentage. A strategy that hedges the book
  has a negative share, and the table says it hedges. The shares add up to
  the book's VaR: what no strategy accounts for, such as a fill between two
  reads, is listed as unattributed. Beneath them, the diversification: how
  much less the book's VaR is than the strategies' VaRs alone added up. While
  any strategy cannot be measured, no strategy's figures are shown, and the
  table names each one and why. galata-risk states every one of these; the
  desk computes none.
- **Spot, perpetual and options**: each factor's exposure in USD by how it
  is held (spot balances and collateral, perpetuals, options' delta) and
  their net, with each holding by venue and account beneath it. The net is
  the exposure the VaR is measured with, so a spot balance beside a
  perpetual on one ticker shows whether the two hedge or add up.
- **Options, beside the VaR**: where the book holds options, the 1-day
  gamma loss at 99% (half the options' gamma times the square of a 99%
  move) and the vega loss at a stated rise or fall in implied volatility
  (5 points unless the galata-datawatch machine sets another), per
  underlying and in total. Neither is added to the VaR.
- **Stablecoins**: USDC and the like, listed with no price risk.
- **Limits**: each limit's state (`not set`, `within`, `breached` or
  `unmeasured`). Limits are set on the galata-datawatch machine, not here.
- **When it was measured.** galata-risk measures when a position changes and
  at least every five minutes. A measurement more than fifteen minutes old
  says galata-risk may have stopped.

A measurement from a galata-risk older than these figures shows the VaR,
gross and factors as before, and says the breakdown and the option figures
are not measured.

## A book that cannot be measured

When a held market has no daily history, or no price, the book is not
measured: the section names each position and why, and shows no VaR.

## Reading

The section asks galata-markets every 30 seconds while an account is
connected. When an answer fails, the last measurement stays on screen with
the reason; with none yet, the section says why there is nothing to show:
galata-markets did not answer, refused the token, or has no measurement yet.
