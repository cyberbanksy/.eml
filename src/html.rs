use std::sync::LazyLock;

use base64::Engine;
use regex::{Captures, Regex};

use crate::parser::ParsedEmail;

/// Inline `cid:` images larger than this are left unresolved instead of being
/// base64-embedded, which would multiply memory use several times over.
pub const MAX_INLINE_IMAGE_BYTES: usize = 25 * 1024 * 1024;

/// Id of the frame that holds the untrusted message body.
pub const BODY_FRAME_ID: &str = "doteml-body";

/// The header names only generic font families (`system-ui`, `sans-serif`). A web
/// font cannot take a generic name, so the message's `@font-face` rules, which the
/// Chrome and Firefox renderers copy into the page (see [`UNFRAME_SCRIPT`]), cannot
/// change how the header is drawn. Its sizes are in pixels, because those renderers
/// also give the page the message's root font size.
pub const HEADER_CSS: &str = "\
html,body{margin:0;background:#fff}
#doteml-hdr,#doteml-hdr *{box-sizing:border-box}
#doteml-hdr{font-family:system-ui,sans-serif;font-size:16px;\
margin:0;padding:24px 24px 0;color:#1a1a1a;line-height:1.5;background:#fff}
#doteml-hdr .eml-hdr{border-bottom:2px solid #e5e5e5;padding-bottom:16px;margin-bottom:20px}
#doteml-hdr .eml-subj{font-size:18px;font-weight:600;margin:0 0 12px;color:#111}
#doteml-hdr table{border-collapse:collapse;font-size:13px;color:#555}
#doteml-hdr td{padding:1px 0;vertical-align:top;word-break:break-word}
#doteml-hdr td.l{color:#888;font-weight:500;padding-right:12px;white-space:nowrap}
#doteml-body{display:block;width:100%;height:150px;border:0;margin:0;padding:0}
#doteml-msg{display:block;contain:paint;margin:0;padding:0;border:0}
html,body,#doteml-hdr *{-webkit-print-color-adjust:exact;print-color-adjust:exact}
";

/// Styles for the body frame itself (the message's own CSS applies on top).
const BODY_CSS: &str =
    "html,body{margin:0}*{-webkit-print-color-adjust:exact;print-color-adjust:exact}";

/// Sizes the body frame to its content when the HTML is opened in a browser.
/// During PDF/PNG rendering scripts are off and the backend runs [`RESIZE_SCRIPT`].
const RESIZE_ON_LOAD: &str = "\
var f=document.getElementById('doteml-body');\
function fit(){try{var d=f.contentDocument;\
f.style.height=Math.max(d.documentElement.scrollHeight,d.body?d.body.scrollHeight:0)+'px'}catch(e){}}\
f.addEventListener('load',fit);fit();";

/// Run by the renderer after load: fits the body frame to its content and
/// returns the full document height in CSS pixels.
pub const RESIZE_SCRIPT: &str = "\
(function(){var f=document.getElementById('doteml-body');\
if(f){var d=f.contentDocument;\
f.style.height=Math.max(d.documentElement.scrollHeight,d.body?d.body.scrollHeight:0)+'px'}\
return Math.ceil(Math.max(document.documentElement.scrollHeight,document.body?document.body.scrollHeight:0))})()";

