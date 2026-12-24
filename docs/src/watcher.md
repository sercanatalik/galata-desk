# Watcher

The open environment's
[galata-watcher](https://github.com/sercanatalik/galata-watcher) sends
Telegram alerts for the accounts it watches, while the desk is closed. The
Watcher section shows and edits what it alerts on, through the environment's
galata-markets, which passes the desk's requests on to the watcher. The desk
holds no watcher token, and never sends an alert itself. Which accounts the
watcher watches is chosen in [Settings](settings.md).

On the left, from the top:

- **Call levels**: **Add a level…**, edit, delete and re-arm. A new level
  points away from the last price ("above" or "below") unless you choose. A
  level fires once, then waits to be re-armed. An armed level shows its
  market's mark and how far away the mark is; a fired one shows when it fired.
- **Positions near liquidation**: a row for each position held, with its mark
  and whether it is clear or near, and how far away. These rows have nothing
  to edit.
- **Risk limits**: a row for each of the whole book's limits: within, close
  (from 85%), breached or not set, and whether the watcher reads the limits.
  The limits themselves are set in the environment's configuration
  ([Risk](risk.md)).
- **Alerts**: a switch for take-profit and stop-loss alerts on every ticker.
  When on, each TP or SL order that fills sends an alert. Where the watcher
  offers them, there are switches for a PnL summary every half hour, a market
  update every 15 minutes, and an alert when a watched market moves by a
  percentage you set.
- **Near liquidation**: the distance, from 2% to 50%. Liquidation alerts
  can't be switched off.
- **Health**: one line under these: when the watcher last checked, which
  accounts it watches (every account, or each by venue and alias), the
  configuration version and its last error. It turns amber once the watcher
  hasn't checked for three minutes.
- **Alert history**: hidden until you press "Alert history (N)" on the health
  line. It lists what the watcher sent, newest first, marked late or not
  delivered where that applies.

On the right is [Squawk](squawk.md), which speaks the watcher's messages.

Levels can also be added from the [Markets](markets.md) chart, a tile, or the
position panel's bell.

## Conflicts and outages

Each change is saved with the configuration version it was based on. If the
configuration changed elsewhere in the meantime, nothing is overwritten: the
section shows the newer one and says the change wasn't saved.

While the watcher can't be reached, or the environment does not forward to
one, the section shows what it last read, marked stale, and offers no edits.
