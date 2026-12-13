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

## The section

Each topic can be switched on or off, the volume set and any entry replayed.
Where it left off is kept for each environment, since each voice service
numbers its own entries.

Nothing about an algo is sent to the voice service: the desk reads its feed
and its clips, and writes one setting of Squawk's own, how many movers a
market update names.
