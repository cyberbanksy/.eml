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

### Docker

The image is published to GHCR when a release is tagged. It includes headless Chromium and runs as uid 1000. It is `linux/amd64` and about 1.1 GB, most of it Chromium.

```bash
docker run --rm -v "$PWD":/data ghcr.io/cyberbanksy/doteml message.eml
docker run --rm -v "$PWD":/data ghcr.io/cyberbanksy/doteml --page-size a4 inbox -o out --recursive
```

Paths in the command are paths inside the container. The current directory is mounted at `/data`. To own the files as yourself, add `--user "$(id -u):$(id -g)"`.

Chromium's own sandbox is off in the container (`DOTEML_CHROME_NO_SANDBOX=1`). Docker's default seccomp profile blocks the user namespaces that sandbox needs, and `/dev/shm` is too small. The container is the boundary. Page scripts stay off, and remote images follow the same rules as on the host. The published image has a build-provenance attestation, like the release archives. See the [Dockerfile](Dockerfile).

### Notes

Linux builds need glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36, or later).

macOS archives downloaded in a browser are quarantined by Gatekeeper ("cannot be opened because the developer cannot be verified"). The installer script and Homebrew are not. To clear a downloaded binary: `xattr -d com.apple.quarantine doteml`.

Every release archive has a GitHub build-provenance attestation and a CycloneDX SBOM. Check one with `gh attestation verify <archive> --repo cyberbanksy/.eml`. See [SECURITY.md](SECURITY.md).

If the right-click action does not show up, run `doteml doctor --fix`.

## Usage

```bash
doteml message.eml                          # -> message.pdf (US Letter)
doteml file.msg                             # Outlook .msg, same outputs
doteml --page-size a4 --orientation landscape message.eml
doteml --extract-attachments message.eml    # attachments in message_attachments/
doteml -f png message.eml                   # -> message.png
doteml -f jpg -q 70 *.eml                   # batch, JPG quality 70
doteml -f html message.eml                  # standalone HTML, images inlined
doteml inbox -o out --recursive             # a directory of .eml and .msg files
doteml --no-remote-images x.eml             # contact nothing
doteml --allow-trackers x.eml               # also load tracking pixels
doteml verify message.pdf                   # check the PDF against the email embedded in it
```

`eml2pdf`, `eml2png`, `eml2jpg`, and `eml2html` are installed as shortcuts.

## Options

```text
doteml [OPTIONS] <FILES>...

  -f, --format <pdf|png|jpg|html>              Output format [default: pdf]
  -o, --output <PATH>                          Output file, or a directory for a directory input
  -q, --quality <1-100>                        JPG quality [default: 85]
      --page-size <letter|a4|legal|a3|a5>      PDF paper [default: letter]
      --orientation <portrait|landscape>       PDF orientation [default: portrait]
      --extract-attachments [<DIR>]            Write non-inline attachments (see above)
      --recursive                              Descend into subdirectories
      --no-remote-images                       Do not load web images or styles
      --allow-trackers                         Also load tracking pixels
      --remote-images <all|block-trackers|none>
                                               all loads pixels; none contacts nothing.
                                               With no value, same as all. Default is block-trackers
      --backend <auto|chrome|webkit|firefox>   Rendering engine [default: auto]
  -V, --version / -h, --help
```

A failed file is reported and the batch continues. The exit code is non-zero if anything failed.

By default, real pictures are fetched and shown, and tracking pixels are not. `--remote-images` with no value, or `--allow-trackers`, loads the pixels too. The last of `--remote-images`, `--allow-trackers`, and `--no-remote-images` wins.

## Output

Every file starts with a header block: Subject, From, To, Cc, Bcc, Reply-To, Date, Message-ID, and a list of attachments (name and size). Inline `cid:` images are embedded. Headers are shown as written in the email, except that Unicode direction-override characters are removed from the display. Those characters are used to disguise addresses.

