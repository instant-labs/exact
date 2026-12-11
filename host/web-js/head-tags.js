// A view's `head` as tags in a page's `<head>` (LLP 1048.003 D1): the one rule a render writes (render.mjs
// `crawled`) and the runtime keeps as the page moves (document.js `publish`), so a moved page's head is the head a
// render of its view has. page.rs `head_tags` and the wasm host's document-glue.js `headTags` are held to it by
// host/web/src/head_cases.tsv.

/** `url` if it navigates (document_url.rs `navigable`), under the app's mount (`mounted`, where it has one) and
 * absolute against the manifest's `origin` (page.rs `absolute`); else null. */
function crawlable(url, origin, mounted) {
  url = url.replace(/^[\0- ]+|[\0- ]+$/g, '').replace(/[\t\n\r]/g, '');
  try { if (!['http:', 'https:', 'mailto:', 'tel:'].includes(new URL(url, 'https://render.invalid/').protocol)) return null; } catch { return null; }
  if (mounted) url = mounted(/^[?#]/.test(url) ? '/' + url : url);
  if (!origin || /^[a-z0-9+.-]+:/i.test(url) || url.startsWith('//')) return url;
  return origin.replace(/\/+$/, '') + (url.startsWith('/') ? '' : '/') + url;
}

/** A head's `languages` as [language, URL] pairs: its words split at ASCII white space, two by two, the first pair of
 * each language (named in any case) kept, as runner/src/head.rs `Head::languages` reads them; a last word with no URL
 * names none. */
export function languagePairs(text) {
  const words = text ? text.split(/[\t\n\f\r ]+/).filter(Boolean) : [], seen = new Set(), pairs = [];
  for (let i = 0; i + 1 < words.length; i += 2) {
    const key = words[i].toLowerCase();
    if (!seen.has(key)) { seen.add(key); pairs.push([words[i], words[i + 1]]); }
  }
  return pairs;
}

/** The tags in a render's order, each `[key, name, value]`: `<meta key="name" content="value">`, the canonical
 * `<link rel="canonical" href="value">`, and after the rest each of the page's other languages, `<link rel="alternate"
 * hreflang="name" href="value">` (`key` `hreflang`). `head` holds the active head's `description`, `robots`,
 * `canonical`, `url`, `image`, `imageType`, `imageWidth`, `imageHeight`, `locale` and `languages`, an empty one being
 * none; `title` is the page's and `name` the app's. `og:url` is the head's `url`, else the canonical, else `location`,
 * the page's address under its mount, where the manifest gives an origin. `og:image:type`, `og:image:width`, and
 * `og:image:height` are emitted only when `image` is non-empty and crawlable. A language's URL is made absolute as the
 * canonical is, and one that does not navigate is none. */
export function headTags(head, title, name, location, origin, mounted) {
  const url = v => v ? crawlable(v, origin, mounted) : null;
  const description = head.description || null, canonical = url(head.canonical), image = url(head.image);
  return [
    ['name', 'description', description], ['name', 'robots', head.robots || null], ['rel', 'canonical', canonical],
    ['property', 'og:type', 'website'], ['property', 'og:site_name', name], ['property', 'og:locale', head.locale || null],
    ['property', 'og:title', title], ['property', 'og:description', description],
    ['property', 'og:url', url(head.url) ?? canonical ?? (origin ? crawlable(location, origin) : null)],
    ['property', 'og:image', image],
    ['property', 'og:image:type', image ? (head.imageType || null) : null],
    ['property', 'og:image:width', image ? (head.imageWidth || null) : null],
    ['property', 'og:image:height', image ? (head.imageHeight || null) : null],
    ['name', 'twitter:card', image ? 'summary_large_image' : 'summary'],
    ['name', 'twitter:title', title], ['name', 'twitter:description', description], ['name', 'twitter:image', image],
    ...languagePairs(head.languages).map(([language, href]) => ['hreflang', language, url(href)]),
  ].filter(tag => tag[2] != null);
}
