# Environments

An environment is one galata-markets on one of your devices: production, a
development machine, any deployment of a Galata stack you run. The desk shows
one at a time, and everything on screen is that environment's.

```text
   this Mac                                   one of your devices
 +--------------+    Tailscale login     +---------------------------+
 | galata-desk  | ---------------------> | Tailscale Serve           |
 |              |   (no token, no key)   |   -> galata-markets       |
 +--------------+                        |        -> galata-exec     |
        |                                |        -> galata-watcher  |
        | reads Tailscale's own status   |        -> voice service   |
        v                                +---------------------------+
   your devices, online
```

## Finding them

The desk reads this Mac's Tailscale status and asks each of your online
devices whether galata-markets answers there. Each that does is listed under
the name it gives itself, with whether it trades real accounts and how its
services report. An environment that does not admit this Mac's Tailscale
login is listed, and says so.

Where nothing can be opened, the chooser says why, in its own words:

- Tailscale is not installed on this Mac;
- Tailscale is stopped on this Mac;
- Tailscale is signed out on this Mac;
- no device of yours on the tailnet answered as galata-markets;
- the environments found do not admit this login.

## Opening one

Choose an environment to open it. Its name is shown in the top bar, marked
**REAL ACCOUNTS** where it trades them, and in every confirmation the desk
asks for. The desk remembers the last environment you opened.

No address, token or key is entered or stored. galata-markets admits this Mac
by the Tailscale login of the device that asks, which Tailscale Serve states
for each request.

## Switching

**Switch** in the top bar returns to the chooser. It closes every stream and
drops every section of the environment you leave before another opens:
nothing of one environment is ever shown in another. An action waiting for
an answer is waited for, or left to you, before the switch.

## When an environment stops answering

The last figures stay on screen with the time they were read, and the top bar
says the environment is not answering. Every control that would send
something is disabled, and says why, until it answers again.
