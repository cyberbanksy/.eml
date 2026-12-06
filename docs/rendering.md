# Rendering engines

| OS | Default engine | Needs |
|----|----------------|-------|
| macOS | WebKit (built in) | nothing |
| Windows | Microsoft Edge (built in) | nothing |
| Linux | Chrome, Chromium, Edge, or Brave | one of those, version 110+ (or Firefox 140+) |

PDF output defaults to US Letter, portrait (8.5 by 11 inches), on Chrome and Firefox. Change it with `--page-size letter|a4|legal|a3|a5` and `--orientation portrait|landscape`. The margin stays 0.4 inches. PNG, JPG, and HTML ignore both flags.

With WebKit, a PDF is one page as tall as the email. There are no page breaks. WebKit cannot paginate here: the system print path blocks forever in a command-line program, so `--page-size` and `--orientation` are ignored, and doteml says so when you ask for another size. Use `--backend chrome` or `--backend firefox` for a fixed paper size. `doteml doctor` shows which engine it found. Force one with `--backend chrome` or `--backend webkit`, or set `DOTEML_BACKEND`. Point at a specific browser with `DOTEML_BROWSER=/path/to/chrome`. HTML output needs no engine. On a Mac without a logged-in GUI session (SSH, launchd), WebKit is unavailable and doteml falls back to Chrome.

`--backend firefox` (or `gecko`) renders with Firefox 140+ or another Gecko browser (Firefox ESR, Developer Edition, Nightly, LibreWolf). It talks to the browser over WebDriver BiDi, in a throwaway headless profile, with page scripts off. Point at a binary with `DOTEML_FIREFOX=/path/to/firefox`. PDF page size and orientation match Chrome. When no Chrome-family browser is installed, `auto` uses Firefox.

Chrome and Edge are driven over a private pipe between doteml and the browser, so no port is open while an email renders. On Windows this needs version 117 or newer. Two cases on Windows still use a port on 127.0.0.1, which any account on the same machine can connect to while the browser runs: a browser older than 117, which closes the pipe, and doteml started with "Run as administrator", where Chrome relaunches itself without the extra rights and the new process cannot inherit the pipe. doteml prints a warning whenever it uses the port, and `doteml doctor` shows the channel on its `Control:` line. On a shared Windows machine, keep the browser current and run doteml from a normal prompt.

Firefox has no private debugging pipe. While it runs, it listens on a random port on 127.0.0.1. doteml takes the browser's only WebDriver session as soon as the port opens, so no other program can drive it. The Snap package of Firefox may not be able to read doteml's temporary profile. If it fails to start, use Mozilla's own build or the apt package.

Inputs larger than 100 MB are refused. Inline images over 25 MB are left out, to keep memory use bounded. The same caps apply to `.msg`, including decompressed RTF.

---

Back to the [README](../README.md).
