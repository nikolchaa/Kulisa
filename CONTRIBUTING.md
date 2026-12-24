# Contributing to Kulisa

Thank you for helping. You don't need to write code for it, and you don't need to ask first for small things.

- **Something is broken?** Open a [bug report](https://github.com/nikolchaa/Kulisa/issues/new/choose).
- **A page is unclear, wrong or missing?** Tell us with the documentation form, or press "Edit page" at the
  bottom of any page on the [website](https://nikolchaa.github.io/Kulisa/).
- **You miss a feature?** Describe what you want to make. That helps more than a finished solution.
- **You want to change code?** Small fixes can go straight into a pull request. For anything larger, open an
  issue first, so that nobody writes something that does not fit.

You can write in simple English. Nobody here minds mistakes.

## Build the engine

You need [Rust](https://rustup.rs), version 1.89 or newer. On Windows, rustup also asks for the Visual Studio C++
build tools. On Linux, install these as well (the names are for Ubuntu and Debian):

```sh
sudo apt install build-essential libasound2-dev libudev-dev nasm ffmpeg mesa-vulkan-drivers
```

Then get the source and start one of the templates:

```sh
git clone https://github.com/nikolchaa/Kulisa
cd Kulisa
cargo run -p kulisa-player -- templates/classic-vn
```

The first build takes a few minutes. The `kulisa` command runs the same way:

```sh
cargo run -p kulisa-cli -- check templates/classic-vn
```

For the web, Android and iOS you need a few more tools. The
[installation page](https://nikolchaa.github.io/Kulisa/start/install/#from-source) lists them.

## Find your way

| Folder | What is in it |
|---|---|
| `crates/` | The engine, in parts. [docs/DESIGN.md](docs/DESIGN.md) says what each part does and which may use which. |
| `templates/`, `demos/` | Games. They use only the public API. |
| `site/` | The website, with all the documentation for people who make games. |
| `editors/vscode/` | The extension for VS Code. |
| `docs/` | The design, with a log of decisions and their reasons, and notes on Ren'Py. |
| `xtask/` | Helpers for building and releasing: `cargo xtask`. |

## Run the tests

Many tests draw with the graphics card. Without one they are skipped, so tell them that they must run:

```powershell
# Windows (PowerShell)
$env:KULISA_REQUIRE_GPU = "1"
cargo test --workspace
```

```sh
# macOS, Linux
KULISA_REQUIRE_GPU=1 cargo test --workspace
```

A computer without a graphics card can use a software driver: Windows brings one, and on Linux it is
`mesa-vulkan-drivers`. If the tests crash on Linux, run them one at a time:

```sh
cargo test --workspace -- --test-threads=1
```

- Fixing a bug? Add a test that fails without your fix.
- `KULISA_SHOTS=some/folder` makes the tests of the templates and demos save pictures of what they draw. Look at
  them after changing how something looks.
- Tests run at the same time. A test that writes files needs a folder of its own.

## Format and check

Both must finish without a complaint:

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
```

Did you add or update a dependency? Then the list of licenses changes too:

```sh
cargo install cargo-about --version 0.9.3 --locked --features cli
cargo xtask licenses
```

## Rules for changes

- **The engine has no look.** It never draws a text box or a menu; games do. When a template needs something the
  API does not have, add it to the engine in a way that every game can use.
- **Documentation is part of the change.** What people can use in a story or in Luau is explained in
  `site/src/content/docs/`. The examples on the API pages are played by a test, `crates/kulisa-lua/tests/site.rs`.
- **Add a line to [CHANGELOG.md](CHANGELOG.md)** when people who make games will notice the change.
- **Write down decisions.** When there were several ways and you chose one, add a line with the reason to the
  decision log at the end of [docs/DESIGN.md](docs/DESIGN.md).
- **Pictures, sounds and fonts** must be your own, or have a license that lets everybody use them in a game they
  sell. Say in the pull request where they come from.

## Commits

Every commit has one topic, builds, and passes the tests. The first line follows
[Conventional Commits](https://www.conventionalcommits.org): a type, the part it changes, and what it does, in a
few words.

```text
fix(story): give each menu in a label its own chosen marks
feat(cli): add kulisa check to report story errors
docs: describe the launcher
```

| Type | For |
|---|---|
| `feat` | Something new |
| `fix` | A bug that is gone |
| `perf` | The same, but faster |
| `docs` | Documentation |
| `test`, `build`, `ci`, `chore` | Tests, building, the checks on GitHub, everything else |

The part is the name of a crate without `kulisa-` (`story`, `render`, `cli`), of a template or a demo, or `web` or
`android`. Leave it out when a change touches everything. If the reason is not obvious, explain it below the first
line.

## Pull requests

1. Fork the repository, and make a branch from `main` with a name that says what it is about, like
   `feature/typing-sounds`.
2. Open a pull request against `main`. Say what changes for people who use Kulisa, and how you tested it. A
   picture helps when the change can be seen.
3. GitHub then builds and tests it for Windows, Linux, macOS, the web, Android and iOS. All of that must be green.
   Changes to `docs/` and to Markdown files alone skip it.
4. `main` has no merge commits. If it moved on in the meantime, put your commits on top of it again:

   ```sh
   git remote add kulisa https://github.com/nikolchaa/Kulisa   # only the first time
   git fetch kulisa
   git rebase kulisa/main
   git push --force-with-lease
   ```

### The website

```sh
cd site
npm ci
npm run dev
```

This needs [Node.js](https://nodejs.org) 22.12 or newer, and shows the website at `http://localhost:4321/Kulisa/`.
Before you open the pull request, run `npm run build` and `npm run links`. The second one finds links that lead
nowhere.

### The VS Code extension

```sh
cd editors/vscode
npm ci
npm test
```

## License

Kulisa is under the [MIT license](LICENSE), and so is what you contribute.
