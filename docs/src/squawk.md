# Squawk

The watcher's messages, spoken as they arrive. The open environment's voice
service makes a clip of each message, and the desk plays them, whichever
section is showing. The desk reaches the voice service through the
environment's galata-markets, like the watcher.

## What is played, and in what order

- **Risk interrupts**: its clip plays at once, stopping any other, a replay
  included. What it stopped does not resume. A second risk clip waits for the
  first.
- **Ops and algos wait their turn**, in order of arrival.
- **Markets and book speak only the latest**: a newer one replaces an older
  one still waiting.
- An entry the service marked unspoken, or one with no clip, is listed and
  never played by itself; so is one of a topic switched off.
- **After a gap** (the Mac slept, the app was closed, the service could not be
  reached) only risk clips under ten minutes old are played; the rest are
  listed as missed, and a notice says how many.
- A replay holds new arrivals back, except risk.
- With the sound muted, clips pass through as if heard.

## The panel

Squawk has no section of its own. Its panel is on the right of
[Watcher](watcher.md), and the footer under every section says whether it is
on or muted and what it spoke last; pressing that opens Watcher.

- **Topics**: four switches, for market updates, algo trades, book and risk
  alerts, and ops messages. Book and risk share one switch. **Mute all**
  silences everything.
- **Playback**: pause, skip, go back, clear the queue, set the volume, and
  **Replay last**. Choose any entry in the day's list to hear it again.
- **Voice service**: whether it answers and its models are ready, and whether
  a market update names three movers or five.

The topic switches, and where Squawk left off, are kept for each environment.
One not opened before starts with the switches last used. Switching
environment stops the clips at once, and nothing queued carries over.

Nothing about an algo is sent to the voice service: the desk reads its feed
and its clips, and writes one setting of Squawk's own, how many movers a
market update names.
