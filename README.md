# Donna

A personal triage CLI. One command says what needs attention now, and why.

Donna is at an early stage: the command runs, but it has no features yet.

## Development

```bash
cargo run                                   # run from source
cargo test                                  # run the tests
cargo clippy --all-targets -- -D warnings   # lint
cargo fmt                                   # format
cargo install --path .                      # install `donna` to ~/.cargo/bin
```

Tests and examples use invented data only. Never commit real tasks, rows or plans.
