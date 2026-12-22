# Donna

A personal triage CLI. One command says what needs attention now, and why.

Donna is at an early stage. Today it sorts personal tasks into groups, and the commands can still change.

```bash
donna add "Review the plan" --link plan.md   # a link is a row ID, file or URL
donna add "Pay the rent" --due friday        # or today, tomorrow, 3d, 2026-01-31
donna                                        # what needs attention now
donna list                                   # everything open, in groups
donna list --all                             # later and snoozed items too
donna show task:1
donna set task:1 --urgency soon              # now, soon or later
donna snooze task:1 friday                   # hide it, unless its deadline comes first (default: 3d)
donna wait task:1 "Sam"
donna start task:1
donna triage                                 # answer for new and stale items, one key each
donna open task:1                            # opens a linked file in the viewer
donna done task:1
```

`1` is a short form of `task:1`. Every command except `triage` takes `--json`.

## Groups

Each item is in the first group that fits, and the list says why.

| Group | Holds |
| --- | --- |
| NOW | Overdue or due by tomorrow, back from a snooze, or marked `now` |
| WAITING | Waiting on a person or event |
| STALE | Started or marked `soon`, but untouched for 7 days |
| SOON | Due within 7 days, marked `soon`, or started |
| NEW | Not triaged yet |
| LATER | Everything else, shown only as a count |

A snoozed item is only a count until its day arrives. `donna list --all` prints the later and snoozed items too. A new urgency or `start` ends a snooze or a wait. To follow up on a wait, snooze the item too: it comes back to NOW on that day.

## Files

| File | Holds |
| --- | --- |
| `~/.local/share/donna/donna.db` | The tasks |
| `~/.config/donna/config.toml` | Settings (optional) |

Set `DONNA_HOME` to a folder to keep both files there instead.

The one setting is the program that shows a file. The default is [Leaf](https://github.com/RivoLink/leaf):

```toml
viewer = ["leaf"]
```

When the viewer is not installed, Donna uses `$PAGER`, and with no pager it prints the path.

## Development

```bash
cargo run                                   # run from source
cargo test --features fixtures              # run the tests
cargo clippy --all-targets --all-features -- -D warnings   # lint
cargo fmt                                   # format
cargo install --path .                      # install `donna` to ~/.cargo/bin
```

A fresh clone must run `git config core.hooksPath .githooks` to check commit messages.

To try Donna without your own data, fill a folder with invented tasks and export the line that it prints:

```bash
cargo run --example sandbox --features fixtures -- /tmp/donna-sandbox
```

Tests and examples use invented data only. Never commit real tasks, rows or plans.

## Commit Messages

This project uses [Conventional Commits (with scope)](https://www.conventionalcommits.org/en/v1.0.0/#commit-message-with-scope)
for commit messages and pull request titles. This clarifies the work done in each commit and allows changelogs to be generated for releases.

The format is `type(scope): description`. For example:

```bash
feat(lambda): add new lambda function to handle data processing
```

For the type of work please use one of the following:

- `feat`: A new feature
- `fix`: A bug fix
- `docs`: Documentation only changes
- `style`: Changes that do not affect the meaning of the code (white-space, formatting, missing semi-colons, etc)
- `refactor`: A code change that neither fixes a bug nor adds a feature
- `perf`: A code change that improves performance
- `test`: Adding missing tests or correcting existing tests
- `chore`: Changes to the build process or auxiliary tools and libraries