/// Run by the Chrome and Firefox renderers after load, while page scripts are off.
///
/// A browser never breaks a frame across pages: it moves the frame to page 2 and
/// slices it into page-tall pieces, through the middle of a line of text. So the
/// body document is copied out of the frame into a shadow tree, where it flows and
/// breaks like the rest of the page, and the frame is removed.
///
/// The message keeps its isolation. Its styles apply only inside the shadow tree.
/// The shadow root hangs off an inner box, so the message's `:host` rules reach that
/// box and nothing above it. The outer box, `#doteml-msg`, is styled only by doteml:
/// paint containment clips everything the message draws to that box under the header,
/// and makes it the containing block for fixed and absolute positioning.
///
/// The copy is built element by element from the frame's document tree, not cloned,
/// so only what is listed here crosses over: elements and text, with their attributes.
/// Scripts, frames, plugins, templates, `meta`, `base` and `link` elements are left
/// out, and so are `on…` attributes and the contents of any shadow root in the message
/// (a cloned declarative shadow root would carry its own frames and scripts with it).
///
/// An element keeps the whole name the HTML parser gave it. `<o:p>` is an unknown
/// element named `o:p`, not a `p` with a prefix, and `createElementNS` would split it at
/// the colon: Outlook's `<o:p>` would become a paragraph, and `<x:iframe>` would get past
/// the list above as a real frame. So HTML elements are made with `createElement`, which
/// does not split. Any other name with a colon, and any name the browser refuses
/// (`<https://…>` typed as text), becomes a plain unknown element, `doteml-tag`.
/// `noscript` becomes a plain element, so its fallback still shows where scripts are on.
///
/// The frame drew the message on its own canvas, so some of that is carried over: the
/// box is at least as tall as the frame's document was (content placed below the text
/// with absolute or fixed positioning still shows), it takes the background the frame's
/// canvas had, and the page's root font size becomes the message's, for `rem` units.
/// The header sets its own sizes in pixels (see [`HEADER_CSS`]).
///
/// `:root` matches nothing inside a shadow tree, so the message's selectors that use
/// it are rewritten, in the message's own style sheets, to its copied `html` element,
/// with the same specificity. That keeps CSS variables declared on `:root` working.
///
/// Browsers ignore `@font-face` inside a shadow tree, so the message's `@font-face`
/// rules are copied into the page, one parsed rule at a time, inside the `@media` and
/// `@supports` rules that held them; anything that does not parse as exactly that is
/// dropped. The header names only generic font families, which a web font cannot take.
///
/// The frame is removed last. Returns `ok`, or why it did nothing: on an error the page
/// is put back as it was and the frame stays.
pub const UNFRAME_SCRIPT: &str = "\
(function(){var f=document.getElementById('doteml-body');if(!f)return 'noframe';\
var d;try{d=f.contentDocument}catch(e){return 'err:'+e}\
if(!d||!d.documentElement||!d.defaultView)return 'nodoc';\
var o=document.createElement('div'),q=null,root=document.documentElement;\
try{var w=d.defaultView,re=d.documentElement,rs=w.getComputedStyle(re),\
bs=d.body?w.getComputedStyle(d.body):null,\
fromBody=!!bs&&rs.backgroundColor==='rgba(0, 0, 0, 0)'&&rs.backgroundImage==='none',\
bg=fromBody?bs:rs,canvas=null;\
o.id='doteml-msg';\
o.style.minHeight=Math.max(re.scrollHeight,d.body?d.body.scrollHeight:0)+'px';\
o.style.fontSize='medium';\
['backgroundColor','backgroundImage','backgroundRepeat','backgroundPosition','backgroundSize']\
.forEach(function(p){o.style[p]=bg[p]});\
var h=o.appendChild(document.createElement('div')),r=h.attachShadow({mode:'open'}),\
skip=/^(script|iframe|frame|frameset|object|embed|applet|portal|fencedframe|meta|base|link|template)$/i;\
function el(ns,n){if(n==='noscript')return document.createElement('doteml-noscript');\
try{if(ns===root.namespaceURI)return document.createElement(n);\
if(n.indexOf(':')<0)return document.createElementNS(ns,n)}catch(x){}\
return document.createElementNS(ns,'doteml-tag')}\
function cp(c){if(c.nodeType===3)return document.createTextNode(c.data);\
if(c.nodeType!==1||skip.test(c.localName))return null;\
var e=el(c.namespaceURI,c.localName);\
for(var i=0;i<c.attributes.length;i++){var a=c.attributes[i];\
if(!/^on/i.test(a.localName))try{e.setAttributeNS(a.namespaceURI,a.name,a.value)}catch(x){}}\
for(var k=c.firstChild;k;k=k.nextSibling){var x=cp(k);if(x)e.appendChild(x)}\
if(c===(fromBody?d.body:re))canvas=e;return e}\
r.appendChild(cp(re));\
if(canvas)canvas.style.setProperty('background','none','important');\
f.parentNode.insertBefore(o,f);\
var faces=[];function walk(l,a,z){for(var i=0;i<l.length;i++){var x=l[i];\
if(x instanceof CSSFontFaceRule){faces.push(a+x.cssText+z);continue}\
if(x instanceof CSSStyleRule&&/:root/i.test(x.selectorText))\
x.selectorText=x.selectorText.replace(/:root(?![\\w-])/gi,':is(html,.doteml-root)');\
if(x instanceof CSSMediaRule)walk(x.cssRules,a+'@media '+x.media.mediaText+'{','}'+z);\
else if(x instanceof CSSSupportsRule)walk(x.cssRules,a+'@supports '+x.conditionText+'{','}'+z);\
else if(x.cssRules)walk(x.cssRules,a,z)}}\
for(var i=0;i<r.styleSheets.length;i++){try{walk(r.styleSheets[i].cssRules,'','')}catch(e){}}\
function face(x){while(x instanceof CSSMediaRule||x instanceof CSSSupportsRule){\
if(x.cssRules.length!==1)return false;x=x.cssRules[0]}return x instanceof CSSFontFaceRule}\
if(faces.length){q=document.head.appendChild(document.createElement('style'));var s=q.sheet;\
faces.forEach(function(c){try{var k=s.insertRule(c,s.cssRules.length);\
if(!face(s.cssRules[k]))s.deleteRule(k)}catch(e){}})}\
root.style.fontSize=rs.fontSize;f.remove();return 'ok'}\
catch(e){o.remove();if(q)q.remove();root.style.fontSize='';return 'err:'+e}})()";

