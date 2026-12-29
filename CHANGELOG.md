# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow
[Semantic Versioning](https://semver.org/).

## Unreleased

## 0.2.10 - 2026-12-28

### Fixed

- Chrome and Firefox PDFs start the message body on page 1, under the header, and break pages between lines of text. The body used to sit in a frame, which a browser does not split across pages: it moved the whole body to page 2, leaving page 1 with only the header, and cut it into page-tall slices that went through a line of text at some page breaks. Those two browsers now copy the body out of the frame before rendering, into a box that keeps the message's styles and drawing away from the header. WebKit, which writes one tall page, and HTML output keep the frame.
- A long email with many images no longer fails with "Timed out waiting for Page.printToPDF" (or the Firefox or WebKit equivalent) on a busy or slow computer. Printing the PDF or capturing the image could take longer than the backend allowed for it (15 to 60 seconds, depending on the backend). That step now has two minutes in every backend. `DOTEML_DEBUG=1` also shows how long each step of a Chrome or Firefox render took.

### Changed

- The header block uses the system interface font (`system-ui`, then `sans-serif`) instead of naming Apple, Segoe UI and Roboto fonts. On macOS and Windows that is the same font as before. On Linux the header follows the desktop's interface font.

## 0.2.9 - 2026-12-07

### Security

- `serde_json` is raised from 1.0.154 to 1.0.157, which fixes RUSTSEC-2026-0649 and RUSTSEC-2026-0650. The second one lets crafted JSON overflow the stack. doteml reads JSON only from the browser it starts.

## 0.2.8 - 2026-12-06

### Security

- Windows: Chrome and Edge are driven over a private pipe, as on macOS and Linux. They used to be driven over a DevTools port on 127.0.0.1. That port has no authentication, so another account on the same machine could connect to it while doteml ran, read the email being converted, and read files as the user. The pipe needs Chrome or Edge 117 or newer. An older browser, and a doteml started with "Run as administrator" (where Chrome relaunches itself and cannot inherit the pipe), still use the port, and doteml now prints a warning when it does. `doteml doctor` has a `Control:` line that shows the channel in use.

## 0.2.7 - 2026-12-06

### Added

- `--page-size letter|a4|legal|a3|a5` and `--orientation portrait|landscape` for PDF output. The default is still US Letter portrait. WebKit keeps writing one page as tall as the email and says so when another size is requested. Chrome and Firefox paginate. These apply to `.msg` as well as `.eml`.
- `--extract-attachments [DIR]` writes non-inline attachments beside the output, or into `DIR`. File names from the email are reduced to one safe component, using the same "stay inside this directory" check as `verify --extract`. New files are mode 0600 and are not written through a symlink or over an existing file. A file that already holds the same bytes is accepted, so converting the same email again does not fail. `.msg` attachments are included.
- A directory of `.eml` and `.msg` files can be converted with `doteml INPUT_DIR -o OUTPUT_DIR` and optional `--recursive`. Failures are reported, the rest continue, and the exit code is non-zero if any failed. Inputs that would write the same file get separate names (`a.eml` and `a.msg` become `a.eml.pdf` and `a.msg.pdf`; two input directories with the same name become `inbox-1` and `inbox-2`), also when several files are named on the command line. A run never replaces a file it wrote itself.
- A container image, published to `ghcr.io/cyberbanksy/doteml` when a release is tagged, with headless Chromium. It runs as a non-root user.
- Outlook `.msg` input. `doteml file.msg` uses the same header block, body frame, and PDF, PNG, JPG, and HTML output as `.eml`. The PDF stores the original `.msg`. `doteml verify` checks that file. The README lists the RTF, code page, and embedded-message limits.
- Tracking pixels are blocked by default. An image is dropped when its width or height is 0 to 2 pixels, when its URL is an exact open-tracking endpoint from the bundled list, or when the downloaded file decodes to 2×2 pixels or smaller. The header says how many were blocked. Other images are fetched and kept. An image that cannot be fetched is left out, and the header and a note say how many. `--allow-trackers` or `--remote-images` loads the pixels too. `--no-remote-images` still contacts nothing. The right-click action uses the default and does not pass `--remote-images`.

### Fixed

- An HTML or plain-text part that carries a filename (`Content-Type: ...; name="message.html"`, or `Content-Disposition: inline; filename=...`) is rendered as the message body again. It is listed as an attachment only when the disposition is explicitly `attachment`.
- An image attachment that has a Content-ID but is not shown in the body is listed under Attachments and written by `--extract-attachments`. It used to be treated as an inline picture and left out of both. Gmail puts a Content-ID on every attachment, so photos attached from Gmail were affected. An image the body does show through a `cid:` URL is still inline and not listed.
- A remote SVG image (a logo, most often) is drawn. It was placed in the page without its type, and a browser does not draw an untyped SVG.
- GB2312, GBK, GB18030, Shift_JIS, Big5 and ISO-2022-JP message bodies are decoded. mail-parser is built with its `full_encoding` feature, which is what decodes those charsets.
- A `.msg` whose RTF body nests thousands of groups no longer takes minutes to read. Each character used to cost as much as the nesting depth.
- A whitespace-only HTML part in `multipart/alternative` no longer hides a useful text/plain part. The plain part is shown.
- `doteml verify --extract DIR` keeps the embedded file inside `DIR`. Only the file's base name is used; an empty name, `.` and `..` are rejected.
- `doteml verify --extract` creates the extracted file in one exclusive step. It used to check that nothing was there and then write, so a file or symlink placed in between could be written through.
- HTML, PDF, PNG and JPG output is created mode 0600 on Unix, including the PDF written when message metadata is added, and an `.eml` or `.msg` extracted from a PDF. Temporary files were already 0600.
- Remote images from servers that close the connection without the TLS goodbye are loaded. Google's image servers do this, and a complete download was thrown away as a failed fetch. A download now ends at its declared length, and a short body is still refused.
- The time limit for fetching an email's images also applies inside one download. A server that sent a byte every few seconds could keep a conversion, and the batch behind it, waiting far past the limit.
- Rewriting PDF metadata no longer deletes the rendered PDF when replacing it fails (Windows, or a cross-device rename). The rendered file stays in place unless the replacement succeeds.
- A message whose body is split into several parts (text, an attachment, more text, as Apple Mail writes it, or a mailing-list footer added as its own part) is rendered whole, in order. Only the first HTML part and the first plain part used to be shown; later ones were listed as files called "attachment". A plain part next to HTML parts is drawn as preformatted text. Inside one `multipart/alternative`, still only one rendering is used.
- The note about web images left out by `--no-remote-images` also notices stylesheets and SVG images loaded via `href`, and resources loaded via `data=`. An ordinary link (`<a href>`) still does not count, because it is not fetched.

### Security

- Windows: the Send To entry could run commands hidden in a file name. It was a batch file, which Explorer runs through `cmd.exe`, quoting a path only when it contains a space. A file named `Invoice&calc&.eml` in a folder without spaces ran `calc` when it was sent to "Convert EML to PDF". Versions 0.2.0 to 0.2.6 are affected, for anyone who ran `doteml install` on Windows. The entry is now a shortcut straight to `doteml.exe`, so Explorer starts the program itself and no shell reads the file names. The old batch file is replaced the next time doteml runs, or removed if the shortcut cannot be written; `doteml install` adds it again.
- A tampered PDF could make `doteml verify --extract DIR` write the embedded file outside `DIR` (`/tmp/x.eml` or `../x.eml`, because `Path::join` with an absolute path replaces the directory). The destination is now `DIR` plus the embedded file's base name, and it has to stay inside `DIR`.
- `<link>` tags are removed from the message before render. A stylesheet link could not load anyway, but `rel="dns-prefetch"` and `rel="preconnect"` hints are outside the page policy, so a browser might look up or connect to a host the sender chose. The page also asks the browser not to prefetch DNS for links, and Chrome is started with DNS prefetch off. Whether a lookup actually left the machine before this change was not measured.
- With several input files and `--extract-attachments DIR`, an input named `...eml` got the folder `DIR/..`, so its attachments were written beside `DIR` instead of inside it (a new file only; nothing was replaced). Each email's folder name is now reduced to plain path components, and `message` is used when nothing is left.
- Converted mail was written mode 0644, so other accounts on a shared machine could read it. Output files are mode 0600 on Unix.
- While message metadata was added to a PDF, the temporary copy (`<name>.pdf.tmp`, with the original email inside) was created mode 0644 and narrowed to 0600 only after it was written. Another account on the same machine that could reach the output folder could open it in that moment. It is now created 0600 before anything is written.
- `--extract-attachments` uses that same inside-directory check. A name from the email cannot leave the destination. The container turns off Chromium's process sandbox (`DOTEML_CHROME_NO_SANDBOX=1`) because Docker's default seccomp profile blocks the user namespaces that sandbox needs. Page scripts stay off, and remote images follow the same rules as on the host.
- A remote image whose fetch failed used to be left in the page for the browser, and the page policy was opened to `http:` and `https:` for it. That also loaded every remote URL doteml had not rewritten (a tracking pixel in a CSS background, a remote stylesheet, an address on the local network), so a sender could switch the protection off by adding one image that returns an error. The browser now never loads a remote URL. An image that cannot be fetched is left out and counted. This code was not in a release.

## 0.2.6 - 2026-12-03

### Added

- Firefox backend: `--backend firefox` (or `gecko`) renders PDF, PNG and JPG with Firefox 140+ or another Gecko browser (ESR, Developer Edition, Nightly, LibreWolf) over WebDriver BiDi, with the same blocking of remote content and scripts as the Chrome backend. `DOTEML_FIREFOX` points at a specific browser, and `auto` uses Firefox when no Chrome-family browser is installed.

### Changed

- The command line now loads an email's web images by default, the same as the right-click action, so the PDF looks the way the email did in your mail app. Loading them contacts the sender's servers, as a mail app does when it shows images. Add `--no-remote-images` for a PDF that contacts nothing. `--remote-images` is still accepted and changes nothing.

## 0.2.5 - 2026-12-03

### Changed

- The right-click action (macOS Quick Action, Windows Send to, Linux Open With) now loads the email's web images, so the PDF looks the way the email did in your mail app instead of showing empty boxes. Loading them contacts the sender's servers, as a mail app does when it shows images. The command line still blocks them unless you add `--remote-images`. A Quick Action installed by an earlier version is updated the next time doteml runs; on Windows and Linux, run `doteml install` again.

### Added

- When the command line leaves out an email's web images, doteml says so and how to include them.

## 0.2.4 - 2026-12-02

### Fixed

- macOS: the Quick Action now appears in Finder's right-click menu on a Mac whose settings stored its menu flags as text instead of on/off values. macOS ignores text values there, so the action stayed hidden and install never repaired it.
- Windows: converting from an elevated (administrator) shell no longer fails with "Browser exited on startup", and no longer leaves a headless Chrome and a temporary profile behind after each run.

### Security

- Release builds check the cargo-dist, cargo-cyclonedx and rustup installers against pinned SHA-256 hashes before running them.
- The crates.io publish job builds the exact tagged commit.
- Drop the unmaintained `chrono` crate (RUSTSEC-2026-0543), which lopdf pulled in by default and doteml never used.

### Changed

- Updated clap, sha2, regex and plist.

## 0.2.3 - 2026-11-09

### Added

- `doteml doctor --fix` installs the macOS Quick Action, or shows it again if it is hidden.
- Releases are published to crates.io, so `cargo install doteml` works.

### Fixed

- The macOS Quick Action now appears in Finder's right-click menu: doteml marks it as shown in the services preferences, as Automator does, instead of leaving it off under System Settings → Extensions. Actions installed by 0.2.1 or 0.2.2 are switched on the next time doteml runs, unless you turned them off. `doteml doctor` reports when the action is hidden.
- Chrome backend: an email taller than 65,535 px written as JPG left an empty file and reported success; doteml now stops with a clear error (JPEG cannot hold more), and treats any empty render from the browser as a failure.
- WebKit backend: the same JPG case, and PNGs WebKit cannot encode (around 200,000 px tall), now say why and suggest `-f pdf` or `--backend chrome` instead of "cannot encode WebKit snapshot".
- Passing a directory or a file with no extension names what was given instead of printing an empty "got:".
- The README's Homebrew lines paste cleanly in zsh; `brew trust` is required by Homebrew 7.
- Debug builds (`cargo run`, `cargo test`) no longer install a Quick Action that points at `target/debug`.

### Changed

- lopdf 0.47.

## 0.2.2 - 2026-11-05

### Fixed

- Release builds for Apple Silicon Macs run on the `macos-15` runner; GitHub no longer accepts `macos-14`, so 0.2.1 never published binaries.

## 0.2.1 - 2026-11-05

### Security

- Generate the page's CSP nonce from the operating system's secure RNG.

### Added

- On macOS, the Finder Quick Action is set up automatically on first run, and `doteml doctor` shows whether it is installed.
- Fuzz targets for email parsing and PDF verification (`cargo fuzz`), run in CI.
- Release archives ship their SLSA build-provenance bundle (`*.intoto.jsonl`) and a CycloneDX SBOM.
- macOS binaries are signed and notarized when signing secrets are configured.

## 0.2.0 - 2026-11-05

### Added

- Rewritten in Rust as one small binary, `doteml`, with `eml2pdf`, `eml2png`, `eml2jpg` and `eml2html` shortcuts.
- Native WebKit rendering on macOS, with no browser needed; Chrome, Chromium or Edge elsewhere.
- Self-verifying PDFs: the original `.eml` and its SHA-256 are embedded, and `doteml verify` checks them.
- Right-click integration: a macOS Quick Action, Windows "Send to", and a Linux desktop entry (`doteml install`).
- Installers: shell, PowerShell, MSI and Homebrew.

### Security

- The message body renders in a sandboxed, script-free frame under a strict CSP, so it cannot overlay or restyle the header block.
- Remote content is blocked unless `--allow-remote` is given.