The header block is written by doteml from the parsed headers. The message body is rendered below it, in a frame with scripts off, so the email cannot draw over the header or restyle it. Anything the email itself says, including a fake "From:" line in the body, appears below that block.

Attachments other than the email itself are not rendered. Inline `cid:` images stay in the page. `--extract-attachments` writes the other attachments (the ones named in the header) to `<output-name>_attachments` next to the output, or to a directory you pass. A name from the email is reduced to one file name. Control characters and path separators are removed. Windows device names such as `CON` and `COM1` are prefixed. The file is mode 0600. A symlink is not followed, and a file that is already there is not replaced. Two attachments that reduce to the same name become `name` and `name-2`. A new attachment directory is mode 0700. With several emails and one directory, each email gets a subdirectory so the files do not collide. The check that the result stays inside that directory is the same one `verify --extract` uses. This works for `.eml` and `.msg`.

## Outlook .msg

`doteml file.msg` reads the OLE file and fills the same fields as an `.eml`: From, To, Cc, Bcc, Reply-To, Date, Message-ID, Subject, an HTML or plain body, inline images by content id, and the attachment list. An attached `.msg` is listed with the others (name and size) and is not opened. A directory conversion picks up `.msg` as well as `.eml`. Page size and orientation apply to `.msg` the same way.

A body stored only as compressed RTF is decompressed (MS-OXRTFCP). If that RTF is Outlook's encapsulated HTML (`\fromhtml`), that HTML is rendered. Otherwise the RTF becomes text. A bad checksum, an unknown compression type, or an uncompressed size over 100 MB drops the RTF body. Pictures and OLE objects inside the RTF are not drawn. Inline images still work when they are attachments with a content id.

Text uses the message code page, through the Encoding Standard. A code page that standard does not include, or that it treats as unsafe, is read as windows-1252. A `<meta charset>` in the HTML is used. MAPI times are UTC. When the file also has transport headers, the Date line keeps the zone from those headers.

An encrypted or rights-managed message shows only the body stored in the file. That body may be empty. `winmail.dat` is listed as an attachment and is not unpacked.

## Security

JavaScript in the message does not run. Refresh redirects (`<meta http-equiv="refresh">`) and `<base>` tags are removed before render. The body sits in an iframe with `sandbox="allow-same-origin"` and no `allow-scripts`. The page Content-Security-Policy allows doteml's frame-sizing script, and only with a nonce from the operating system's random number generator. Images and fonts may come from `data:` URLs. Inline styles are allowed. `http:` and `https:` are allowed in the page only when an image fetch failed and that image was left for the browser, or when `--allow-trackers` / `--remote-images` left one. `--no-remote-images` allows neither.

Chrome and Firefox refuse other network requests. A request has to be the page itself, a `data:` URL, or, when a remote image was left for the browser, an image, stylesheet, or font. WebKit uses content rules. With `--no-remote-images` those rules block http and https. When remote images are allowed, they still block scripts and several other request types.

Real pictures are fetched by doteml and placed in the page, so the browser does not have to ask the sender for them. A fetch sends no cookies, no Referer, and no cache headers, and it uses a generic User-Agent. Only `http` and `https` are fetched. A private, loopback, or link-local address is not requested, including after a redirect or a DNS lookup, and that URL is removed rather than left for the browser.

Tracking pixels are dropped only in cases that are hard to mistake for a picture. An image with a width or height of 0, 1, or 2 pixels is dropped without a request. A URL that is an exact open-tracking endpoint from the bundled list is dropped without a request, for example `list-manage.com/track/open` or SendGrid `/wf/open`. After a download, an image that decodes to 2×2 pixels or smaller is dropped. The header then says how many tracking pixels were blocked. A path that merely contains words like "pixel" or "track" is not enough. A host that also serves real images, such as `mcusercontent.com`, a SendGrid image host, a HubSpot file CDN, or a Klaviyo image CDN, is not blocked as a whole. An image with no size, or larger than 2 pixels, that is not one of those endpoints is fetched and kept. `display:none` alone does not drop an image, because marketing mail hides real pictures that way.

