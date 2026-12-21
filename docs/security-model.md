# Security model

How doteml handles a message it does not trust. To report a vulnerability, see [SECURITY.md](../SECURITY.md).

## Scripts and the page

JavaScript in the message does not run. Refresh redirects (`<meta http-equiv="refresh">`), `<base>` tags, and `<link>` tags (stylesheets, and the `dns-prefetch` and `preconnect` hints) are removed before render. The body sits in an iframe with `sandbox="allow-same-origin"` and no `allow-scripts`. The page Content-Security-Policy allows doteml's frame-sizing script, and only with a nonce from the operating system's random number generator. Images and fonts may come from `data:` URLs. Inline styles are allowed. `http:` and `https:` are never allowed in the page, whatever the image options: doteml fetches the pictures itself and places them in the page as `data:` URLs.

Chrome and Firefox then copy the body out of the frame into a shadow tree below the header, because a browser does not split a frame across PDF pages. The copy is built element by element from the message's document, so only elements, text and attributes cross over. Scripts, frames, plugins, templates, and `meta`, `base`, and `link` elements are left out, and so are `on…` event attributes and anything inside a shadow root the message declared. A tag with a prefix, such as Outlook's `<o:p>`, stays the unknown element it was in the message, so `<x:iframe>` does not become a frame. doteml switches page scripts off before the copy where the browser supports it, and the page policy blocks the message's scripts either way. The message's styles apply only inside the shadow tree, with one exception: browsers ignore `@font-face` there, so doteml copies the message's `@font-face` rules into the page, one parsed rule at a time, keeping any `@media` or `@supports` condition around them. The header names only the generic `system-ui` and `sans-serif` font families, which a web font cannot take, so those rules cannot change how the header is drawn. doteml also gives the page the message's root font size, so `rem` units keep their size; the header's sizes are in pixels. The box that holds the shadow tree is styled only by doteml: it clips everything the message draws, including fixed and absolutely positioned elements, to the area below the header. WebKit and HTML output keep the frame.

The browser makes no network requests. Chrome and Firefox refuse any request that is not the page itself or a `data:` URL. WebKit uses content rules that block http, https, and WebSocket requests.

## Remote images

Real pictures are fetched by doteml and placed in the page, so the browser does not have to ask the sender for them. A fetch sends no cookies, no Referer, and no cache headers, and it uses a generic User-Agent. Only `http` and `https` are fetched. A private, loopback, or link-local address is not requested, including after a redirect or a DNS lookup, and that URL is removed.

A fetch that fails or times out leaves the image out. The header then says so, for example "2 web images could not be loaded", and the command prints a note. The browser is not asked to load it instead. The browser checks neither the tracker list nor the address, and allowing it onto the web for one image would allow every other URL in the message too, including remote stylesheets and URLs doteml did not rewrite.

## Tracking pixels

Tracking pixels are dropped only in cases that are hard to mistake for a picture. An image with a width or height of 0, 1, or 2 pixels is dropped without a request. A URL that is an exact open-tracking endpoint from the bundled list is dropped without a request, for example `list-manage.com/track/open` or SendGrid `/wf/open`. After a download, an image that decodes to 2×2 pixels or smaller is dropped. The header then says how many tracking pixels were blocked. A path that merely contains words like "pixel" or "track" is not enough. A host that also serves real images, such as `mcusercontent.com`, a SendGrid image host, a HubSpot file CDN, or a Klaviyo image CDN, is not blocked as a whole. An image with no size, or larger than 2 pixels, that is not one of those endpoints is fetched and kept. `display:none` alone does not drop an image, because marketing mail hides real pictures that way.

`--no-remote-images` contacts nothing. `--allow-trackers`, or `--remote-images` with no value, loads the pixels as well. This catches the usual open-tracking pixels. It does not catch a unique picture URL that happens to record a view. When a pixel is blocked, the header says so, for example "Blocked 3 tracking pixels".

---

Back to the [README](../README.md).
