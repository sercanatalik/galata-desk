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
devices whether galata-markets answers there. The chooser lists each under
the name it gives itself, with one tag and a line on how its services report:

- **REAL ACCOUNTS**: it trades real accounts, or does not say whether it does.
- **PAPER ONLY**: it trades paper accounts only.
- **NOT ANSWERING**: it is on the tailnet, but its health check did not answer.

An environment that does not admit this Mac's Tailscale login is listed, and
says so.

**What this sign-in allows** states what the environment you pick grants your
login: what it may read, whether it may switch algos, whether it may halt an
execution account, and which accounts it may place real orders on. An
environment that does not state its grants says so, and the panel lists what
the desk is built to do instead. Any device signed in to the tailnet as you
has the same rights.

Where nothing can be opened, the chooser lists every cause it checks and
marks the one that applies, with what to do:

- Tailscale is not installed on this Mac, or cannot be read;
- Tailscale is stopped on this Mac;
- Tailscale is signed out on this Mac;
- no device of yours on the tailnet answered as galata-markets;
- the environments found do not admit this login.

## Opening one

Press **Open** beside an environment's name to open it. Its name is shown in
the top bar, marked **REAL ACCOUNTS** where it trades them, and in every confirmation the desk
asks for. The desk remembers the last environment you opened and offers it
first. At the next start it opens that one by itself only if it states that it
trades no real account; any other always waits for your choice.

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
