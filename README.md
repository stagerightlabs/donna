# Donna

A personal triage CLI. One command says what needs attention now, and why.

Donna is at an early stage. Today it keeps personal tasks, and the commands can still change.

```bash
donna add "Pay the rent" --due friday
donna              # what needs attention now
donna list         # everything open, in groups
donna triage       # sort new and stale items, one key each
donna done 1
```

See [Using Donna](docs/usage.md) for the groups, snoozing, triage and scripts.

## Install

```bash
cargo install --path .    # installs `donna` to ~/.cargo/bin
```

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
