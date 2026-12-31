# Donna

A personal triage CLI. One command says what needs attention now, and why.

Donna is at an early stage. Today it keeps tasks, and the commands can still change.

```bash
donna add "Pay the rent" --due friday
donna              # what needs attention today
donna list         # everything open, in groups
donna plan         # plan the day: leftovers, new picks, order
donna triage       # sort new and stale items, one key each
donna ui           # everything on one screen, with the same keys
donna done 1
```

See [Using Donna](docs/usage.md) for the groups, snoozing, triage and scripts, and [Your Data](docs/data.md) to back up, restore or wipe your tasks.

## Install

```bash
cargo install --path .    # installs `donna` to ~/.cargo/bin
```

## Your tasks

Donna keeps the tasks in `~/.local/share/donna/donna.db`. Set `DONNA_HOME` to a folder to keep everything there instead.

## Development

```bash
cargo run                                   # run from source
cargo test --features fixtures              # run the tests
cargo clippy --all-targets --all-features -- -D warnings   # lint
cargo fmt                                   # format
```

GitHub runs the tests on Linux for every pull request, and checks the lint, the format and the title. To test on macOS, start "macOS Tests" from the Actions tab.

`tests/snapshots` holds what each `--json` command prints. When a change to it is on purpose, run `INSTA_UPDATE=always cargo test --features fixtures`, and read the diff before you commit it.

A fresh clone must run `git config core.hooksPath .githooks` to check commit messages.

To try Donna without your own data, fill a folder with invented tasks and export the line that it prints:

```bash
cargo run --example sandbox --features fixtures -- /tmp/donna-sandbox
```

Tests and examples use invented data only. Never commit real tasks, rows or plans.

## Releases

[git-cliff](https://git-cliff.org) writes `CHANGELOG.md` from the commits on `main`. A squash merge uses the pull request title as the commit subject, so the title is the changelog entry. Do not edit the file by hand.

```bash
cargo install git-cliff --locked   # once
git cliff --unreleased             # preview the next entries
scripts/release.sh                 # bump the version, update the changelog and commit, on a new branch
```

The script works from an up-to-date `main` and pushes nothing. It prints the commands that open the release pull request. Merging that one tags the version and publishes it on GitHub, with its changelog section as the notes. `feat` and breaking changes bump the minor version, and anything else bumps the patch version. To choose the version yourself, pass it: `scripts/release.sh 1.0.0`. `style`, `test` and `chore` commits are not listed unless they are breaking.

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

## License

[MIT](LICENSE)
