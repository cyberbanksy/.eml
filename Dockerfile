# Headless Chromium so `docker run -v "$PWD":/data ghcr.io/cyberbanksy/doteml`
# converts mail without a browser on the host. Debian, not Ubuntu: Ubuntu's
# chromium package is a snap wrapper that does not run here.
# The digests are the multi-arch manifest lists.

FROM rust:1.88-bookworm@sha256:af306cfa71d987911a781c37b59d7d67d934f49684058f96cf72079c3626bfe0 AS build

WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release --locked

FROM debian:bookworm-slim@sha256:e67eeead736ff7bbe258ef088bff683635c561b1fcfefad0806c1df4ab49ce0e

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        chromium \
        ca-certificates \
        fonts-liberation \
    && rm -rf /var/lib/apt/lists/* \
    && test -x /usr/bin/chromium

# uid 1000 matches the first user on a typical desktop. /bin/false is in the
# base image; the account never logs in.
RUN useradd --create-home --uid 1000 --shell /bin/false doteml \
    && mkdir -p /data \
    && chown doteml:doteml /data

COPY --from=build /src/target/release/doteml /usr/local/bin/doteml
COPY --from=build /src/target/release/eml2pdf /usr/local/bin/eml2pdf
COPY --from=build /src/target/release/eml2png /usr/local/bin/eml2png
COPY --from=build /src/target/release/eml2jpg /usr/local/bin/eml2jpg
COPY --from=build /src/target/release/eml2html /usr/local/bin/eml2html

USER doteml
WORKDIR /data

# Chromium's sandbox needs user namespaces. Docker's default seccomp profile
# blocks those, and /dev/shm in a container is too small for Chrome. Page
# scripts stay off and the fetch policy is unchanged; the container is the boundary.
ENV HOME=/tmp \
    DOTEML_BROWSER=/usr/bin/chromium \
    DOTEML_CHROME_NO_SANDBOX=1

LABEL org.opencontainers.image.source="https://github.com/cyberbanksy/.eml" \
      org.opencontainers.image.licenses="MIT" \
      org.opencontainers.image.title="doteml" \
      org.opencontainers.image.description="Convert .eml files to PDF, PNG, JPG, or HTML"

ENTRYPOINT ["doteml"]
CMD ["--help"]
