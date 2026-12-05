<h1 align="center">
  <img src="docs/assets/logo.svg" width="72" height="72" alt=""><br>
  doteml
</h1>

<p align="center">
  Convert <code>.eml</code> and Outlook <code>.msg</code> email files to PDF, PNG, JPG, or HTML.<br>
  The original message is stored inside the PDF, so you can check it later.
</p>

<p align="center">
  <a href="https://github.com/cyberbanksy/.eml/actions/workflows/ci.yml"><img src="https://github.com/cyberbanksy/.eml/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="https://crates.io/crates/doteml"><img src="https://img.shields.io/crates/v/doteml.svg" alt="crates.io version"></a>
  <a href="LICENSE"><img src="https://img.shields.io/crates/l/doteml.svg" alt="MIT license"></a>
  <a href="https://scorecard.dev/viewer/?uri=github.com/cyberbanksy/.eml"><img src="https://api.scorecard.dev/projects/github.com/cyberbanksy/.eml/badge" alt="OpenSSF Scorecard"></a>
  <a href="https://www.bestpractices.dev/projects/16365"><img src="https://www.bestpractices.dev/projects/16365/badge" alt="OpenSSF Best Practices"></a>
</p>

<p align="center">
  <a href="#install">Install</a> •
  <a href="#usage">Usage</a> •
  <a href="#verify">Verify</a> •
  <a href="#privacy-and-security">Privacy</a> •
  <a href="#right-click">Right-click</a> •
  <a href="#documentation">Documentation</a>
</p>

<p align="center">
  <img src="docs/assets/demo.png" width="820" alt="A terminal converts booking.eml to booking.pdf, then doteml verify confirms the PDF still carries the original email. Next to it, the PDF page: a header block with From, To, Date and attachments, a note that one tracking pixel was blocked, and the email below.">
</p>

## Features

- One Rust binary. macOS renders with built-in WebKit and Windows with built-in Edge. Linux uses Chrome, Chromium, Edge, Brave, or Firefox.
- Writes PDF, PNG, JPG, or a standalone HTML file with its images inlined.
- Each PDF stores the original `.eml` or `.msg` and its SHA-256. [`doteml verify`](#verify) checks them.
- JavaScript in the message never runs. Tracking pixels are blocked, and real pictures still load.
- The header block (Subject, From, To, Date, attachments) is written by doteml, and the email cannot draw over it.
- A right-click action for Finder, Windows Explorer, and Linux file managers.
- Converts one file, many files, or a whole folder.

> [!NOTE]
> `main` is ahead of the latest release, 0.2.6. Outlook `.msg` input, tracking-pixel blocking, `--page-size`, `--extract-attachments`, folder conversion, and the container image arrive with the next release.

## Install

**macOS and Linux**

```bash
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/cyberbanksy/.eml/releases/latest/download/doteml-installer.sh | sh
```

**Homebrew**

```bash
brew tap cyberbanksy/eml https://github.com/cyberbanksy/.eml && brew trust cyberbanksy/eml && brew install doteml && doteml doctor
```

**Windows**

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/cyberbanksy/.eml/releases/latest/download/doteml-installer.ps1 | iex"
```

**Cargo** (Rust 1.88 or newer)

```bash
cargo install doteml
```

Then run `doteml doctor`. It reports which rendering engine it found. On macOS, that first run also adds the Finder Quick Action.

The MSI, the container image, Linux requirements, and how to check a download are in [docs/install.md](docs/install.md).

## Usage

```bash
doteml message.eml                          # -> message.pdf (US Letter)
doteml file.msg                             # Outlook .msg, same outputs
doteml -f png message.eml                   # -> message.png
doteml -f jpg -q 70 *.eml                   # batch, JPG quality 70
doteml -f html message.eml                  # standalone HTML, images inlined
doteml --page-size a4 --orientation landscape message.eml
doteml --extract-attachments message.eml    # attachments in message_attachments/
doteml inbox -o out --recursive             # a directory of .eml and .msg files
doteml --no-remote-images message.eml       # contact nothing
doteml verify message.pdf                   # check the PDF against the email inside it
```

`eml2pdf`, `eml2png`, `eml2jpg`, and `eml2html` are installed as shortcuts. Every option is listed in [docs/usage.md](docs/usage.md), or run `doteml --help`.

## Verify

Every PDF carries the original `.eml` or `.msg` as an attachment, its SHA-256 and size, and the email's From, To, Cc, Date, and Message-ID. `doteml verify` checks that they still agree.

```console
$ doteml verify booking.pdf
booking.pdf
  embedded:   booking.eml (39,326 bytes)
  sha256:     3b65897b…a6d8d538 recorded
              3b65897b…a6d8d538 computed  OK
  From:       Northwind Ferries <bookings@northwind.example>  OK
  To:         Sam Rivera <sam@example.com>  OK
  Date:       Fri, 04 Dec 2026 09:12:40 -0600  OK
  Message-ID: <nf-48213.20261204@northwind.example>  OK
VERIFIED: the PDF carries its source email unchanged.
```

This catches corruption and a naive edit. It is not a signature, and it does not prove who sent the message. More in [docs/verify.md](docs/verify.md).

## Privacy and security

- JavaScript in the message does not run. The body sits in a sandboxed frame below the header block.
- Real pictures are fetched by doteml, with no cookies and no Referer, and placed in the page.
- Tracking pixels are dropped, and the header says how many, for example "Blocked 3 tracking pixels".
- `--no-remote-images` contacts nothing. `--allow-trackers` loads the pixels too.
- A private, loopback, or link-local address is never requested.

A picture whose URL is unique to the recipient is still fetched by default, and that request can tell the sender the mail was opened. The full rules are in the [security model](docs/security-model.md). To report a vulnerability, see [SECURITY.md](SECURITY.md).

## Right-click

| OS | Where it appears |
|----|------------------|
| macOS | Right-click, Quick Actions, **Convert EML to PDF** |
| Windows | Right-click, Send to, **Convert EML to PDF** |
| Linux | Right-click, Open With, **Convert EML to PDF** |

macOS adds it the first time you run doteml. On Windows and Linux, run `doteml install`. Remove it with `doteml uninstall`. If it does not show up, run `doteml doctor --fix`. Details are in [docs/right-click.md](docs/right-click.md).

## Rendering engines

| OS | Default engine | Needs |
|----|----------------|-------|
| macOS | WebKit (built in) | nothing |
| Windows | Microsoft Edge (built in) | nothing |
| Linux | Chrome, Chromium, Edge, or Brave | one of those, version 110+ (or Firefox 140+) |

HTML output needs no engine. Pick one yourself with `--backend chrome|webkit|firefox`. With WebKit, a PDF is one page as tall as the email. For a fixed paper size, use Chrome or Firefox. See [docs/rendering.md](docs/rendering.md).

## Documentation

- [Install](docs/install.md): every install method, the container image, checking a download
- [Usage](docs/usage.md): options, what the output contains, limitations
- [Verify](docs/verify.md): what a PDF carries and what `verify` proves
- [Security model](docs/security-model.md): scripts, remote images, tracking pixels
- [Rendering engines](docs/rendering.md): WebKit, Chrome, Firefox, paper sizes
- [Outlook .msg](docs/outlook-msg.md): what is read from a `.msg` file
- [Right-click](docs/right-click.md): the Finder, Explorer, and Linux actions
- [Changelog](CHANGELOG.md)

## Contributing

```bash
git clone https://github.com/cyberbanksy/.eml.git && cd .eml
cargo test
```

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT. See [LICENSE](LICENSE).