A fetch that fails or times out leaves the original URL, and the browser loads it, unless `--no-remote-images` is set. That flag contacts nothing. `--allow-trackers`, or `--remote-images` with no value, loads the pixels as well. This catches the usual open-tracking pixels. It does not catch a unique picture URL that happens to record a view. When a pixel is blocked, the header says so, for example "Blocked 3 tracking pixels".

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

PDF output defaults to US Letter, portrait (8.5 by 11 inches), on Chrome and Firefox. Change it with `--page-size letter|a4|legal|a3|a5` and `--orientation portrait|landscape`. The margin stays 0.4 inches. PNG, JPG, and HTML ignore both flags.

With WebKit, a PDF is one page as tall as the email. There are no page breaks. WebKit cannot paginate here: the system print path blocks forever in a command-line program, so `--page-size` and `--orientation` are ignored, and doteml says so when you ask for another size. Use `--backend chrome` or `--backend firefox` for a fixed paper size. `doteml doctor` shows which engine it found. Force one with `--backend chrome` or `--backend webkit`, or set `DOTEML_BACKEND`. Point at a specific browser with `DOTEML_BROWSER=/path/to/chrome`. HTML output needs no engine. On a Mac without a logged-in GUI session (SSH, launchd), WebKit is unavailable and doteml falls back to Chrome.

`--backend firefox` (or `gecko`) renders with Firefox 140+ or another Gecko browser (Firefox ESR, Developer Edition, Nightly, LibreWolf). It talks to the browser over WebDriver BiDi, in a throwaway headless profile, with page scripts off. Point at a binary with `DOTEML_FIREFOX=/path/to/firefox`. PDF page size and orientation match Chrome. When no Chrome-family browser is installed, `auto` uses Firefox.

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

The right-click action uses the default: real pictures load, tracking pixels do not. It does not pass `--remote-images`. A Quick Action that still passes that flag, or that does not accept `.msg`, is rewritten the next time doteml runs. On Windows and Linux, run `doteml install` again. For a PDF that contacts nothing, run `doteml --no-remote-images` from the terminal.

## Limitations

A forwarded message is listed as an attachment. It is not rendered. Other attachments are the same: the page shows the name and size, and does not open the file. Keep the `.eml` or `.msg`, run `doteml verify --extract`, or pass `--extract-attachments`, if you need them.

An attached `.msg` is listed and not opened. `winmail.dat` is listed and not unpacked. RTF that is not encapsulated HTML becomes text. Pictures inside that RTF are not drawn.

Real pictures load by default. Tracking pixels of the kinds described above do not. `--no-remote-images` contacts nothing. The right-click action uses the default and does not take that flag. A picture whose URL is unique to the recipient is still fetched, and that request can tell the sender the mail was opened.

Files larger than 100 MB are refused. Inline images over 25 MB are omitted. JPG output fails when the email is taller than 65,535 pixels. JPEG cannot store a larger dimension. Use `-f png` or `-f pdf`.

`doteml verify` checks this PDF against the email stored in it. It does not prove who sent the message.

A directory of `.eml` and `.msg` files needs `-o OUTPUT_DIR` (`doteml inbox -o out`). Subdirectories are included with `--recursive`. Files that are not `.eml` or `.msg` are skipped. Symlinks are not followed. The output keeps the relative path (`inbox/sub/a.eml` becomes `out/sub/a.pdf`), and an existing output file is replaced, the same as a single-file conversion. When anything fails, doteml prints `converted N, failed M` and exits non-zero. One browser is reused for the whole directory; conversions run one after another.

## Development

```bash
git clone https://github.com/cyberbanksy/.eml.git && cd .eml
cargo test
```

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT. See [LICENSE](LICENSE).
