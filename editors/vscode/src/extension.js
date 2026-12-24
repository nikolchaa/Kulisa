// @ts-check
// Kulisa for VS Code: errors from `kulisa check`, labels in the outline and on F12, and
// `kulisa run` in a terminal.
'use strict';

const vscode = require('vscode');
const fs = require('node:fs');
const path = require('node:path');
const { execFile } = require('node:child_process');
const scan = require('./scan');

/** @type {vscode.DiagnosticCollection} */
let diagnostics;
/** Files with errors, per game folder, so a fixed file is cleared on the next check. */
const reported = new Map();
/** Checks waiting to run, per game folder. */
const pending = new Map();
/** Notices already shown this session. */
const noticed = new Set();

/** @param {string} p */
const isFile = (p) => {
	try {
		return fs.statSync(p).isFile();
	} catch {
		return false;
	}
};

function kulisaPath() {
	return vscode.workspace.getConfiguration('kulisa').get('path', 'kulisa') || 'kulisa';
}

/** @param {string} key @param {string} message */
function noticeOnce(key, message) {
	if (noticed.has(key)) return;
	noticed.add(key);
	vscode.window.showWarningMessage(message, 'Settings').then((pick) => {
		if (pick) vscode.commands.executeCommand('workbench.action.openSettings', 'kulisa.path');
	});
}

/** @param {vscode.Uri} uri */
function rootOf(uri) {
	return uri.scheme === 'file' ? scan.gameRoot(uri.fsPath, isFile) : null;
}

/** The game of the active editor, or the first workspace folder that is a game. */
function currentRoot() {
	const doc = vscode.window.activeTextEditor?.document;
	const root = doc && rootOf(doc.uri);
	if (root) return root;
	for (const f of vscode.workspace.workspaceFolders ?? []) {
		if (isFile(path.join(f.uri.fsPath, 'main.luau'))) return f.uri.fsPath;
	}
	return null;
}

/** Text of a file, from its editor when open (unsaved edits included). @param {string} file */
function textOf(file) {
	const open = vscode.workspace.textDocuments.find((d) => d.uri.scheme === 'file' && d.uri.fsPath === file);
	if (open) return open.getText();
	try {
		return fs.readFileSync(file, 'utf8');
	} catch {
		return '';
	}
}

/** Every `.kulisa` file of the game at `root`. @param {string} root @returns {string[]} */
function storyFiles(root) {
	const out = [];
	const walk = (/** @type {string} */ dir) => {
		let entries;
		try {
			entries = fs.readdirSync(dir, { withFileTypes: true });
		} catch {
			return;
		}
		for (const e of entries) {
			const p = path.join(dir, e.name);
			if (!scan.isGameFile(path.relative(root, p))) continue;
			if (e.isDirectory()) walk(p);
			else if (e.name.endsWith('.kulisa')) out.push(p);
		}
	};
	walk(root);
	return out;
}

/** Runs `kulisa check --json` on a game and shows what it found. @param {string} root */
function check(root) {
	execFile(kulisaPath(), ['check', '--json', root], { cwd: root, windowsHide: true }, (err, stdout, stderr) => {
		if (err && /** @type {NodeJS.ErrnoException} */ (err).code === 'ENOENT') {
			noticeOnce(
				'missing',
				`Kulisa: \`${kulisaPath()}\` was not found. Install Kulisa or set \`kulisa.path\` to the kulisa program.`,
			);
			return;
		}
		const errors = scan.parseReport(stdout);
		if (!errors) {
			if (/unknown command `check`/.test(stderr)) {
				noticeOnce('old', 'Kulisa: this kulisa has no `check` command; update Kulisa to see story errors in the editor.');
			} else {
				noticeOnce('failed', `Kulisa: \`kulisa check\` failed: ${stderr.trim() || err?.message}`);
			}
			return;
		}
		/** @type {Map<string, vscode.Diagnostic[]>} */
		const byFile = new Map();
		for (const e of errors) {
			const file = path.join(root, e.file);
			const line = Math.max(0, e.line - 1);
			const text = textOf(file).split(/\r?\n/)[line] ?? '';
			const [start, end] = scan.errorRange(text, e.col);
			const d = new vscode.Diagnostic(new vscode.Range(line, start, line, end), e.message, vscode.DiagnosticSeverity.Error);
			d.source = 'kulisa';
			byFile.set(file, [...(byFile.get(file) ?? []), d]);
		}
		for (const file of reported.get(root) ?? []) {
			if (!byFile.has(file)) diagnostics.delete(vscode.Uri.file(file));
		}
		for (const [file, list] of byFile) diagnostics.set(vscode.Uri.file(file), list);
		reported.set(root, [...byFile.keys()]);
	});
}

