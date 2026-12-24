// @ts-check
// Reading .kulisa files without VS Code: symbols, the name under the cursor, the game folder,
// and turning `kulisa check --json` output into ranges. Tested with `node --test`.
'use strict';

const path = require('node:path');

const NAME = '[\\p{L}_][\\p{L}\\p{N}_]*';
const LABEL_NAME = '[\\p{L}_][\\p{L}\\p{N}_.]*';

const TOP = [
	{ kind: 'label', re: new RegExp(`^label\\s+(${LABEL_NAME})\\s*:`, 'u') },
	{ kind: 'define', re: new RegExp(`^define\\s+(${NAME})\\s*=`, 'u') },
	{ kind: 'default', re: new RegExp(`^default\\s+(${NAME})\\s*=`, 'u') },
	{ kind: 'transform', re: new RegExp(`^transform\\s+(${NAME})\\s*:`, 'u') },
];

/**
 * @typedef {{ kind: 'label' | 'define' | 'default' | 'transform', name: string,
 *   line: number, col: number, endLine: number }} Symbol
 * Lines and columns are 0-based; `col` is a UTF-16 offset, as VS Code counts.
 */

/**
 * Top-level labels, defines, defaults and transforms. A label or transform reaches to the last
 * non-blank line before the next top-level line.
 * @param {string} text
 * @returns {Symbol[]}
 */
function symbols(text) {
	const lines = text.split(/\r?\n/);
	/** @type {Symbol[]} */
	const out = [];
	let lastCode = -1;
	/** @type {Symbol | null} */
	let open = null;
	lines.forEach((raw, i) => {
		const line = i === 0 ? raw.replace(/^﻿/, '') : raw;
		if (!line.trim() || line.trimStart().startsWith('#')) return;
		if (/^\S/.test(line)) {
			if (open) open.endLine = Math.max(open.line, lastCode);
			open = null;
			for (const { kind, re } of TOP) {
				const m = re.exec(line);
				if (m) {
					const sym = /** @type {Symbol} */ ({ kind, name: m[1], line: i, col: line.indexOf(m[1], kind.length), endLine: i });
					out.push(sym);
					if (kind === 'label' || kind === 'transform') open = sym;
					break;
				}
			}
		}
		lastCode = i;
	});
	if (open) /** @type {Symbol} */ (open).endLine = Math.max(/** @type {Symbol} */ (open).line, lastCode);
	return out;
}

/**
 * The name at `col` (UTF-16) in `line`, and which kinds of symbol it can refer to.
 * @param {string} line
 * @param {number} col
 * @returns {{ name: string, kinds: Symbol['kind'][] } | null}
 */
function reference(line, col) {
	const word = new RegExp(LABEL_NAME, 'gu');
	let m;
	while ((m = word.exec(line))) {
		if (m.index <= col && col <= m.index + m[0].length) break;
	}
	if (!m) return null;
	const name = m[0].replace(/\.+$/, '');
	const before = line.slice(0, m.index);
	if (/^\s*#/.test(line)) return null;
	if (/^\s*(jump|call)\s+$/.test(before) || /^label\s+$/.test(before)) return { name, kinds: ['label'] };
	// `show mila at hop` and a step like `at sofa over 1` can name a place as well, which is not in
	// the story.
	if (/^\s*animate\s+\S+\s+$/.test(before) || /^[^"']*[\s,]at\s+$/.test(before) || /^transform\s+$/.test(before)) {
		return { name, kinds: ['transform'] };
	}
	if (name.includes('.')) return { name: name.split('.')[0], kinds: ['define', 'default'] };
	return { name, kinds: ['define', 'default', 'label', 'transform'] };
}

/**
 * The game folder holding `file`: the nearest folder up with a `main.luau`, as `kulisa` decides.
 * @param {string} file
 * @param {(p: string) => boolean} isFile
 * @returns {string | null}
 */
function gameRoot(file, isFile) {
	let dir = path.dirname(file);
	for (;;) {
		if (isFile(path.join(dir, 'main.luau'))) return dir;
		const up = path.dirname(dir);
		if (up === dir) return null;
		dir = up;
	}
}

/**
 * Whether a game-relative path is one `kulisa check` reads (as the engine skips build output,
 * hidden folders and backup files).
 * @param {string} rel
 */
function isGameFile(rel) {
	const parts = rel.split(/[\\/]/).filter(Boolean);
	if (parts[0] === 'dist') return false;
	return !parts.some((p) => p.startsWith('.') || p.endsWith('~') || p.endsWith('.swp') || p.endsWith('.tmp'));
}

/**
 * UTF-16 offset of the 1-based character column `col` in `line`.
 * @param {string} line
 * @param {number} col
 */
function utf16(line, col) {
	let chars = 0;
	let i = 0;
	while (i < line.length && chars < col - 1) {
		const c = line.codePointAt(i) ?? 0;
		i += c > 0xffff ? 2 : 1;
		chars++;
	}
	return i;
}

/**
 * The range to underline for an error at 1-based `col` (characters) on `line`: the word or
 * quoted text starting there, or the rest of the line.
 * @param {string} line
 * @param {number} col
 * @returns {[number, number]} UTF-16 start and end
 */
function errorRange(line, col) {
	const start = Math.min(utf16(line, col), line.length);
	const rest = line.slice(start);
	const m = /^"(?:[^"\\]|\\.)*"?|^[\p{L}\p{N}_.]+|^\S/u.exec(rest);
	if (m) return [start, start + m[0].length];
	const first = line.search(/\S/);
	return first < 0 || first >= start ? [start, start] : [first, line.length];
}

/**
 * Parses `kulisa check --json` output.
 * @param {string} stdout
 * @returns {{ file: string, line: number, col: number, message: string }[] | null} null when
 *   the output is not a report (an older `kulisa`, or a crash)
 */
function parseReport(stdout) {
	const line = stdout.split(/\r?\n/).find((l) => l.startsWith('{'));
	if (!line) return null;
	try {
		const report = JSON.parse(line);
		return Array.isArray(report.errors) ? report.errors : null;
	} catch {
		return null;
	}
}

module.exports = { symbols, reference, gameRoot, isGameFile, utf16, errorRange, parseReport };
