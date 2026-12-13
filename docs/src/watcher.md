# Watcher

The open environment's
[galata-watcher](https://github.com/sercanatalik/galata-watcher) sends
Telegram alerts for the accounts it watches, while the desk is closed. The
Watcher section shows and edits what it alerts on, through the environment's
galata-markets, which passes the desk's requests on to the watcher. The desk
holds no watcher token, and never sends an alert itself. Which accounts the
watcher watches is chosen in [Settings](settings.md).

From the top:

- **Call levels**: add, edit, delete and re-arm. A new level points away from
  the last price ("above" or "below") unless you choose. A level fires once,
  then waits to be re-armed.
- **Stop alerts**: one switch for take-profit and stop-loss alerts on every
  ticker. When on, each TP or SL order that fills sends an alert.
- **Near liquidation**: the distance, from 2% to 50%. Liquidation alerts
  can't be switched off.
- **Health**: one line at the bottom: when the watcher last checked, which
  accounts it watches (every account, or each by venue and alias), the
  configuration version and its last error. It turns amber once the watcher hasn't checked for
  three minutes.
- **Alert history**: hidden until you press "Alert history (N)" on the health
  line. It lists what the watcher sent, newest first, marked late or not
  delivered where that applies.

Levels can also be added from the [Markets](markets.md) chart, a tile, or the
position panel's bell.

## Conflicts and outages

Each change is saved with the configuration version it was based on. If the
configuration changed elsewhere in the meantime, nothing is overwritten: the
section shows the newer one and says the change wasn't saved.

While the watcher can't be reached, or the environment does not forward to
one, the section shows what it last read, marked stale, and offers no edits.
