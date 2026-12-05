# Security policy

doteml renders untrusted email. Reports are welcome.

## Supported versions

Only the latest release gets fixes.

## Reporting a vulnerability

Do not open a public issue. Report it privately on GitHub: [Security, Report a vulnerability](https://github.com/cyberbanksy/.eml/security/advisories/new).

Include the `.eml` or `.msg` that triggers the problem, or a minimal one. Include the command you ran, your OS, and the backend. `doteml doctor` prints the backend. You should get a reply within 7 days. After a fix is released, the advisory is published with credit, unless you want to stay anonymous.

## Scope

In scope: anything a crafted email can do beyond producing its own rendering. Examples: fetching remote content when `--no-remote-images` is set, requesting a private, loopback, or link-local address (including after a redirect), reading local files, running a script in the header frame, spoofing the header block, writing outside the output path (including through an attachment file name or a symlink in the output directory), or forging a PDF that `doteml verify` accepts. Remote images are fetched by doteml with no cookies and no Referer. A tracking pixel of 0 to 2 pixels, or an exact open-tracking endpoint, is not requested.

## Verifying a release

Every release archive has a GitHub build-provenance attestation and a CycloneDX SBOM (`*.cdx.xml`). Each binary embeds its dependency list (`cargo audit bin doteml`):

```bash
gh attestation verify doteml-x86_64-unknown-linux-gnu.tar.xz --repo cyberbanksy/.eml
```

macOS binaries from signed releases have a Developer ID signature and are notarized by Apple:

```bash
codesign --verify --strict --verbose=2 "$(command -v doteml)"
```
