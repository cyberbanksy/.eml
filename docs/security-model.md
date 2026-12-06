# Security model

How doteml handles a message it does not trust. To report a vulnerability, see [SECURITY.md](../SECURITY.md).

## Scripts and the page

JavaScript in the message does not run. Refresh redirects (`<meta http-equiv="refresh">`), `<base>` tags, and `<link>` tags (stylesheets, and the `dns-prefetch` and `preconnect` hints) are removed before render. The body sits in an iframe with `sandbox="allow-same-origin"` and no `allow-scripts`. The page Content-Security-Policy allows doteml's frame-sizing script, and only with a nonce from the operating system's random number generator. Images and fonts may come from `data:` URLs. Inline styles are allowed. `http:` and `https:` are allowed in the page only when an image fetch failed and that image was left for the browser, or when `--allow-trackers` / `--remote-images` left one. `--no-remote-images` allows neither.

Chrome and Firefox refuse other network requests. A request has to be the page itself, a `data:` URL, or, when a remote image was left for the browser, an image, stylesheet, or font. WebKit uses content rules. With `--no-remote-images` those rules block http and https. When remote images are allowed, they still block scripts and several other request types.

## Remote images

Real pictures are fetched by doteml and placed in the page, so the browser does not have to ask the sender for them. A fetch sends no cookies, no Referer, and no cache headers, and it uses a generic User-Agent. Only `http` and `https` are fetched. A private, loopback, or link-local address is not requested, including after a redirect or a DNS lookup, and that URL is removed rather than left for the browser.

## Tracking pixels

Tracking pixels are dropped only in cases that are hard to mistake for a picture. An image with a width or height of 0, 1, or 2 pixels is dropped without a request. A URL that is an exact open-tracking endpoint from the bundled list is dropped without a request, for example `list-manage.com/track/open` or SendGrid `/wf/open`. After a download, an image that decodes to 2×2 pixels or smaller is dropped. The header then says how many tracking pixels were blocked. A path that merely contains words like "pixel" or "track" is not enough. A host that also serves real images, such as `mcusercontent.com`, a SendGrid image host, a HubSpot file CDN, or a Klaviyo image CDN, is not blocked as a whole. An image with no size, or larger than 2 pixels, that is not one of those endpoints is fetched and kept. `display:none` alone does not drop an image, because marketing mail hides real pictures that way.

A fetch that fails or times out leaves the original URL, and the browser loads it, unless `--no-remote-images` is set. That flag contacts nothing. `--allow-trackers`, or `--remote-images` with no value, loads the pixels as well. This catches the usual open-tracking pixels. It does not catch a unique picture URL that happens to record a view. When a pixel is blocked, the header says so, for example "Blocked 3 tracking pixels".

---

Back to the [README](../README.md).
