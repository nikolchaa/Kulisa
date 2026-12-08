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

The publisher is `nikolchaa` (`publisher` in `package.json`), so the extension's ID is
`nikolchaa.kulisa`. Publishing uses trusted publishing: the workflow
`.github/workflows/vscode-extension.yml` proves to the Marketplace which repository and
workflow it is, and no token is stored anywhere.

**Once, on the Marketplace:** at <https://marketplace.visualstudio.com/manage>, publisher
`nikolchaa`, tab **Trusted Publishing** → **Create**:

| Field | Value |
|---|---|
| Policy name | `Release workflow` (any name) |
| Provider | GitHub Actions |
| Repository owner | `nikolchaa` |
| Repository | `Kulisa` |
| Workflow | `vscode-extension.yml` |
| Environment | `vscode-marketplace` |

**Once, on GitHub (recommended):** Settings → Environments → `vscode-marketplace` (the first
publish run creates it if you skip this) → **Required reviewers**: yourself. Each publish then
waits for your approval. The policy trusts the workflow file, not a branch or tag, so the
environment is what keeps other refs from publishing.

**Each release:**

1. Bump `version` in `package.json` and add a `CHANGELOG.md` entry; merge to `main`.
2. Check the package locally, if you like: `npm ci`, `npm test`, `npx vsce package`, then
   `code --install-extension kulisa-<version>.vsix`. The file list `vsce` prints should hold only
   `package.json`, `README.md`, `CHANGELOG.md`, `LICENSE`, `icon.png`, `src/`, `syntaxes/`,
   `snippets/` and the language configurations.
3. Tag and push: `git tag kulisa-vscode-<version>` then `git push origin kulisa-vscode-<version>`.
   The tag must match `version`. Tags starting with `v` are engine releases (`release.yml`),
   which is why the extension's tags do not.
4. The workflow tests, packages and (after your approval) publishes with
   `vsce publish --oidc`. The listing appears after a few minutes of checks. The `.vsix` is also
   kept as the run's artifact `kulisa-vscode`.

"Run workflow" on the Actions tab only tests and packages. Without the workflow, the `.vsix` can
also be uploaded by hand on the publisher's page (New extension → Visual Studio Code).

Open VSX (VSCodium and other editors) has trusted publishing too (`ovsx publish
--trusted-publishing`), but its first version must be published with a token from
<https://open-vsx.org> and the namespace must be verified first; it is not set up here.

The Marketplace page shows `README.md`; links in it must be absolute URLs, and SVG images are
not allowed there (the icon is a PNG for that reason).
