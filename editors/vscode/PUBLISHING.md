# Developing and publishing the extension

## Run it from source

```powershell
cd editors/vscode
npm ci
code --extensionDevelopmentPath="$PWD" ..\..\templates\classic-vn
```

Or open `editors/vscode` in VS Code and press F5. To use a `kulisa` built from this repository,
build it (`cargo build -p kulisa-cli`) and set `kulisa.path` to `target\debug\kulisa.exe`.

## Tests

```powershell
npm test
```

`test/scan.test.js` covers the code that reads story files (Node's own test runner), and
`test/grammar/*.kulisa` are grammar tests for vscode-tmgrammar-test: each `^` under a line names
the scopes those characters must have. The grammar is shared with the website
(`site/astro.config.mjs` imports it).

## Publishing to the Marketplace

Done by hand, by the owner of the publisher account.

1. **Publisher.** Sign in at <https://marketplace.visualstudio.com/manage> with a Microsoft
   account and create a publisher. Its ID (for example `kulisa`) must match `publisher` in
   `package.json`; change that field if the ID you get is different. The extension's ID will be
   `<publisher>.kulisa`.
2. **Token.** Publishing uses a personal access token from Azure DevOps: at
   <https://dev.azure.com> create an organization if you have none, then User settings →
   Personal access tokens → New token, with Organization **All accessible organizations** and
   scope **Marketplace → Manage**. Keep it somewhere safe; it is shown once.
3. **Check the package.** From `editors/vscode`:

   ```powershell
   npm ci
   npm test
   npx @vscode/vsce package
   ```

   This writes `kulisa-<version>.vsix`. Try it with
   `code --install-extension kulisa-<version>.vsix` and look at the file list `vsce` prints:
   only `package.json`, `README.md`, `CHANGELOG.md`, `LICENSE`, `icon.png`, `src/`,
   `syntaxes/`, `snippets/` and the language configurations should be there.
4. **Publish.**

   ```powershell
   npx @vscode/vsce login <publisher>
   npx @vscode/vsce publish
   ```

   `login` asks for the token. Alternatively upload the `.vsix` on the publisher's page
   (New extension → Visual Studio Code). The listing appears after a few minutes of checks.
5. **Updates.** Bump `version` in `package.json`, add a `CHANGELOG.md` entry, then
   `npx @vscode/vsce publish` again (or `npx @vscode/vsce publish minor` to bump and publish
   in one step).

Optional: Open VSX (used by VSCodium and other editors) takes the same `.vsix`:
`npx ovsx publish kulisa-<version>.vsix -p <token>` with a token from <https://open-vsx.org>.

The Marketplace page shows `README.md`; links in it must be absolute URLs, and SVG images are
not allowed there (the icon is a PNG for that reason).