/** Checks a game soon, once for a burst of saves, unless checking on save is off. @param {string | null} root */
function scheduleCheck(root) {
	if (!root || !vscode.workspace.getConfiguration('kulisa').get('checkOnSave', true)) return;
	clearTimeout(pending.get(root));
	pending.set(
		root,
		setTimeout(() => {
			pending.delete(root);
			check(root);
		}, 200),
	);
}

/** @param {vscode.TextDocument} doc */
function isGameDocument(doc) {
	const name = path.basename(doc.fileName);
	return (
		doc.languageId === 'kulisa' ||
		name === 'kulisa.toml' ||
		name.endsWith('.luau') ||
		(name.endsWith('.txt') && path.basename(path.dirname(doc.fileName)) === 'lang')
	);
}

/** The symbols of every story file in the game, with where they are. @param {string} root */
function gameSymbols(root) {
	return storyFiles(root).flatMap((file) => scan.symbols(textOf(file)).map((s) => ({ ...s, file })));
}

const SYMBOL_KINDS = {
	label: vscode.SymbolKind.Function,
	transform: vscode.SymbolKind.Method,
	define: vscode.SymbolKind.Constant,
	default: vscode.SymbolKind.Variable,
};

/** @param {import('./scan').Symbol & { file: string }} s */
function location(s) {
	return new vscode.Location(vscode.Uri.file(s.file), new vscode.Position(s.line, s.col));
}

/** Runs the game with live reload in a terminal. */
function run() {
	const root = currentRoot();
	if (!root) {
		vscode.window.showErrorMessage('Kulisa: open a file of a Kulisa game (a folder with main.luau) to run it.');
		return;
	}
	vscode.workspace.saveAll(false).then(() => {
		const terminal = vscode.window.createTerminal({
			name: `Kulisa: ${path.basename(root)}`,
			shellPath: kulisaPath(),
			shellArgs: ['run', root],
			cwd: root,
		});
		terminal.show(true);
	});
}

/** @param {vscode.ExtensionContext} context */
function activate(context) {
	diagnostics = vscode.languages.createDiagnosticCollection('kulisa');
	const selector = { language: 'kulisa' };
	context.subscriptions.push(
		diagnostics,
		vscode.commands.registerCommand('kulisa.run', run),
		vscode.commands.registerCommand('kulisa.check', () => {
			const root = currentRoot();
			if (root) check(root);
			else vscode.window.showErrorMessage('Kulisa: open a file of a Kulisa game to check it.');
		}),
		vscode.workspace.onDidSaveTextDocument((doc) => {
			if (isGameDocument(doc)) scheduleCheck(rootOf(doc.uri));
		}),
		vscode.workspace.onDidOpenTextDocument((doc) => {
			const root = doc.languageId === 'kulisa' ? rootOf(doc.uri) : null;
			if (root && !reported.has(root)) scheduleCheck(root);
		}),
		vscode.languages.registerDocumentSymbolProvider(selector, {
			provideDocumentSymbols(doc) {
				return scan.symbols(doc.getText()).map((s) => {
					const end = doc.lineAt(s.endLine).range.end;
					const range = new vscode.Range(s.line, 0, end.line, end.character);
					const at = new vscode.Range(s.line, s.col, s.line, s.col + s.name.length);
					return new vscode.DocumentSymbol(s.name, s.kind, SYMBOL_KINDS[s.kind], range, at);
				});
			},
		}),
		vscode.languages.registerDefinitionProvider(selector, {
			provideDefinition(doc, pos) {
				const ref = scan.reference(doc.lineAt(pos.line).text, pos.character);
				const root = rootOf(doc.uri);
				if (!ref || !root) return [];
				return gameSymbols(root)
					.filter((s) => s.name === ref.name && ref.kinds.includes(s.kind))
					.map(location);
			},
		}),
		vscode.languages.registerWorkspaceSymbolProvider({
			provideWorkspaceSymbols(query) {
				const roots = new Set(
					vscode.workspace.textDocuments.filter((d) => d.languageId === 'kulisa').map((d) => rootOf(d.uri)),
				);
				const q = query.toLowerCase();
				return [...roots]
					.filter((r) => r !== null)
					.flatMap((root) => gameSymbols(/** @type {string} */ (root)))
					.filter((s) => s.name.toLowerCase().includes(q))
					.map((s) => new vscode.SymbolInformation(s.name, SYMBOL_KINDS[s.kind], s.kind, location(s)));
			},
		}),
	);
	for (const doc of vscode.workspace.textDocuments) {
		if (doc.languageId === 'kulisa') scheduleCheck(rootOf(doc.uri));
	}
}

function deactivate() {}

module.exports = { activate, deactivate };
