'use strict';

const test = require('node:test');
const assert = require('node:assert/strict');
const path = require('node:path');
const scan = require('../src/scan');

const STORY = `﻿define mila = Character("Mila")
default trust = 0

# A comment at the top level.
label start:
    mila "Hi."

    lua:
        local x = 1
label chapter1.cafe:
    jump start

transform bob:
    y -20 over 0.5
    repeat

`;

test('symbols: top-level names with the extent of their blocks', () => {
	const found = scan.symbols(STORY).map((s) => [s.kind, s.name, s.line, s.col, s.endLine]);
	assert.deepEqual(found, [
		['define', 'mila', 0, 7, 0],
		['default', 'trust', 1, 8, 1],
		['label', 'start', 4, 6, 8],
		['label', 'chapter1.cafe', 9, 6, 10],
		['transform', 'bob', 12, 10, 14],
	]);
});

test('symbols: indented and commented lines are not top level', () => {
	assert.deepEqual(scan.symbols('    label inner:\n# label nope:\nlabel  spaced :\n'), [
		{ kind: 'label', name: 'spaced', line: 2, col: 7, endLine: 2 },
	]);
});

test('reference: what the name under the cursor can refer to', () => {
	assert.deepEqual(scan.reference('    jump chapter1.cafe', 12), { name: 'chapter1.cafe', kinds: ['label'] });
	assert.deepEqual(scan.reference('    call start', 9), { name: 'start', kinds: ['label'] });
	assert.deepEqual(scan.reference('    animate mila bob', 18), { name: 'bob', kinds: ['transform'] });
	assert.deepEqual(scan.reference('    show mila happy at hop with dissolve:', 24), { name: 'hop', kinds: ['transform'] });
	assert.deepEqual(scan.reference('    scene bg valley at left', 24), { name: 'left', kinds: ['transform'] });
	assert.deepEqual(scan.reference('        opacity 1, at sofa over 1', 24), { name: 'sofa', kinds: ['transform'] });
	assert.deepEqual(scan.reference('    mila "Hi."', 5), { name: 'mila', kinds: ['define', 'default', 'label', 'transform'] });
	assert.deepEqual(scan.reference('    $ trust.level += 1', 8), { name: 'trust', kinds: ['define', 'default'] });
	assert.equal(scan.reference('# jump start', 8), null);
	assert.equal(scan.reference('    "  "', 5), null);
});

test('gameRoot: the nearest folder with main.luau', () => {
	const game = path.join(path.sep, 'games', 'cats');
	const isFile = (/** @type {string} */ p) => p === path.join(game, 'main.luau');
	assert.equal(scan.gameRoot(path.join(game, 'story', 'deep', 'a.kulisa'), isFile), game);
	assert.equal(scan.gameRoot(path.join(path.sep, 'elsewhere', 'a.kulisa'), isFile), null);
});

test('isGameFile: skips what the engine skips', () => {
	assert.ok(scan.isGameFile('story/a.kulisa'));
	assert.ok(!scan.isGameFile('dist/web/a.kulisa'));
	assert.ok(!scan.isGameFile('story/.old/a.kulisa'));
	assert.ok(!scan.isGameFile('story/a.kulisa~'));
});

test('errorRange: character columns to UTF-16 ranges', () => {
	assert.deepEqual(scan.errorRange('    jump cafe_tak', 10), [9, 17]);
	assert.deepEqual(scan.errorRange('    mila Hello', 10), [9, 14]);
	assert.deepEqual(scan.errorRange('    "oops', 5), [4, 9]);
	// 😀 is one character but two UTF-16 units.
	assert.deepEqual(scan.errorRange('😀 x', 3), [3, 4]);
	assert.equal(scan.utf16('😀😀ab', 3), 4);
	// Past the end of the line: the line's text.
	assert.deepEqual(scan.errorRange('label a', 8), [0, 7]);
	assert.deepEqual(scan.errorRange('', 1), [0, 0]);
});

test('parseReport: the check --json contract', () => {
	const out = '{"stories":1,"languages":0,"errors":[{"file":"story/a.kulisa","line":2,"col":10,"message":"x"}]}\n';
	assert.deepEqual(scan.parseReport(out), [{ file: 'story/a.kulisa', line: 2, col: 10, message: 'x' }]);
	assert.deepEqual(scan.parseReport('{"stories":0,"languages":0,"errors":[]}'), []);
	assert.equal(scan.parseReport(''), null);
	assert.equal(scan.parseReport('kulisa: make and build Kulisa games'), null);
});