/// How many images in the moved body are still loading (they load again from their
/// `data:` URLs in the new document), plus one while a web font is loading. Reading
/// the page height first lays the page out, which is what starts the font loads.
pub const PENDING_SCRIPT: &str = "\
(function(){var o=document.getElementById('doteml-msg');\
var r=o&&o.firstChild&&o.firstChild.shadowRoot;if(!r)return 0;\
void document.documentElement.offsetHeight;\
var n=document.fonts&&document.fonts.status==='loading'?1:0;\
r.querySelectorAll('img').forEach(function(i){if(!i.complete)n++});return n})()";

/// Reports the body frame's load state: `complete:<child nodes>` once it is ready.
pub const FRAME_STATE_SCRIPT: &str = "\
(function(){var f=document.getElementById('doteml-body');if(!f)return 'noframe';\
try{var d=f.contentDocument;if(!d)return 'nodoc';\
return d.readyState+':'+(d.body?d.body.childNodes.length:-1)}catch(e){return 'err:'+e}})()";

static CID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)(["'(\s=])cid:([^"'\s)>]+)"#).unwrap());
static META_REFRESH_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)<meta\b[^>]*http-equiv\s*=\s*["']?refresh[^>]*>"#).unwrap());
static BASE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<base\b[^>]*>").unwrap());
/// Every `<link>`. None can load under the page policy (stylesheets, icons), and
/// the hint kinds (`dns-prefetch`, `preconnect`) are not governed by that policy,
/// so a browser could look up or connect to a host the sender chose.
static LINK_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<link\b[^>]*>").unwrap());
/// Asks the browser not to resolve link targets ahead of a click.
const NO_DNS_PREFETCH: &str = r#"<meta http-equiv="x-dns-prefetch-control" content="off">"#;
/// An attribute or CSS `url()` that points at a web address (`http:`, `https:` or `//host`).
/// `href` counts on elements that fetch it (`link`, SVG `image` / `use`). An `<a href>` is
/// not fetched, so it does not count. `data` counts (`<object data>`).
static REMOTE_REF_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)(?:",
        r#"\b(?:src|srcset|background|poster|data)\s*=\s*["']?"#,
        r"|",
        r#"url\(\s*["']?"#,
        r"|",
        r#"@import\s+["']"#,
        r"|",
        r#"<(?:link|image|use)\b[^>]*?\bhref\s*=\s*["']?"#,
        r")\s*(?:https?:)?//",
    ))
    .unwrap()
});
static MIME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9!#$&^_.+-]+/[A-Za-z0-9!#$&^_.+-]+$").unwrap());

