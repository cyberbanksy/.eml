<div align="center">

# .eml

**Turn `.eml` and Outlook `.msg` files into PDF, PNG, JPG, or HTML — from the terminal or a right-click. One small binary.**

[![CI](https://img.shields.io/github/actions/workflow/status/cyberbanksy/.eml/ci.yml?branch=main&style=flat-square)](https://github.com/cyberbanksy/.eml/actions)
[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/cyberbanksy/.eml/badge)](https://scorecard.dev/viewer/?uri=github.com/cyberbanksy/.eml)
[![OpenSSF Best Practices](https://www.bestpractices.dev/projects/16365/badge)](https://www.bestpractices.dev/projects/16365)
[![License: MIT](https://img.shields.io/badge/license-MIT-green?style=flat-square)](LICENSE)

</div>

---

- **Self-verifying PDFs** — the original `.eml` or `.msg` is embedded inside the PDF with its SHA-256, and `doteml verify` proves the two still match.
- **Nothing else to install** — a single Rust binary. Renders with the engine your OS already has: WebKit on macOS, Edge on Windows, Chrome/Chromium on Linux.
- **Safe to open** — JavaScript off and redirects stripped. Web images load so the PDF looks like the email did in your mail app; add `--no-remote-images` for a PDF that contacts nothing and keeps tracking pixels from firing.
- **Right-click on every OS** — Finder Quick Action, Windows *Send to*, Linux *Open With*.
- **Faithful** — real browser engines, so marketing-grade HTML email looks the way it did in your inbox.

## Install

**macOS / Linux**

```bash
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/cyberbanksy/.eml/releases/latest/download/doteml-installer.sh | sh
```

**Homebrew** (one line: adds the tap, trusts it, installs, and on macOS adds the right-click Quick Action)

```bash
brew tap cyberbanksy/eml https://github.com/cyberbanksy/.eml && brew trust cyberbanksy/eml && brew install doteml && doteml doctor
```

Homebrew 7 refuses to install from a third-party tap until you trust it, which is what `brew trust` does. To update later: `brew upgrade doteml`.

**Windows** — download the MSI from the [latest release](https://github.com/cyberbanksy/.eml/releases/latest), or:

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/cyberbanksy/.eml/releases/latest/download/doteml-installer.ps1 | iex"
```

**From crates.io** (Rust 1.88+): `cargo install doteml`

Then run `doteml doctor` to confirm a rendering engine was found. On macOS that first run also adds the Finder Quick Action: right-click an `.eml` or `.msg` file → **Quick Actions** → **Convert EML to PDF**.

<details>
<summary>Notes</summary>

- **Linux** builds need glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36, or later).
- **macOS** archives downloaded with a browser are quarantined by Gatekeeper ("cannot be opened because the developer cannot be verified"). The installer script and Homebrew are not. To clear a downloaded binary: `xattr -d com.apple.quarantine doteml`.
- **Verifying a download**: every release archive carries a GitHub build-provenance attestation (`gh attestation verify <archive> --repo cyberbanksy/.eml`) and a CycloneDX SBOM. See [SECURITY.md](SECURITY.md).
- If the right-click action doesn't show up, run `doteml doctor --fix`.

</details>

## Usage

```bash
doteml message.eml              # -> message.pdf
doteml file.msg                 # Outlook .msg, same outputs
doteml -f png message.eml       # -> message.png
doteml -f jpg -q 70 *.eml       # batch, JPG quality 70
doteml -f html message.eml      # standalone HTML, images inlined
doteml --no-remote-images x.eml # block web images (contacts nothing, no tracking pixels)
doteml verify message.pdf       # check the PDF against the email embedded in it
```

`eml2pdf`, `eml2png`, `eml2jpg`, and `eml2html` are installed as shortcuts.

## Self-verifying PDFs

Every PDF carries:

- the **original file** (`.eml` or `.msg`) as an attachment (visible in Acrobat, Preview, and `pdfdetach`),
- its **SHA-256** and size in the document properties,
- the email's **From, To, Cc, Date, and Message-ID** in the document properties, and printed on the page.

For a `.msg`, the PDF embeds that `.msg` unchanged, not a conversion to `.eml`. `doteml verify` re-reads it and checks the same headers. The document properties keep the names `EmlSHA256`, `EmlFileName`, and `EmlSize` for both kinds of source file. `--extract` writes the embedded file back out under its original name.

```text
$ doteml verify legoland.pdf
legoland.pdf
  embedded:   legoland.eml (39,005 bytes)
  sha256:     41beb691…3e1868 recorded
              41beb691…3e1868 computed  OK
  From:       LEGOLAND® California Resort <california@email.legoland.com>  OK
  Date:       Sun, 01 Nov 2026 16:46:52 -0600  OK
  Message-ID: <c0271ae6-…@fra3s50mta0889.xt.local>  OK
VERIFIED: the PDF carries its source email unchanged.
```

`--extract <path>` writes the embedded `.eml` back out; `--json` prints a machine-readable report. Exit codes: `0` verified, `1` mismatch, `2` not a doteml PDF.

What this proves: the PDF, the email inside it, and the headers it shows are consistent with each other, which catches corruption and naive edits. It is not a signature — someone can always regenerate a consistent PDF from a different email.

The header block at the top of the page is written by doteml from the parsed headers. The message body is rendered below it in an isolated, script-free frame, so nothing in the email can draw over the header or restyle it. Anything the email itself says — including a fake "From:" line in its body — appears below that block.

## Rendering engines

| OS | Default engine | Needs |
|----|----------------|-------|
| **macOS** | WebKit (built in) | nothing |
| **Windows** | Microsoft Edge (built in) | nothing |
| **Linux** | Chrome, Chromium, Edge, or Brave | one of those, version 110+ (or Firefox 140+) |

With WebKit, a PDF is one page as tall as the email (no awkward page breaks); use `--backend chrome` for US Letter pages. `doteml doctor` shows which engine it found. Force one with `--backend chrome` or `--backend webkit` (or `DOTEML_BACKEND`), and point at a specific browser with `DOTEML_BROWSER=/path/to/chrome`. HTML output needs no engine. On a Mac without a logged-in GUI session (SSH, launchd), WebKit is unavailable and doteml falls back to Chrome automatically.

**Firefox.** `--backend firefox` (or `gecko`) renders with Firefox 140+ or another Gecko browser (Firefox ESR, Developer Edition, Nightly, LibreWolf), over WebDriver BiDi in a throwaway headless profile with page scripts off. Point at a specific one with `DOTEML_FIREFOX=/path/to/firefox`. PDFs are US Letter pages, as with Chrome. When no Chrome-family browser is installed, `auto` uses Firefox. Firefox has no private pipe, so while it runs it listens on a random port on 127.0.0.1; doteml takes the browser's only WebDriver session as soon as the port opens, so no other program can drive it. The Snap package of Firefox may not be able to read doteml's temporary profile; if it fails to start, use Mozilla's own build or apt package.

Inputs larger than 100 MB are refused, and inline images over 25 MB are left out, to keep memory use bounded. The same caps apply to `.msg`, including decompressed RTF.

## Right-click integration

On macOS the Quick Action is added automatically the first time you run doteml (any command, e.g. `doteml doctor`). It's added only once: after `doteml uninstall` it stays removed. Set `DOTEML_NO_AUTO_INSTALL=1` to turn this off. If it doesn't show up, run `doteml doctor --fix`. On Windows and Linux, or to add it back:

```bash
doteml install     # remove with: doteml uninstall
```

| OS | Where it appears |
|----|------------------|
| **macOS** | Right-click → Quick Actions → **Convert EML to PDF** (`.eml`, and `.msg` where Outlook's file type is registered) |
| **Windows** | Right-click → Send to → **Convert EML to PDF** (no admin needed; Send To passes whatever you select, including `.msg`) |
| **Linux** | Right-click → Open With → **Convert EML to PDF** (`.eml` and `application/vnd.ms-outlook`) |

The action runs this binary by its full path, so it works even when `doteml` isn't on Finder's or Explorer's `PATH`.

The right-click action loads the email's web images, so the PDF looks the way the email did in your mail app. Opening those images tells the sender's server the email was viewed, as it does in a mail app that shows images. For a PDF that contacts nothing, run `doteml --no-remote-images` from the terminal. A Quick Action installed by an earlier doteml is updated the next time doteml runs, including accepting `.msg`. On Windows and Linux, run `doteml install` again.

## What's preserved

Every output starts with a header block: **Subject, From, To, Cc, Bcc, Reply-To, Date, Message-ID**, and a list of attachments (name and size). Inline `cid:` images are embedded. Headers are shown as written in the email, except that Unicode direction-override characters (used to disguise addresses) are removed from the display.

Attachments other than the email itself aren't rendered — keep the `.eml` or `.msg` (or extract it from the PDF) if you need them.

### Outlook `.msg`

`doteml file.msg` reads the OLE compound file and maps it onto the same message the `.eml` parser produces: From, To, Cc, Bcc, Reply-To, Date, Message-ID, Subject, HTML or plain body, inline images by content id, and the attachment list. An attached `.msg` is listed with the others (name and size) and is not opened.

Bodies stored only as compressed RTF are decompressed ([MS-OXRTFCP]). If that RTF is Outlook's encapsulated HTML (`\fromhtml`), the HTML is what gets rendered. Otherwise the RTF is reduced to text. A bad checksum, an unknown compression type, or an uncompressed claim over 100 MB drops the RTF body. Pictures and OLE objects inside the RTF are not drawn; inline images still work when they are attachments with a content id.

Text uses the message's Internet code page or message code page, via the Encoding Standard. A code page that standard does not include, or that it treats as unsafe, is read as windows-1252. A `<meta charset>` in the HTML is honored. MAPI times are UTC; when the file also has transport headers, the Date line keeps the zone from those headers.

Encrypted or rights-managed messages show only the body stored in the file, which may be empty. `winmail.dat` is listed as an attachment and not unpacked.

## Options

```text
doteml [OPTIONS] <FILES>...

  -f, --format <pdf|png|jpg|html>   Output format [default: pdf]
  -o, --output <PATH>               Output path (single file only)
  -q, --quality <1-100>             JPG quality [default: 85]
      --no-remote-images            Block web images and styles (they load by default)
      --backend <auto|chrome|webkit|firefox> Rendering engine [default: auto]
  -V, --version / -h, --help
```

A failed file is reported and the batch continues; the exit code is non-zero if anything failed.

## Development

```bash
git clone https://github.com/cyberbanksy/.eml.git && cd .eml
cargo test
```

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT
