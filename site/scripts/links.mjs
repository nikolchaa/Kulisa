// Finds links that lead nowhere: in the built site (dist/), pages, files and #headings; in the
// repository's Markdown files, other files and pages of the site.
//
// Usage: npm run build && npm run links
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs';
import { dirname, join, posix, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const site = join(dirname(fileURLToPath(import.meta.url)), '..');
const engine = join(site, '..');
const dist = join(site, 'dist');
const base = process.env.KULISA_SITE_BASE ?? '/Kulisa';
const home = 'https://nikolchaa.github.io/Kulisa/';
const source = 'https://github.com/nikolchaa/Kulisa/';
const problems = [];
let checked = 0;

const all = (text, pattern) => [...text.matchAll(pattern)].map((m) => m[1].replaceAll('&amp;', '&'));
const isFile = (path) => existsSync(path) && statSync(path).isFile();

const pages = new Map(); // address in the site -> { ids, links }
for (const file of readdirSync(dist, { recursive: true })) {
	const path = file.split(sep).join('/');
	// The games in play/<name>/ are not pages of the site.
	if (!path.endsWith('.html') || /^play\/[^/]+\//.test(path)) continue;
	const html = readFileSync(join(dist, file), 'utf8');
	pages.set(path.replace(/index\.html$/, ''), {
		ids: new Set(all(html, /\sid="([^"]*)"/g)),
		links: new Set(all(html, /\s(?:href|src)="([^"]*)"/g)),
	});
}

/** Checks an address inside the site; `path` starts at the site's root. */
function inSite(where, link, path, hash) {
	// `npm run play` builds the games, which takes long: without them, their links are not checked.
	if (/^play\/[^/]+\//.test(path) && !existsSync(join(dist, 'play', 'player'))) return;
	const page = pages.get(path);
	if (!page && !isFile(join(dist, path)) && !isFile(join(dist, path, 'index.html'))) {
		problems.push(`${where}: no page ${link}`);
	} else if (hash && page && !page.ids.has(decodeURIComponent(hash))) {
		problems.push(`${where}: no heading ${link}`);
	}
}

/** Checks a link to a file of this repository on GitHub. */
function inRepository(where, link) {
	const path = link.slice(source.length).match(/^(?:blob|tree|edit)\/main\/([^#?]*)/)?.[1];
	if (path !== undefined && !existsSync(join(engine, decodeURIComponent(path)))) {
		problems.push(`${where}: no file ${link}`);
	}
}

for (const [address, page] of pages) {
	for (const link of page.links) {
		if (/^(mailto|data|javascript):/.test(link)) continue;
		checked++;
		const url = new URL(link, `https://site${base}/${address}`);
		if (link.startsWith(source)) inRepository(address, link);
		else if (url.host !== 'site') continue;
		else if (!url.pathname.startsWith(`${base}/`)) problems.push(`${address}: outside the site ${link}`);
		else inSite(address || 'home page', link, decodeURIComponent(url.pathname.slice(base.length + 1)), url.hash.slice(1));
	}
}

const markdown = execFileSync('git', ['ls-files', '-co', '--exclude-standard', '*.md'], { cwd: engine, encoding: 'utf8' });
for (const file of markdown.split('\n').filter(Boolean)) {
	const text = readFileSync(join(engine, file), 'utf8').replace(/^```.*?^```/gms, '');
	const links = [...all(text, /\]\(<?([^)>\s]+)>?\)/g), ...all(text, /\s(?:href|src|srcset)="([^"]*)"/g), ...all(text, /<(https:[^>\s]+)>/g)];
	for (const link of links) {
		checked++;
		const [path, hash] = link.split('#');
		if (link.startsWith(home)) inSite(file, link, path.slice(home.length), hash);
		else if (link.startsWith(source)) inRepository(file, link);
		else if (!/^[a-z]+:/.test(link) && path && !existsSync(join(engine, posix.dirname(file), decodeURIComponent(path)))) {
			problems.push(`${file}: no file ${link}`);
		}
	}
}

for (const p of problems) console.log(p);
console.log(`${checked} links in ${pages.size} pages and the Markdown files, ${problems.length} broken`);
process.exit(problems.length ? 1 : 0);