/// Same escaping as Python's `html.escape` (quotes included).
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(c),
        }
    }
    out
}

/// Header text as shown on the page: escaped, with Unicode bidi controls removed
/// so `evil.com` cannot be made to read as something else.
pub fn display(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .filter(|c| !matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'))
        .collect();
    escape(&cleaned)
}

pub fn csp(allow_remote: bool, nonce: &str) -> String {
    let remote = if allow_remote { " http: https:" } else { "" };
    format!(
        "default-src 'none'; frame-src about:; script-src 'nonce-{nonce}'; \
         img-src data:{remote}; style-src 'unsafe-inline'{remote}; font-src data:{remote}"
    )
}

fn safe_mime(content_type: &str) -> &str {
    if MIME_RE.is_match(content_type) {
        content_type
    } else {
        "application/octet-stream"
    }
}

/// Content-IDs the body points at with a `cid:` URL, lowercased.
pub(crate) fn referenced_cids(body: &str) -> std::collections::HashSet<String> {
    CID_RE
        .captures_iter(body)
        .map(|caps| caps[2].to_lowercase())
        .collect()
}

pub fn inline_cids(body: &str, eml: &ParsedEmail) -> String {
    let images: std::collections::HashMap<String, _> = eml
        .inline_images()
        .into_iter()
        .filter(|(_, att)| att.data.len() <= MAX_INLINE_IMAGE_BYTES)
        .map(|(cid, att)| (cid.to_lowercase(), att))
        .collect();
    if images.is_empty() {
        return body.to_string();
    }
    CID_RE
        .replace_all(body, |caps: &Captures<'_>| {
            match images.get(&caps[2].to_lowercase()) {
                Some(att) => format!(
                    "{}data:{};base64,{}",
                    &caps[1],
                    escape(safe_mime(&att.content_type)),
                    base64::engine::general_purpose::STANDARD.encode(&att.data)
                ),
                None => caps[0].to_string(),
            }
        })
        .into_owned()
}

pub(crate) fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn row(label: &str, value: &str) -> String {
    if value.is_empty() {
        return String::new();
    }
    format!(
        r#"<tr><td class="l">{label}</td><td>{}</td></tr>"#,
        display(value)
    )
}

/// A fresh 128-bit CSP nonce from the operating system's secure RNG.
fn nonce() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("operating system RNG unavailable");
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The trusted header block from the email's metadata.
pub fn header_block(eml: &ParsedEmail) -> String {
    header_block_with(eml, 0, 0)
}

pub(crate) fn header_block_with(
    eml: &ParsedEmail,
    blocked_pixels: usize,
    failed_images: usize,
) -> String {
    let attachments = eml
        .listed_attachments()
        .iter()
        .map(|a| format!("{} ({} bytes)", a.filename, thousands(a.display_len())))
        .collect::<Vec<_>>()
        .join(", ");
    let rows = [
        row("From", &eml.from),
        row("To", &eml.to),
        row("Cc", &eml.cc),
        row("Bcc", &eml.bcc),
        row("Reply-To", &eml.reply_to),
        row("Date", &eml.date),
        row("Message-ID", &eml.message_id),
        row("Attachments", &attachments),
    ]
    .concat();
    let mut note = if blocked_pixels == 0 {
        String::new()
    } else if blocked_pixels == 1 {
        "<p>Blocked 1 tracking pixel</p>".to_string()
    } else {
        format!("<p>Blocked {blocked_pixels} tracking pixels</p>")
    };
    if failed_images == 1 {
        note.push_str("<p>1 web image could not be loaded</p>");
    } else if failed_images > 1 {
        note.push_str(&format!(
            "<p>{failed_images} web images could not be loaded</p>"
        ));
    }
    format!(
        "<div id=\"doteml-hdr\"><div class=\"eml-hdr\"><div class=\"eml-subj\">{}</div>\
         <table>{rows}</table>{note}</div></div>",
        display(&eml.subject)
    )
}

