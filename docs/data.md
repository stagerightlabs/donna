# Your Data

Donna keeps everything on your computer. Your tasks are in `~/.local/share/donna/donna.db`, and the list of folders from `donna source` is in `~/.config/donna/sources.toml`.

When `XDG_DATA_HOME` or `XDG_CONFIG_HOME` is set, it replaces `~/.local/share` or `~/.config`. When `DONNA_HOME` is set, both files are in that folder instead. Change the paths below to match.

## Back up

```bash
donna export > ~/donna-$(date +%F-%H%M).json
```

The file holds every task, including finished and snoozed ones, and the deadlines and other choices for your docs. It does not hold the plan files or `sources.toml`, so copy those yourself.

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

Import restores every task with its old number, or changes nothing when the file is damaged. It works only when Donna has no tasks or docs, not even finished ones. On a new computer, import before you add a source or copy `sources.toml`. To replace the tasks you have, back them up, [wipe them](#wipe-everything), and then import.

A newer Donna can read an older backup. An older Donna refuses a newer one.

Links to files are full paths, so they can stop working on another computer. A doc is found again only when its file has the same full path. Don't rename plans between the import and the next command.

## Wipe everything

**This can't be undone.** Make a backup first if you might want any task again.

1. Quit any `donna triage` that is still open.
2. Delete the database and the two files that SQLite can leave beside it:

   ```bash
   rm -f ~/.local/share/donna/donna.db{,-wal,-shm}
   ```

3. Run `donna list --all`. It prints "Nothing is open."

Donna makes a new, empty database the next time it runs, and numbers start again at 1. Your backups are not deleted, so remove those files too if you want nothing left.
