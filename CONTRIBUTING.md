# Contributing

## Setup

```bash
git clone https://github.com/cyberbanksy/.eml.git && cd .eml
cargo build
cargo run -- doctor
```

You need Rust 1.88 or newer. The Chrome backend tests need Chrome, Chromium, or Edge. Set `DOTEML_BROWSER=/path/to/chrome` to pick one.

Debug builds skip the macOS first-run Quick Action setup. `cargo run` does not install an action that points at `target/debug`.

## Tests

```bash
cargo test                 # everything for this OS
cargo test --test e2e      # one file
```

The tests render real emails, including `tests/fixtures/legoland.eml`. `tests/webkit.rs` compiles only on macOS. There it runs the built binary with `--backend webkit`. WebKit has to run on the process main thread. `cargo test` worker threads are not that thread.

To type-check the macOS code from Linux:

```bash
rustup target add aarch64-apple-darwin
cargo clippy --target aarch64-apple-darwin --all-targets -- -D warnings
```

## Fuzzing

```bash
cargo install cargo-fuzz
mkdir -p fuzz/corpus/eml
cargo +nightly fuzz run eml fuzz/corpus/eml tests/fixtures   # email parsing and page building
cargo +nightly fuzz run msg                                  # Outlook .msg parsing and page building
cargo +nightly fuzz run pdf                                  # embedded source extraction from PDFs
```

CI runs each target for a minute on every push.

## Lint

```bash
cargo fmt
cargo clippy --all-targets -- -D warnings
```

## Pull requests

- One feature or fix per PR.
- Add tests for new behavior.
- Keep commits short and imperative ("Add PNG output", not "Added PNG output support").

## Releases

Tag `vX.Y.Z` to match `Cargo.toml`, and push the tag. Or publish a GitHub Release with a new `vX.Y.Z` tag on `main`. cargo-dist builds the archives, the installers, and the MSI. It creates the GitHub Release. It commits `Formula/doteml.rb` to `main`, which is what makes `brew tap cyberbanksy/eml https://github.com/cyberbanksy/.eml` work.

`.github/workflows/release.yml` is hand-edited for that same-repo tap. If you run `dist generate` again, put these edits back:

- `publish-homebrew-formula` uses `ref: main` and `GITHUB_TOKEN`.
- The `host` job uploads into an existing release instead of failing.
- `build-local-artifacts` sets `CODESIGN_OPTIONS: runtime` (hardened runtime, required for notarization).
- The global build uploads `steps.cargo-cyclonedx.outputs.paths`. cargo-dist writes `output`.
- The workflow's default permission is `contents: read`. Only `host` and `publish-homebrew-formula` have `contents: write`.
- Actions are pinned to commit SHAs.
- Each build job copies its attestation bundle to `doteml-<target>.intoto.jsonl` so the file ships with the release.
- `publish-crate` runs at the end, with `actions: write`, and starts the crates.io publish.

### crates.io

`.github/workflows/publish-crate.yml` publishes each release to crates.io. The `publish-crate` job in the release workflow starts it after the release exists. crates.io trusted publishing refuses runs started by `workflow_run`, so the job is dispatched. You can also run the workflow by hand with a tag. Trusted publishing is used, so no token is stored after the first publish.

The first publish needs a token:

1. Create a token at crates.io → Account Settings → API Tokens. Scope: `publish-new`.
2. Save it as the `CARGO_REGISTRY_TOKEN` repository secret.
3. Run the workflow for the current tag.
4. On crates.io, open the crate → Settings → Trusted Publishing. Add GitHub repository `cyberbanksy/.eml`, workflow `publish-crate.yml`, environment `crates-io`.
5. Delete the repository secret and the token.

### macOS signing and notarization

Releases are signed and notarized only when these repository secrets exist (Settings → Secrets and variables → Actions). Without them, the binaries ship unsigned.

| Secret | Value |
|---|---|
| `CODESIGN_CERTIFICATE` | Your *Developer ID Application* certificate exported as `.p12`, base64-encoded (`base64 -i cert.p12 \| pbcopy`) |
| `CODESIGN_CERTIFICATE_PASSWORD` | The `.p12` export password |
| `CODESIGN_IDENTITY` | The certificate's name, e.g. `Developer ID Application: Jane Doe (TEAMID1234)` |
| `APPLE_API_KEY` | Contents of an App Store Connect API key (`AuthKey_XXXX.p8`, role *Developer*) |
| `APPLE_API_KEY_ID` | That key's ID |
| `APPLE_API_ISSUER` | The issuer ID shown above the key list in App Store Connect |

cargo-dist signs during the build. `.github/workflows/notarize.yml` submits the macOS archives to Apple after the release workflow succeeds. You can also run that workflow by hand with a tag.