/// The untrusted message body as a standalone document (goes inside the body frame).
pub fn body_document(eml: &ParsedEmail) -> String {
    body_fragment(eml)
}

pub(crate) fn body_fragment(eml: &ParsedEmail) -> String {
    let body = inline_cids(&eml.body_html(), eml);
    let body = META_REFRESH_RE.replace_all(&body, "");
    let body = BASE_RE.replace_all(&body, "");
    let body = LINK_RE.replace_all(&body, "");
    format!("{NO_DNS_PREFETCH}<style>{BODY_CSS}</style>{body}")
}

/// Whether the message body loads anything from the web (images, styles, fonts),
/// which is blocked unless remote content is allowed.
pub fn has_remote_content(eml: &ParsedEmail) -> bool {
    REMOTE_REF_RE.is_match(&eml.body_html())
}

/// A page with doteml's header block and the message body in an isolated,
/// script-free frame, so nothing in the message can draw over or restyle the header.
pub fn build_html(eml: &ParsedEmail, allow_remote: bool) -> String {
    assemble(eml, &body_fragment(eml), allow_remote, 0, 0)
}

pub(crate) fn assemble(
    eml: &ParsedEmail,
    fragment: &str,
    allow_remote: bool,
    blocked_pixels: usize,
    failed_images: usize,
) -> String {
    let nonce = nonce();
    let subject = display(&eml.subject);
    format!(
        "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{csp}\">\
         {NO_DNS_PREFETCH}\
         <title>{subject}</title>\
         <meta name=\"author\" content=\"{from}\">\
         <meta name=\"date\" content=\"{date}\">\
         <meta name=\"message-id\" content=\"{mid}\">\
         <style>{HEADER_CSS}</style></head><body>\
         {header}\
         <iframe id=\"{BODY_FRAME_ID}\" title=\"Message body\" sandbox=\"allow-same-origin\" \
         srcdoc=\"{srcdoc}\"></iframe>\
         <script nonce=\"{nonce}\">{RESIZE_ON_LOAD}</script>\
         </body></html>",
        csp = csp(allow_remote, &nonce),
        from = display(&eml.from),
        date = display(&eml.date),
        mid = display(&eml.message_id),
        header = header_block_with(eml, blocked_pixels, failed_images),
        srcdoc = escape(fragment),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_names_only_generic_fonts() {
        // A message's @font-face rules are copied into the page (Chrome, Firefox). A web
        // font cannot take a generic family name, so only those keep the header safe.
        let generic = ["system-ui", "sans-serif", "serif", "monospace"];
        let mut found = 0;
        for decl in HEADER_CSS.split("font-family:").skip(1) {
            let value = decl.split([';', '}']).next().unwrap();
            for family in value.split(',') {
                assert!(generic.contains(&family.trim()), "header font {family:?}");
            }
            found += 1;
        }
        assert!(found > 0);
    }

    #[test]
    fn thousands_separators() {
        assert_eq!(thousands(5), "5");
        assert_eq!(thousands(1234), "1,234");
        assert_eq!(thousands(1234567), "1,234,567");
    }

    #[test]
    fn escape_matches_python() {
        assert_eq!(
            escape(r#"<a href="x">'&'</a>"#),
            "&lt;a href=&quot;x&quot;&gt;&#x27;&amp;&#x27;&lt;/a&gt;"
        );
    }

    #[test]
    fn display_strips_bidi_controls() {
        assert_eq!(display("bank\u{202E}moc.live"), "bankmoc.live");
        assert_eq!(display("a\u{2066}b\u{2069}c"), "abc");
    }

    #[test]
    fn nonces_are_random_hex() {
        let (a, b) = (nonce(), nonce());
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn safe_mime_rejects_injection() {
        assert_eq!(safe_mime("image/png"), "image/png");
        assert_eq!(safe_mime("image/svg+xml"), "image/svg+xml");
        assert_eq!(
            safe_mime(r#"image/png" onerror="x"#),
            "application/octet-stream"
        );
    }
}
