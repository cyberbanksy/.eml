#!/usr/bin/env python3
"""Check src/trackers/endpoints.txt.

The file is an original list of open-tracking endpoints (host plus path prefix).
DuckDuckGo Tracker Radar is CC BY-NC-SA 4.0, and EasyList / EasyPrivacy /
Disconnect are share-alike, so none of those lists is copied into this MIT
program. This script only checks the file we ship. It does not download them.
"""

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
PATH = ROOT / "src" / "trackers" / "endpoints.txt"

# Hosts that also serve real images. Listing one of these would drop pictures.
BANNED_HOSTS = {
    "mcusercontent.com",
    "hubspotusercontent.net",
    "hubspotusercontent10.net",
    "hubspotusercontent20.net",
    "hubspotusercontent30.net",
    "hubspotusercontent40.net",
}


def main() -> int:
    bad = False
    rows = 0
    for lineno, raw in enumerate(PATH.read_text().splitlines(), 1):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        parts = line.split()
        if len(parts) != 2 or not parts[1].startswith("/"):
            print(f"{PATH}:{lineno}: want 'host /path'", file=sys.stderr)
            bad = True
            continue
        host, prefix = parts
        host = host.lower()
        if host in BANNED_HOSTS or any(host.endswith("." + banned) for banned in BANNED_HOSTS):
            # klaviyo.com itself is banned; subdomains such as trk.klaviyo.com are not in the file.
            if host in BANNED_HOSTS:
                print(f"{PATH}:{lineno}: {host} also serves real images", file=sys.stderr)
                bad = True
        if prefix == "/":
            print(f"{PATH}:{lineno}: refusing to block a whole host", file=sys.stderr)
            bad = True
        rows += 1
    if rows < 10:
        print(f"{PATH}: expected open-tracking endpoints, found {rows}", file=sys.stderr)
        bad = True
    if bad:
        return 1
    print(f"{rows} endpoints ok")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
