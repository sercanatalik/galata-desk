# Algos

The open environment's algos, real and paper: every algo in a column on the
left, the one chosen in detail on the right.

```text
  +-- algos ---------+-- a1 ------------------- [pause] [power] [reset] --+
  | (o) a1  Running  |  Running . s1 . paper/p1 . market 3 s ago          |
  | (!) a2  Not rep. |  +--24 hours--+ +--1 week--+ +--1 month--+ +-All-+ |
  | ( ) a3  Disabled |  |   +$12.40  | |  +$80.10 | |  -$20.00  | | ... | |
  |                  |  +------------+ +----------+ +-----------+ +-----+ |
  |                  |  [Overview] [Limits] [Params]                      |
  +------------------+----------------------------------------------------+
```

The figures in the sketch are invented.

**Everything shown is galata-markets'.** The section reads it every three
seconds and keeps no state of its own about an algo. A read that fails leaves
the last figures on screen, said to be old. A paper account is shown here
only, with the algo that trades it.

## The detail

- **The header**: the algo's state (running, paused, disabled, not
  reporting), its strategy and account, and how fresh its market data is.
- **PnL** over 24 hours, a week, a month and all time.
- **Overview**: what it holds now, its activity by period, its past trades
  and its orders.
- **Limits**: the defaults and gross, then each class of its scope with its
  figures, and each instrument's holding against its cap. A holding at 85% of
  its cap or more is marked as needing attention.
- **Params**: whatever the algo's runner declared, by group: the value in
  use, the default, the allowed values, how it is set, when it applies and
  which way is riskier. The desk knows no param by name.

## Controls

**Pause** and **Resume**, **Enable** and **Disable**, **Reset PnL**, and the
edits of Limits and Params.

- **Every control asks first and is sent once.** The dialog says what will
  happen in plain words; the strip under the controls says what did. A write
  that gets no answer is said to be unknown, and is never sent again.
- **A switch is not done until the runner follows it.** galata-markets
  answers when the algo's record is changed; the section then waits for the
  runner's own status to agree, and says when it does.
- **An edit says what it will do before it is sent**: applies now, at the
  next start, needs the algo disabled, or is not allowed. **Review changes**
  confirms what may go now; what needs the algo disabled is offered next, as
  one sequence: disable, change, and enable again where you choose.
