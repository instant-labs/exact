// The web's neutral presentation, composed after the shared browser resets.
// @ref LLP 1115.000 D4 part B
import { createHash } from 'node:crypto';
import { readFileSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { parseColour, schemeColours } from '../../scripts/scheme-colours.mjs';

/** The shell inputs recorded by a web build's freshness receipt. */
export const SHELL_SOURCES = ['host/web/index.html', 'host/web/neutral.css', 'host/web/look.mjs', 'host/web/scheme.js', 'kernel/tables/schema.json', 'scripts/scheme-colours.mjs'];

/** Append the neutral sheet before the build minifies the shell's styles. */
export function withLook(shell) {
  const at = shell.indexOf('</style>');
  if (at < 0) throw new Error('the shell has no <style> to carry the neutral look');
  return shell.slice(0, at) + readFileSync(new URL('./neutral.css', import.meta.url), 'utf8') + appleColors() + shell.slice(at);
}

/** Exact's colour roles in Apple's palette, in every browser (LLP 1115.000 D4): the schema's pairs, measured from
 * UIKit, and in Safari the system's own where WebKit names one (`-apple-system-*`). Each is held as
 * `--exact-apple-<role>`, which an app's theme (LLP 1095 D4) leaves alone, for the glue to report to the kernel;
 * `--exact-apple-roles` names them. */
export function appleColors() {
  const { colors } = JSON.parse(readFileSync(new URL('../../kernel/tables/schema.json', import.meta.url), 'utf8'));
  // Exact's roles (CSS's system colours are the browser's), less the tint's, which the accent draws
  const roles = colors.filter(([name, , ios]) => /^[a-z]/.test(name) && !ios.startsWith('@tint'));
  const pairs = roles.map(([name, , , , light, dark]) => `--exact-apple-${name}: light-dark(${light}, ${dark}); --exact-${name}: var(--exact-apple-${name});`).join(' ');
  // The backgrounds are UIKit's: WebKit on a Mac resolves all six to one colour, so a card would not stand out
  const own = roles.filter(([name, alias]) => alias && !name.endsWith('background')).map(([name, alias]) => `  @supports (color: ${alias}) { :root { --exact-apple-${name}: ${alias}; } }\n`);
  return `  :root { ${pairs} --exact-apple-roles: "${roles.map(([name]) => name).join(' ')}"; }\n${own.join('')}`;
}

/** The manifest's fixed `userInterfaceStyle` (`light` or `dark`), or null for `automatic` or none. */
export const interfaceStyle = (manifest) => (['light', 'dark'].includes(manifest?.userInterfaceStyle) ? manifest.userInterfaceStyle : null);

/** The page's `color-scheme` before its first paint: the shell's `light dark`, or a fixed `style` (`interfaceStyle`), which
 * then also leads the head as `<meta name="color-scheme">` so the browser's canvas is in it before any style is read. The
 * scheme is the page's, as the device's would be: `setScheme("system")` returns to it, and the runner's
 * `prefers-color-scheme` reads it from the meta (navigation.js `preferences`). */
export function withInterfaceStyle(shell, style) {
  if (!style) return shell;
  const rule = 'html { color-scheme: light dark; }';
  if (!shell.includes(rule)) throw new Error(`the shell has no \`${rule}\` to fix as ${style}`);
  return shell.replace(rule, `html { color-scheme: ${style}; }`).replace(/(<meta name="viewport"[^>]*>\n)/, `$1${colorSchemeMeta(style)}`);
}

/** The head's `<meta name="color-scheme">` for a fixed `style`; nothing for none. */
export const colorSchemeMeta = (style) => (style ? `<meta name="color-scheme" content="${style}">\n` : '');

/** The head's inline script: it marks the page with its primary pointer (`data-exact-input`, which the hover looks
 * read; input-glue.js) and restores the app's stored scheme, both before the document has an element to restyle. */
export const schemeHead = (key, { development = false, wasm = false } = {}) => `${key ? `<meta name="exact-scheme" content="${key}"${development ? ' data-development' : ''}${wasm ? ' data-wasm' : ''}>\n` : ''}<script data-exact-scheme>${readFileSync(new URL('./scheme.js', import.meta.url), 'utf8').trimEnd()}</script>\n`;

/** The page before the app's first frame: a root with nothing in it that no runtime has marked `data-boot-ms`. A view
 * that is only a `head` leaves the root with no element after boot too, a comment on the JS target and nothing on the
 * wasm one, and `:empty` matches both. */
const LAUNCHING = 'html:has(#exact-root:empty:not([data-boot-ms]))';

/** The manifest's launch colour in each scheme it names one for (`schemeColours`, LLP 1163 D2), until the app paints
 * its root (LLP 1034 D2), and the shell's page (`--exact-background`, neutral.css, which is one colour in every engine
 * where each engine's dark `Canvas` is its own) in a scheme it names none for. A Display P3 colour is written as CSS
 * has it. */
export function launchBackground(manifest) {
  const { light, dark } = schemeColours(manifest, 'background_color');
  if (!light && !dark) return '';
  for (const [scheme, text] of Object.entries({ light, dark })) if (text) parseColour(text, `the ${scheme} launch colour`);
  const page = 'var(--exact-background)';
  const color = light === dark ? light : `light-dark(${light ?? page},${dark ?? page})`;
  return `${LAUNCHING}{background-color:${color}}`;
}

/** The manifest's `host.web.launchImage` copied into `outDir` under content-hashed filenames, returning `<link rel="preload">`
 * tags (marked `data-exact-launch` so pre-rendered pages strip them) and pure-CSS `::before` rules that centre the
 * picture at `width` CSS px on top of `launchBackground` until the app's first frame (`LAUNCHING`). */
export function launchSplash(manifest, appDir, outDir, contentFiles = null) {
  const launch = manifest?.host?.web?.launchImage;
  if (!launch || typeof launch !== 'object' || !launch.src) return { preloads: '', css: '' };
  const emit = (src) => {
    const bytes = readFileSync(resolve(appDir, src));
    const file = `launch-${createHash('sha256').update(bytes).digest('hex').slice(0, 16)}.png`;
    if (outDir) writeFileSync(resolve(outDir, file), bytes);
    if (contentFiles) contentFiles[file] = file;
    return file;
  };
  const fixed = interfaceStyle(manifest), width = Number(launch.width);
  const darkSrc = launch.color_scheme_dark?.src;
  const lightFile = fixed === 'dark' && darkSrc ? emit(darkSrc) : emit(launch.src);
  const darkFile = fixed === null && darkSrc ? emit(darkSrc) : null;
  const base = `${LAUNCHING}::before{content:"";position:fixed;inset:0;pointer-events:none;background:url(./${lightFile}) center/${width}px auto no-repeat}`;
  if (!darkFile || darkFile === lightFile) {
    return { preloads: `<link rel="preload" as="image" href="./${lightFile}" data-exact-launch>\n`, css: base };
  }
  const preloads = `<link rel="preload" as="image" href="./${lightFile}" media="(prefers-color-scheme: light)" data-exact-launch>\n`
    + `<link rel="preload" as="image" href="./${darkFile}" media="(prefers-color-scheme: dark)" data-exact-launch>\n`;
  const css = base
    + `@media (prefers-color-scheme:dark){${LAUNCHING}:not([data-exact-scheme="light"])::before{background-image:url(./${darkFile})}}`
    + `${LAUNCHING}[data-exact-scheme="dark"]::before{background-image:url(./${darkFile})}`;
  return { preloads, css };
}
