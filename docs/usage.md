# Using Donna

Donna keeps a list of your work and tells you what needs attention now, and why. This guide covers day-to-day use. For every flag and accepted value, run `donna <command> --help`.

## Check what needs attention

```bash
donna          # only what needs attention now
donna list     # everything open, in groups
```

Each item is in the first group that fits. The number beside it is what you type in other commands. A reason is printed on the right when the group does not already say it.

| Group | Holds |
| --- | --- |
| NOW | Overdue or due by tomorrow, back from a snooze, or marked `now` |
| WAITING | Waiting on a person or event |
| STALE | Started or marked `soon`, but untouched for 7 days |
| SOON | Due within 7 days, marked `soon`, or started |
| NEW | Not triaged yet |
| LATER | Everything else |
| SNOOZED | Hidden until a day you chose |

The last line counts the open items that are not printed. For `donna list`, those are the later and snoozed ones, and `donna list --all` prints them too.

A `↗` means that the item links to a file or URL, and a short row ID such as `ENG-245` is printed. `donna show 3` prints any link in full.

In a terminal, long titles are cut to fit. A pipe or a file gets whole titles and no color. To turn color off in a terminal, set `NO_COLOR=1`.

## Add work

```bash
donna add "Call the printer"
donna add "Pay the rent" --due friday
donna add "Review the plan" --soon --link plan.md
```

A task with a deadline or `--soon` is already triaged. Any other task starts in NEW.

A link is a row ID, a file or a URL. `donna open 3` shows a linked file in your viewer. For any other link, use `donna show 3`.

A day is `today`, `tomorrow`, a weekday, a number of days such as `3d`, or a date such as `2027-01-31`. A weekday is always after today, so `friday` on a Friday is a week away.

Every item has a ref, such as `task:3`. Lists print it as `3`, and you can type either form.

## Triage

`donna triage` shows each stale item, then each new one, and waits for one key:

| Key | Use it when |
| --- | --- |
| `n` | It needs attention today |
| `s` | It should happen in the next week or so |
| `l` | It can wait, and you only want it counted |
| `z` | You don't want to see it until a certain day. Enter alone means 3 days. |
| `w` | Somebody else has to act first |
| `d` | It is finished |
| Space | You can't decide yet |
| `q` | You want to stop. Escape works too. |

Each answer is saved at once, so you can stop at any time.

A started item stays in SOON when you mark it `later`. Snooze it instead to get it out of the way.

## Work on an item

```bash
donna start 3                  # in progress
donna set 3 --urgency later    # now, soon or later
donna set 3 --due 2027-01-31   # or --no-due to remove the deadline
donna done 3
```

## Put an item off

```bash
donna snooze 3           # hide it for 3 days
donna snooze 3 monday    # hide it until Monday
donna wait 3 "Sam"       # move it to WAITING
```

- **A deadline beats a snooze.** An item due by tomorrow is in NOW, even when it is snoozed.
- **To follow up on a wait, snooze the item too.** It is hidden until that day, then comes back to NOW as "still waiting on Sam".
- **`start` or a new urgency ends a snooze or a wait.**

## Use the tmux popups

These keys come from Ryan's dotfiles, not from Donna.

| Keys | Opens |
| --- | --- |
| Prefix `a` | The installed Donna, with your real tasks |
| Prefix `A` | A build of your checkout, with invented tasks and a yellow border |

Each popup runs `donna`, then leaves a prompt open for the next command. Escape, `q` or Ctrl-D closes it. In the second popup, `reset` replaces the invented tasks with a fresh set.

## Use Donna in a script

Every command except `triage` takes `--json`. With it, Donna never prompts or opens another program.

```bash
donna next --json | jq -r '.items[] | "\(.ref) \(.reason)"'
```

`donna list --json` includes the later items, but needs `--all` for the snoozed ones. The JSON can still change.

| Exit code | Means |
| --- | --- |
| 0 | Success |
| 1 | Failure, such as a task that does not exist |
| 2 | Bad usage, such as an unknown flag or date |
