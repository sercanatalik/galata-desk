# Fixtures

- `risk_measurement_strategies.json`: a measurement of the book with each
  strategy's risk, as galata-markets serves galata-risk's (`add-strategy-risk`).
  The figures are invented.
- `tailscale/`: `tailscale status --json` as this Mac's Tailscale app answers
  it when running, stopped and signed out, with invented names.
- `watcher/`: galata-watcher's answers, as its own `README.md` there says.

The answers recorded from Hyperliquid's public API and the signing vectors
went with the desk's own venue client and signer: the desk reads and orders
only through galata-markets.
