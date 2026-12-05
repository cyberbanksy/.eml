# Install

## macOS and Linux

```bash
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/cyberbanksy/.eml/releases/latest/download/doteml-installer.sh | sh
```

## Homebrew

This line adds the tap, trusts it, installs doteml, and on macOS adds the right-click Quick Action:

```bash
brew tap cyberbanksy/eml https://github.com/cyberbanksy/.eml && brew trust cyberbanksy/eml && brew install doteml && doteml doctor
```

Homebrew 7 will not install from a third-party tap until you trust it. That is what `brew trust` does. To update later: `brew upgrade doteml`.

## Windows

Download the MSI from the [latest release](https://github.com/cyberbanksy/.eml/releases/latest), or:

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://github.com/cyberbanksy/.eml/releases/latest/download/doteml-installer.ps1 | iex"
```

## crates.io

Rust 1.88 or newer: `cargo install doteml`

Then run `doteml doctor`. It reports whether a rendering engine was found. On macOS, that first run also adds the Finder Quick Action. Right-click an `.eml` or `.msg` file, open Quick Actions, and choose **Convert EML to PDF**.

## Docker

The image is published to GHCR when a release is tagged. It includes headless Chromium and runs as uid 1000. It is `linux/amd64` and about 1.1 GB, most of it Chromium.

```bash
docker run --rm -v "$PWD":/data ghcr.io/cyberbanksy/doteml message.eml
docker run --rm -v "$PWD":/data ghcr.io/cyberbanksy/doteml --page-size a4 inbox -o out --recursive
```

Paths in the command are paths inside the container. The current directory is mounted at `/data`. To own the files as yourself, add `--user "$(id -u):$(id -g)"`.

Chromium's own sandbox is off in the container (`DOTEML_CHROME_NO_SANDBOX=1`). Docker's default seccomp profile blocks the user namespaces that sandbox needs, and `/dev/shm` is too small. The container is the boundary. Page scripts stay off, and remote images follow the same rules as on the host. The published image has a build-provenance attestation, like the release archives. See the [Dockerfile](../Dockerfile).

## Notes

Linux builds need glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36, or later).

macOS archives downloaded in a browser are quarantined by Gatekeeper ("cannot be opened because the developer cannot be verified"). The installer script and Homebrew are not. To clear a downloaded binary: `xattr -d com.apple.quarantine doteml`.

Every release archive has a GitHub build-provenance attestation and a CycloneDX SBOM. Check one with `gh attestation verify <archive> --repo cyberbanksy/.eml`. See [SECURITY.md](../SECURITY.md).

If the right-click action does not show up, run `doteml doctor --fix`.

---

Back to the [README](../README.md).
