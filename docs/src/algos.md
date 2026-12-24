# Algos

![Algos](images/algos.png)

The open environment's algos, real and paper: every algo in a column on the
left, the one chosen in detail on the right. The figures in the picture are
invented.

**Everything shown is galata-markets'.** The section reads it every three
seconds and keeps no state of its own about an algo. A read that fails leaves
the last figures on screen, said to be old. A paper account is shown here
only, with the algo that trades it.

## The cards and the list

- **The real algos' card** adds up each real algo's own PnL over 24 hours, 7
  days, 30 days and all time, and what they hold now, with each algo's share
  of the whole. A figure that cannot be read is not added, and the total names
  the algo it leaves out.
- **The paper algos' card** shows 7 days and the current epoch, which runs
  from the paper account's last reset. Paper figures are never added to the
  real total.
- **The list** shows the real algos first, then the paper ones, and says how
  many need attention. It opens on the first that does.

Each state has a shape and a word:

| Shape | State |
|---|---|
| ● | Running, or starting |
| ◐ | Paused |
| ▲ | Needs attention: not reporting, or failed |
| □ | Disabled, or unknown where its status is not served |

## The detail

- **The header**: the algo's name, marked **REAL** or **PAPER**, its state,
  its account, strategy and run, and a paper algo's epoch. Where it needs
  attention, a banner says in one sentence what is wrong and what that means.
- **Four checks**. One that is wrong is amber, with a triangle:
  - **Runner**: when it last reported, and whether it agrees with its record.
  - **Market data**: when it last read any.
  - **Orders**: how many are resting, and whether any is stuck by the algo's
    own check.
  - **Account**: a real account is trading or halted, with when its guard
    last checked or cancelled, and what galata-exec states of its TP/SL and
    TWAP support where it does. A paper account shows its epoch.
- **Made and done**: the PnL, fills, orders and the algo's own counters, for
  one period: 24 hours, 7 days, 30 days, or all time (the epoch, for a paper
  algo).

Beneath are the tabs:

- **Now**: what it holds, with the USD value and unrealised PnL of each and a
  net row, then its resting orders, each with the algo's own check of it, or
  "no check stated" where its runner gives none.
- **Past trades**: each with its order's id.
- **Limits**: gross first, then the limits per order and per instrument, what
  is held against them, the share used and who set them. A holding at 85% of
  its cap or more is marked.
- **Params**: whatever the algo's runner declared, by group: the value in
  use, the default, the allowed values, who set it, when a change applies and
  which way is riskier. The desk knows no param by name.
- **Changes**: every change to the algo, with the login that made it where it
  was made through the desk.

## Controls

**Pause** and **Resume**, **Enable** and **Disable**, the edits of Limits and
Params, and one more by the kind of algo:

- **Halt account**, for a real algo. It stops every order on the algo's
  account, not only the algo's: galata-exec cancels every open order there and
  places none until the account is resumed. The desk offers no resume: that is
  the operator's.
- **Reset paper account**, for a paper algo, and only while it is disabled.
  It begins a new epoch from the starting cash you enter; earlier epochs stay
  readable.

How they behave:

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
