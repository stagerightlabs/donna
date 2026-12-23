# Your Data

Donna keeps everything on your computer, in two places:

| File | Holds |
| --- | --- |
| `~/.local/share/donna/donna.db` | The tasks |
| `~/.config/donna/config.toml` | Settings (optional) |

When `XDG_DATA_HOME` or `XDG_CONFIG_HOME` is set, it replaces `~/.local/share` or `~/.config`. When `DONNA_HOME` is set, both files are in that folder instead. Change the paths below to match.

## Back up

```bash
donna export > ~/donna-$(date +%F-%H%M).json
```

The file holds every task, including finished and snoozed ones. It does not hold `config.toml`.

- **Use a new file name each time.** The shell empties the file before Donna starts, so a failed export over an old backup loses the backup.
- **Export before you install a new version.** A new version can change the database so that the old one can't open it.
- **Don't copy `donna.db` alone while Donna is running.** The newest changes can still be in the `donna.db-wal` file beside it.

To check a backup, restore it into a temporary folder:

```bash
DONNA_HOME=$(mktemp -d) donna import ~/donna-2026-12-22-1930.json
```

## Restore

```bash
donna import ~/donna-2026-12-22-1930.json
```

Import restores every task with its old number, or changes nothing when the file is damaged. It works only when Donna has no tasks, not even finished ones. To replace the tasks you have, back them up, [wipe them](#wipe-everything), and then import.

A newer Donna can read an older backup. An older Donna refuses a newer one.

Links to files are full paths, so they can stop working on another computer.

## Wipe everything

**This can't be undone.** Make a backup first if you might want any task again.

1. Quit any `donna triage` that is still open.
2. Delete the database and the two files that SQLite can leave beside it:

   ```bash
   rm -f ~/.local/share/donna/donna.db{,-wal,-shm}
   ```

3. To remove your settings too, delete the config file:

   ```bash
   rm -f ~/.config/donna/config.toml
   ```

4. Run `donna list --all`. It prints "Nothing is open."

Donna makes a new, empty database the next time it runs, and numbers start again at 1. Your backups are not deleted, so remove those files too if you want nothing left.
