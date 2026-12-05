# doteml

Convert `.eml` and Outlook `.msg` files to PDF, PNG, JPG, or HTML.

[![CI](https://img.shields.io/github/actions/workflow/status/cyberbanksy/.eml/ci.yml?branch=main&style=flat-square)](https://github.com/cyberbanksy/.eml/actions)
[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/cyberbanksy/.eml/badge)](https://scorecard.dev/viewer/?uri=github.com/cyberbanksy/.eml)
[![OpenSSF Best Practices](https://www.bestpractices.dev/projects/16365/badge)](https://www.bestpractices.dev/projects/16365)
[![License: MIT](https://img.shields.io/badge/license-MIT-green?style=flat-square)](LICENSE)

doteml reads an `.eml` or Outlook `.msg` file and writes a PDF. It also writes PNG, JPG, and HTML. Use it for eml to pdf, msg to pdf, or email to pdf, from the terminal or a right-click menu. It is one Rust binary. macOS uses built-in WebKit. Windows uses built-in Edge. Linux needs Chrome, Chromium, Edge, Brave, or Firefox.

Each PDF stores the original file and its SHA-256. For an `.eml` that file is the `.eml`. For a `.msg` it is the `.msg`, not a converted `.eml`. `doteml verify` checks that the file inside the PDF still matches that hash, and that the headers printed on the page match the email. The document properties are named `EmlSHA256`, `EmlFileName`, and `EmlSize` for both.

## Install

### macOS and Linux

```bash
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/cyberbanksy/.eml/releases/latest/download/doteml-installer.sh | sh
```

### Homebrew

This line adds the tap, trusts it, installs doteml, and on macOS adds the right-click Quick Action:

```bash
brew tap cyberbanksy/eml https://github.com/cyberbanksy/.eml && brew trust cyberbanksy/eml && brew install doteml && doteml doctor
```

Homebrew 7 will not install from a third-party tap until you trust it. That is what `brew trust` does. To update later: `brew upgrade doteml`.

### Windows

Download the MSI from the [latest release](https://github.com/cyberbanksy/.eml/releases/latest), or:

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/cyberbanksy/.eml/releases/latest/download/doteml-installer.ps1 | iex"
```

### crates.io

Rust 1.88 or newer: `cargo install doteml`

Then run `doteml doctor`. It reports whether a rendering engine was found. On macOS, that first run also adds the Finder Quick Action. Right-click an `.eml` or `.msg` file, open Quick Actions, and choose **Convert EML to PDF**.

### Notes

Linux builds need glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36, or later).

macOS archives downloaded in a browser are quarantined by Gatekeeper ("cannot be opened because the developer cannot be verified"). The installer script and Homebrew are not. To clear a downloaded binary: `xattr -d com.apple.quarantine doteml`.

Every release archive has a GitHub build-provenance attestation and a CycloneDX SBOM. Check one with `gh attestation verify <archive> --repo cyberbanksy/.eml`. See [SECURITY.md](SECURITY.md).

If the right-click action does not show up, run `doteml doctor --fix`.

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

A failed file is reported and the batch continues. The exit code is non-zero if anything failed.

`--remote-images` is still accepted. It changes nothing, because web images already load.

## Output

Every file starts with a header block: Subject, From, To, Cc, Bcc, Reply-To, Date, Message-ID, and a list of attachments (name and size). Inline `cid:` images are embedded. Headers are shown as written in the email, except that Unicode direction-override characters are removed from the display. Those characters are used to disguise addresses.

The header block is written by doteml from the parsed headers. The message body is rendered below it, in a frame with scripts off, so the email cannot draw over the header or restyle it. Anything the email itself says, including a fake "From:" line in the body, appears below that block.

Attachments other than the email itself are not rendered. Keep the `.eml` or `.msg`, or extract it from the PDF, if you need them.

## Outlook .msg

`doteml file.msg` reads the OLE file and fills the same fields as an `.eml`: From, To, Cc, Bcc, Reply-To, Date, Message-ID, Subject, an HTML or plain body, inline images by content id, and the attachment list. An attached `.msg` is listed with the others (name and size) and is not opened.

A body stored only as compressed RTF is decompressed (MS-OXRTFCP). If that RTF is Outlook's encapsulated HTML (`\fromhtml`), that HTML is rendered. Otherwise the RTF becomes text. A bad checksum, an unknown compression type, or an uncompressed size over 100 MB drops the RTF body. Pictures and OLE objects inside the RTF are not drawn. Inline images still work when they are attachments with a content id.

Text uses the message code page, through the Encoding Standard. A code page that standard does not include, or that it treats as unsafe, is read as windows-1252. A `<meta charset>` in the HTML is used. MAPI times are UTC. When the file also has transport headers, the Date line keeps the zone from those headers.

An encrypted or rights-managed message shows only the body stored in the file. That body may be empty. `winmail.dat` is listed as an attachment and is not unpacked.

## Security

JavaScript in the message does not run. Refresh redirects (`<meta http-equiv="refresh">`) and `<base>` tags are removed before render. The body sits in an iframe with `sandbox="allow-same-origin"` and no `allow-scripts`. The page Content-Security-Policy allows doteml's frame-sizing script, and only with a nonce from the operating system's random number generator. Images and fonts may come from `data:` URLs. When remote images are on, they may also come from `http:` and `https:`. Inline styles are allowed. Remote stylesheets load only when remote images are on.

Chrome and Firefox refuse other network requests. A request has to be the page itself, a `data:` URL, or, when remote images are on, an image, stylesheet, or font. WebKit uses content rules. With `--no-remote-images` those rules block http and https. With remote images on, they still block scripts and several other request types.

Web images and styles load by default. Fetching them contacts the sender's server, as a mail app does when it shows images, and tracking pixels fire. Pass `--no-remote-images` for output that contacts nothing.

### Verify

Every PDF carries:

- the original `.eml` or `.msg` as an attachment (visible in Acrobat, Preview, and `pdfdetach`)
- its SHA-256 and size in the document properties
- the email's From, To, Cc, Date, and Message-ID in the document properties, and printed on the page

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

`--extract <path>` writes the embedded file back out, under its own name. `--json` prints a machine-readable report. Exit codes: `0` verified, `1` mismatch, `2` not a doteml PDF.

This shows that the PDF, the email inside it, and the headers it prints are consistent. That catches corruption and a naive edit. It is not a signature. Someone can always regenerate a consistent PDF from a different email.

## Rendering

| OS | Default engine | Needs |
|----|----------------|-------|
| macOS | WebKit (built in) | nothing |
| Windows | Microsoft Edge (built in) | nothing |
| Linux | Chrome, Chromium, Edge, or Brave | one of those, version 110+ (or Firefox 140+) |

With WebKit, a PDF is one page as tall as the email. There are no page breaks. Use `--backend chrome` for US Letter pages. `doteml doctor` shows which engine it found. Force one with `--backend chrome` or `--backend webkit`, or set `DOTEML_BACKEND`. Point at a specific browser with `DOTEML_BROWSER=/path/to/chrome`. HTML output needs no engine. On a Mac without a logged-in GUI session (SSH, launchd), WebKit is unavailable and doteml falls back to Chrome.

`--backend firefox` (or `gecko`) renders with Firefox 140+ or another Gecko browser (Firefox ESR, Developer Edition, Nightly, LibreWolf). It talks to the browser over WebDriver BiDi, in a throwaway headless profile, with page scripts off. Point at a binary with `DOTEML_FIREFOX=/path/to/firefox`. PDFs are US Letter pages, as with Chrome. When no Chrome-family browser is installed, `auto` uses Firefox.

Firefox has no private debugging pipe. While it runs, it listens on a random port on 127.0.0.1. doteml takes the browser's only WebDriver session as soon as the port opens, so no other program can drive it. The Snap package of Firefox may not be able to read doteml's temporary profile. If it fails to start, use Mozilla's own build or the apt package.

Inputs larger than 100 MB are refused. Inline images over 25 MB are left out, to keep memory use bounded. The same caps apply to `.msg`, including decompressed RTF.

## Right-click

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

The right-click action loads the email's web images, so the PDF looks the way the email did in a mail app. Opening those images tells the sender's server the email was viewed, as it does in a mail app that shows images. For a PDF that contacts nothing, run `doteml --no-remote-images` from the terminal. A Quick Action installed by doteml 0.2.4 or earlier is updated the next time doteml runs. That update also accepts `.msg` files. On Windows and Linux, run `doteml install` again.

## Limitations

A forwarded message is listed as an attachment. It is not rendered. Other attachments are the same: the page shows the name and size, and does not open the file. Keep the `.eml` or `.msg`, or run `doteml verify --extract`, if you need them.

An attached `.msg` is listed and not opened. `winmail.dat` is listed and not unpacked. RTF that is not encapsulated HTML becomes text. Pictures inside that RTF are not drawn.

Web images load by default in the CLI and in the right-click action. That contacts the sender's servers. Turn it off with `--no-remote-images`. The right-click action does not take that flag.

Files larger than 100 MB are refused. Inline images over 25 MB are omitted. JPG output fails when the email is taller than 65,535 pixels. JPEG cannot store a larger dimension. Use `-f png` or `-f pdf`.

`doteml verify` checks this PDF against the email stored in it. It does not prove who sent the message.

## Development

```bash
git clone https://github.com/cyberbanksy/.eml.git && cd .eml
cargo test
```

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT. See [LICENSE](LICENSE).
