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

## Commits and pull requests

Pull requests are squash-merged, so the PR title becomes the commit on `main`. CI checks the title.

```text
type(scope): summary
```

- `type` is one of `feat`, `fix`, `docs`, `test`, `refactor`, `perf`, `build`, `ci`, `chore`, `revert`.
- `scope` is optional and names the part that changed: `cli`, `msg`, `pdf`, `verify`, `render`, `chrome`, `webkit`, `firefox`, `quick-action`, `docker`, `release`, `deps`.
- The summary is lower case and imperative, with no full stop. The whole title is 72 characters or fewer.
- One change per PR. A title that needs "and" is usually two PRs.

```text
feat(msg): read Outlook .msg files
fix(verify): keep extracted files inside the target directory
docs: move the reference sections into docs/
chore(deps): bump lopdf to 0.47
```

Use the body to say why, when the title does not. Wrap it at 72 columns. Leave out tool footers and HTML.

Add tests for new behavior.

## Releases

Maintainers: the release steps are in [RELEASING.md](RELEASING.md).
