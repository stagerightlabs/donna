# Using Donna

Donna keeps a list of your work and tells you what needs attention, and why. This guide covers day-to-day use. For every flag and accepted value, run `donna <command> --help`.

## Check what needs attention

```bash
donna          # only what needs attention today
donna list     # everything open, in groups
```

Each item is in the first group that fits. The number with a period, such as `19.`, is what you type in other commands. `P1`, `P2` and so on are the order to do things in, which [you choose](#put-tasks-in-order). A reason is printed on the right when the group does not already say it.

| Group | Holds |
| --- | --- |
| TODAY | Planned for today, left over from a previous day, due today, overdue, or back from a snooze or a wait |
| WAITING | Waiting on a person, an event or another task |
| STALE | Started or marked `soon`, but untouched for 7 days |
| SOON | Due within 7 days, marked `soon`, or started |
| NEW | Not triaged yet |
| LATER | Everything else |
| SNOOZED | Hidden until a day you chose |

Work that you planned and did not finish stays in TODAY, with a reason such as "planned for yesterday". It stays until you finish it or choose again.

The last line counts the open items that are not printed. For `donna list`, those are the later and snoozed ones, and `donna list --all` prints them too.

A `↗` means that the item links to a file, folder or URL, and a short row ID such as `ENG-245` is printed. `donna show 3` prints any link in full, with `~` for your home folder.

In a terminal, long titles are cut to fit. A pipe or a file gets whole titles and no color. To turn color off in a terminal, set `NO_COLOR=1`.

## See what to do next

```bash
donna next      # the first task in TODAY
donna next 8    # make task 8 the first
```

`donna next` prints P1 with its link in full, and counts the rest of TODAY. Only [your order](#put-tasks-in-order) decides what is first, so the count also says how many of the others are overdue. When TODAY is empty, it chooses nothing for you.

`donna next 8` moves task 8 to P1. A task that is not in TODAY is planned for today first, which ends a snooze or a wait, as `donna today 8` does. `-p` shows the first task of one project, and does not work with a number.

## Find a task

```bash
donna find gate            # every open task with "gate" in it
donna find gate oil        # both words, in any order
donna find gate --all      # finished tasks too
```

This prints one short list. Each row has the number of the task, its title, its group and the reason. It looks in the title, the project, the link, and the person or event that a task waits on. Part of a word is enough, and capital letters don't matter.

Later and snoozed tasks are always printed. Finished ones are only counted, unless you use `--all`. `-p` looks in one project only.

## Copy a link

```bash
donna copy 3    # puts the link of task 3 on the clipboard
```

This copies the whole link and prints it. The path of a file or folder starts at `/`, with no `~` and no quotes. It works for a finished task too. In [triage](#triage) and `donna plan`, press `c`.

For a [plan](#choose-your-plan-folders), or a task that links to one, this copies the path of the file with the [next step](#see-how-far-a-plan-is). When there is no next step, it copies the path of the only file, or of the folder when that holds several.

On Linux, this needs a clipboard program: `wl-copy` from the package `wl-clipboard` for Wayland, or `xclip` or `xsel` for X11. macOS has one already. Without it, or over SSH, Donna prints the link and an error, so you can select it by hand.

## See what you finished

```bash
donna history          # the last 7 days
donna history --all    # everything
```

`donna` also has a DONE section with the tasks that you finished today. It is not there when there are none.

`donna history` groups finished tasks by day, with the newest first. The 7 days include today, and older tasks are only counted. `donna` and `donna history` both take `-p` for one project. Deleted tasks are not listed.

To bring back a task that you marked done by mistake, use `donna reopen 3`. `donna history` prints its number.

- **It continues where it was**, with the same deadline, day, project, snooze and wait. A day that has passed puts it in TODAY as a leftover.
- **It goes to the bottom of [the order](#put-tasks-in-order).**
- **Tasks that waited on it wait again**, and Donna lists them. A task that you started, planned, snoozed or gave a new deadline since then stays as it is.
- **A deleted task can't be reopened.**

## Add work

```bash
donna add "Call the printer"
donna add "Pay the rent" --due friday
donna add "Water the plants" --today
donna add "Review the plan" --soon --link plan.md
```

A task with a deadline, `--today`, `--soon` or `--later` is already triaged. Any other task starts in NEW.

To add many tasks in one step, [read them from a pipe](#use-donna-in-a-pipe) with `donna add -`.

A link is a row ID, a file, a folder or a URL. The path of a file or folder that exists is saved in full, so it works from anywhere. The same file always gets the same link: `..`, symlinks and a slash at the end are resolved. A path that does not exist yet is saved in full when it starts with `/`, `~/`, `./` or `../`. Any other text stays as you type it. `donna show 3` prints the link.

A day is `today`, `tomorrow`, a weekday, a number of days such as `3d`, or a date such as `2027-01-31`. A weekday is always after today, so `friday` on a Friday is a week away.

Every task has a number, such as `3`, at the start of its row. That is what you type in other commands. `--json` prints it as `task:3`, and you can type that form too.

## Correct a task

```bash
donna edit 3 --title "Call the new printer"
donna edit 3 --link ~/plans/new-name/plan.md    # after a file moved, for example
donna edit 3 --no-link                          # remove the link
```

These work on open tasks only. A new title or link does not count as working on the task: a stale task stays in STALE, and a snooze or a wait goes on.

## Delete a task

```bash
donna delete 3    # for a task that was added by mistake, or replaced
```

This removes the task for good, open or finished, and does not ask first. For work that you finished, use `donna done`.

For an open task, Donna prints the command that adds it again. The new task gets a new number and goes to the bottom of the order. It is not started, and it has no snooze or wait. The number of a deleted task is not used again.

A task that waited on it comes back to TODAY as "task:3 was deleted".

## Plan the day

`donna plan` plans the day in three short steps. Each one says what it is for and what to type.

1. **Clear what is left over.** It asks about each task that you planned for a previous day, and each one that is back from a snooze or a wait. The keys are the same as in [triage](#triage). A task that is overdue or due today is not asked about, because it stays in TODAY anyway.
2. **Add tasks.** It prints TODAY and SOON. Type the numbers of the tasks to add, such as `4 12`, or press Enter for none. They go below the tasks that are in TODAY already, in the order that you type them. The number of any other open task works too.
3. **Put them in order.** Type moves such as `4 p1`, and press Enter when the order is right.

A step with nothing to do says so and goes on to the next. Each answer is saved at once, so you can stop at any time with Escape or `q`, and run it again later the same day. `donna plan -p garden` plans only one project.

`donna plan` does not ask about NEW and STALE tasks. It ends with a count of them, and `donna triage` goes through them.

## Put tasks in order

```bash
donna rank 27 p1             # do task 27 first today, like donna next 27
donna rank 27 p2 -p garden    # make it second in a project
```

TODAY is numbered from `P1`. So is the list of one project, `donna list -p garden`. When you finish P1, the next task becomes P1.

- **There is one order for all tasks.** TODAY and each project show their part of it. When you rank a task in TODAY, its project changes to match.
- **Only you change the order.** A new task goes to the bottom. A deadline does not move a task in TODAY, but an overdue one has a red note.
- **A task keeps its place when it changes group.** Tasks that you put in order in a project arrive in TODAY in that order. Only `donna plan` puts them in the order that you type.
- **In a project, waiting and snoozed tasks have no number**, because you can't work on them yet. They go back to their old place when they return.
- **`p1` is a place, not a task.** Only `rank` accepts it, because the task in a place changes.

`donna -p garden` shows the project's numbers, so some can be missing: P2 may not be planned for today.

## Projects

```bash
donna add "Plant the bulbs" -p garden    # add a task to a project
donna edit 3 -p garden                   # move a task
donna edit 3 --no-project                # take it out again
donna -p garden                          # what needs attention today, in one project
donna list -p garden                     # everything open in one project
donna projects                           # every project with open tasks
```

`donna list -p` prints one list in [your order](#put-tasks-in-order), with no groups. The reason on the right says where each task stands. `-p` also works with `today`, `next`, `find`, `history`, `plan`, `triage` and `ui`.

A project is one word of up to 20 letters, digits, `-` or `_`. Capital letters don't matter. There is nothing to create first: a project exists while a task has it. A name that no task has is an error, so a typo does not look like an empty list.

`donna projects` counts the open tasks in each project, snoozed ones too, and how many are in TODAY. The last line counts the tasks with no project. `donna projects --all` adds the projects where everything is finished.

Moving a task to a project does not count as working on it. A stale task stays in STALE.

## Triage

`donna triage` shows each stale item, then each new one, and waits for one key:

| Key | Use it when |
| --- | --- |
| `t` | You want to do it today |
| `s` | It should happen in the next week or so |
| `l` | It can wait, and you only want it counted |
| `z` | You don't want to see it until a certain day. Enter alone means 3 days. |
| `w` | Somebody else has to act first, or another task has to be done first |
| `p` | You want to change its project. The same item then waits for an answer. |
| `c` | You want its link on the clipboard. The same item then waits for an answer. Only for items with a link. |
| `d` | It is finished |
| Space | You can't decide yet |
| `q` | You want to stop. Escape works too. |

Each answer is saved at once, so you can stop at any time.

A started item stays in SOON when you choose `later`. Snooze it instead to get it out of the way.

## See everything on one screen

`donna ui` fills the terminal with the groups of `donna list`, and shows the details of the selected task beside them, or below them in a narrow terminal.

Press `o` for your projects. It lists them with the counts of `donna projects`, and shows the tasks of the selected one. Enter opens that project as one list in [your order](#put-tasks-in-order), as `donna list -p` prints it, and Escape goes back. `donna ui -p garden` starts in a project.

The keys of [triage](#triage) work on the selected task. After an answer, the next task in the list is selected. These keys are different or new:

| Key | What it does |
| --- | --- |
| Up and Down, or `k` and `j` | Select another task. Space goes down too. |
| Page Up, Page Down, Home, End | Go further |
| `o` | Choose a project, or everything |
| `a` | Show the later and snoozed tasks too, or hide them again. In a project, only the snoozed ones are hidden. |
| `r` | Read everything again, after a change in another terminal or in a plan |
| `q` | Quit. Escape works too, except in a project that you chose with `o`, where it goes back. |

Each answer is saved at once. If you press `d` by mistake, `donna reopen` brings the task back.

## Work on an item

```bash
donna start 3                  # in progress
donna today 3                  # do it today
donna soon 3                   # do it in the next week or so
donna later 3                  # it can wait
donna edit 3 --due 2027-01-31  # or --no-due to remove the deadline
donna done 3
```

## Put an item off

```bash
donna snooze 3           # hide it for 3 days
donna snooze 3 monday    # hide it until Monday
donna wait 3 "Sam"       # move it to WAITING
donna wait 5 3           # hold task 5 until task 3 is done
```

- **A deadline beats a snooze or a wait.** The item is in SOON the day before its deadline, and in TODAY from the deadline on.
- **To follow up on a wait, snooze the item too.** It is hidden until that day, then comes back to TODAY as "still waiting on Sam".
- **A wait on a task ends when that task is done.** Task 5 comes back to TODAY as "task:3 is done", and `donna done 3` lists what is ready. If you also snoozed task 5, it stays hidden until its day.
- **A row ID works too.** `donna wait 5 ENG-245` waits for the task that links to that row. If no other task links to it, or several open ones do, nothing can end the wait, and Donna warns you.
- **Both take an item out of TODAY**, unless it is due today or overdue.
- **`start`, `today`, `soon` and `later` end a snooze or a wait.**

## Change several tasks at once

```bash
donna done 3 5 8
donna edit 3 5 -p garden
```

`done`, `start`, `reopen`, `today`, `soon`, `later`, `edit` and `delete` take several numbers. `edit` can't give several tasks one title or link.

Either all of them change or none do. When one can't be changed, Donna names it and saves nothing.

## Use Donna in a pipe

A `-` in place of the numbers reads the tasks from a pipe, so the output of one command can go into another.

```bash
donna find gate | donna soon -
donna list -p garden | donna snooze - monday
donna list | fzf -m | donna done -    # choose from a menu: Tab marks a task
```

`fzf` is a separate program, which you must install first.

| Command | Several numbers | `-` |
| --- | --- | --- |
| `done`, `start`, `reopen`, `today`, `soon`, `later`, `edit` | Yes | Yes |
| `snooze`, `wait` | No | Yes |
| `delete` | Yes | No, because it is permanent |

- **Donna reads its own rows**, and skips headings, counts and blank lines. A line that is only a number, such as `8` or `task:8`, works too.
- **A pipe with no task in it is an error**, such as a search that found nothing.
- **A numbered list from another program looks like rows.** `1. Buy milk` means task 1.
- **Use `donna list` or `donna find` as the source.** `donna` also prints what you finished today, and most commands refuse a finished task.

### Add tasks from a pipe

```bash
donna add - -p garden --soon < ideas.txt
grep '^- \[ \]' notes.md | sed 's/^- \[ \] //' | donna add -
```

`donna add -` adds a task for each line, and skips blank ones. `--due`, `--today`, `--soon`, `--later`, `--link` and `-p` apply to every task. Either all of them are added or none are.

Donna takes each line as it is. The second example removes the `- [ ]` from a markdown list first. Adding the same list twice makes every task twice.

## Back up, restore or wipe your tasks

```bash
donna export > ~/donna-$(date +%F-%H%M).json
```

See [Your Data](data.md) for how to restore a backup and how to delete everything.

## Choose your plan folders

```bash
donna source add folder ~/plans    # add a folder of markdown plans
donna source list                  # the folders on the list
donna source remove plans          # by its name, or its path
```

The list starts empty. Each plan in these folders becomes an item in your lists. Donna calls it a doc, with a number such as `doc:7`. **Donna only reads the files, and never changes them.** It moves them only when you ask, with [`donna done --trash`](#finish-a-plan).

- **A plan is a markdown file with a status line,** which starts with `**Status**:` or `**Status:**`. Donna skips any other file, such as a note. [You can choose other text](#choose-what-marks-a-plan).
- **A file directly in the folder is one doc.** A folder inside it is also one doc, with every plan in it. Hidden folders and symlinks are skipped.
- **A doc starts in NEW,** and most commands work on it: `donna soon doc:7`, `donna edit doc:7 --due friday`, or `donna wait 3 doc:7`. Its title is the first heading, or the name of the folder when that holds several plans.
- **You can rename or move a plan.** It keeps its number, deadline and place, and the links of your tasks follow it. Some disks don't save when a file was made. There, a renamed plan is a new doc.
- **When the files are gone, the doc is done.** If you bring them back, it is open again. `donna done doc:7` finishes it and leaves the files alone.

### Link a task to a plan

A task and its plan are one item when the task links to the plan:

```bash
donna add "Paint the shed" --link ~/plans/shed.md    # the file or folder of the plan
donna add "Paint the shed" --link ENG-28             # or a row ID in its name, such as eng-28-shed.md
```

- **The item has the title of the task and the number of the doc.** The number of the task works too, and so does the row ID: `donna done ENG-28`.
- **It keeps the deadline and other choices of the task.** If you made choices about both, those of the doc count, with the earlier deadline.
- **Finishing it finishes both,** and so does moving the plan out of your folders.
- **When it is not clear, they stay apart.** This happens when two open tasks link to one plan, or when the row ID is in the names of two docs.
- `donna delete` removes the task and leaves the plan. `donna edit --no-link` separates them, and the task takes the choices along.

### See how far a plan is

`donna show doc:7` also counts the steps of each plan, and prints the next one:

```text
  Plan     ~/plans/shed/shed-pr2.md
           3 steps: 1 done, 1 not started, 1 blocked
           Step 3: Paint · Blocked by Step 2.

  Next     PR 2, step 2: Buy paint
```

- **A step is a heading with a status line under it.** Donna reads the first words of the status: `Done`, `Not started` or `Blocked`. `Not started. Blocked by Step 2.` is blocked too. Any other status, such as `In progress`, is printed as you wrote it.
- **The next step is the first one that is not done or blocked,** in the first plan that has steps left. When all of those are blocked, Donna says so, and does not go on to the next plan.
- **Several plans in one folder need a number in their file names,** so that their order is clear. That is `pr2` or `pr-2`, or a number right after the name of the source folder, such as `garden-3-pond.md` in `garden`. Without one kind of number in every name, there is no next step.
- **An edit of a plan counts as work on it,** so the doc is not stale.

### Finish a plan

```bash
donna done doc:7            # leaves the files where they are
donna done doc:7 --trash    # and moves them to the trash
```

- **Donna counts the steps that are still open,** but finishes the plan anyway.
- **A finished plan stays done** while its files are there. When you add a new plan to its folder, it is open again.
- **`--trash` moves the file of the plan, or its whole folder with every note in it,** and prints each file. It uses the trash of your desktop, so you can restore them. When that fails, nothing changes.
- **`--trash` takes one plan at a time,** or a task that links to one. It refuses any other task, because a link can name any file. In triage, `d` never moves a file.
- **`donna reopen` does not bring files back.** Restore them from the trash first.

On Linux, `--trash` needs `gio`, which most desktops have, or `trash-put` from the package `trash-cli`. On macOS, it needs the command `trash`, which is in macOS 15.

### Change the list of folders

- A folder counts with everything inside it, so a folder inside another source is refused.
- Removing a source hides its docs. They come back, with their deadlines, when you add it again.
- A folder that was moved or deleted stays on the list, marked `missing`. Donna warns you, and its docs stay as they were.

You can also edit [`sources.toml`](data.md) by hand. Donna keeps your comments. Each path starts with `/` or `~/`:

```toml
[[folder]]
path = "~/plans"
```

### Choose what marks a plan

If your plans look different, add `plan_markers` to their folder in `sources.toml`:

```toml
[[folder]]
path = "~/plans"
plan_markers = ["Status:", "## Status"]
```

- **A file is a plan when one of its lines starts with one of these texts.** They replace the usual ones, and capital letters count. A line in a list, such as `- Status: done`, counts too. Example code does not.
- **With `plan_markers = []`,** every markdown file in the folder is a plan.
- **A doc whose file is not a plan any more is hidden,** not done. It comes back, with its deadline, when the file is a plan again.

### Give a folder a project

New docs can start in a [project](#projects). Add `project` to their folder in `sources.toml`:

```toml
[[folder]]
path = "~/plans/garden"
project = "garden"
```

- **It counts once, when Donna first sees a plan.** After that, change the project with `donna edit doc:7 -p home`, and Donna leaves it alone. The docs you have already do not move.
- **A new doc still starts in NEW,** because this is not a decision about when to do it.
- **The project of a task counts more.** When a task links to the plan, the item has the project that you gave the task.

## Open Donna in a tmux popup

Add this to `~/.tmux.conf`, and prefix `a` opens Donna on top of your work. It leaves a prompt open for the next command, and Ctrl-D closes it.

```tmux
bind a display-popup -E -w 80% -h 80% 'donna; exec "$SHELL"'
```

## Use Donna in a script

Every command except `triage`, `plan` and `ui` takes `--json`.

```bash
donna today --json | jq -r '.items[] | "\(.ref) \(.reason)"'
```

`donna today --json` has the open tasks in `items`, and what was finished today in `done`. `donna list --json` includes the later tasks, but needs `--all` for the snoozed ones. `donna find --json` needs `--all` for the finished ones. `donna next --json` prints one task, or `null`. The JSON can still change.

With one number, a command that changes a task prints that task. With several, or with `-`, it prints them in `items`, even when a pipe has only one. `donna add -` does the same.

`donna done --json` and `donna delete --json` print the task, and the tasks that it released in `released`. For a plan, `done` adds the number of steps left in `open_steps`, and with `--trash`, the files in `trashed`. `donna reopen --json` has the tasks that wait on it again in `held`.

| Exit code | Means |
| --- | --- |
| 0 | Success |
| 1 | Failure, such as a task that does not exist |
| 2 | Bad usage, such as an unknown flag or date |
