# Right-click

On macOS the Quick Action is added the first time you run doteml (any command, for example `doteml doctor`). It is added only once. After `doteml uninstall`, it stays removed. Set `DOTEML_NO_AUTO_INSTALL=1` to turn this off. If it does not show up, run `doteml doctor --fix`.

On Windows and Linux, or to add it back:

```bash
doteml install     # remove with: doteml uninstall
```

| OS | Where it appears |
|----|------------------|
| macOS | Right-click, Quick Actions, **Convert EML to PDF**. `.eml` always. `.msg` when Outlook's file type is registered. |
| Windows | Right-click, Send to, **Convert EML to PDF**. No admin needed. Send To passes the file you selected, including `.msg`. |
| Linux | Right-click, Open With, **Convert EML to PDF**. `.eml` and `application/vnd.ms-outlook`. |

The action runs this binary by its full path, so it works even when `doteml` is not on Finder's or Explorer's `PATH`.

On Windows the Send To entry is a shortcut to `doteml.exe`. Explorer starts the program directly and gives it each selected file as one argument, so nothing in a file name is read by a shell. Versions up to 0.2.6 installed a batch file instead, which could run commands hidden in a file name (`Invoice&calc&.eml`). That batch file is replaced the next time doteml runs.

The right-click action uses the default: real pictures load, tracking pixels do not. It does not pass `--remote-images`. A Quick Action that still passes that flag, or that does not accept `.msg`, is rewritten the next time doteml runs. On Windows and Linux, run `doteml install` again. For a PDF that contacts nothing, run `doteml --no-remote-images` from the terminal.

---

Back to the [README](../README.md).
