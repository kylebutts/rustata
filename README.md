# Rustata

Rustata runs Stata do-files without Stata. It's a free, open-source engine written in Rust, with a browser version, a desktop app and a command-line program.

It isn't finished. Coverage varies by command and by option, and some do-files stop partway through. The [roadmap](https://rustata.org/roadmap) shows how many real replication workflows run today and what still fails, and the [benchmarks](https://rustata.org/benchmarks) show how results and run times compare with Stata. Compare Rustata's results with Stata's before you rely on them.

## Try it

- **In the browser:** sign in at [rustata.org/play](https://rustata.org/play). The engine runs inside your browser tab, and files you open stay on your computer.
- **On your computer:** get the desktop app for macOS, Windows or Linux from [rustata.org/downloads](https://rustata.org/downloads). It includes the command-line program, which you can also download on its own for a server.
- **In Jupyter or Quarto:** [install the Rustata kernel](crates/rustata-jupyter/README.md) to run Stata code in notebooks and Quarto documents.
- **From source:** see [Build from source](#build-from-source).

**Used to Stata?** [Coming from Stata](docs/coming-from-stata.md) is one page on what carries over, what's different and what to type instead.

To run a do-file from the command line:

```bash
rustata run analysis.do
```

The Windows installer and the Ubuntu and Debian package set up the `rustata` command. On a Mac, and with the AppImage, open the app and choose **Install Command Line Tool…** from its menu. The command-line download keeps the program in its `bin` folder. If you built it from source, it's called `rustata-cli` instead.

The other commands you're likely to use:

| Command | What it does |
|---|---|
| `eval` | Run one Stata command or a short snippet |
| `validate` | Check a do-file's syntax without running it |
| `inspect` | Scan a project folder for do-files, data and likely problems |
| `serve` | Open the workbench in your browser, on this computer or a remote server (not in the desktop app's copy) |

Run `rustata <command> --help` for the options.

## What it covers

- **Data:** `.dta`, CSV and Excel files, `merge`, `append`, `reshape`, `collapse`, `egen`, labels, missing values and time-series operators
- **Estimation:** linear, fixed-effects, IV, GLM, panel, survival, survey, multilevel and structural equation models, with `predict`, `margins`, `test` and other postestimation commands
- **Programming:** macros, loops, `program`, `syntax`, `tempfile`, `preserve`, community `.ado` files and Mata
- **Tables and graphs:** `esttab`, `outreg2`, `etable`, `putexcel`, `putdocx`, `twoway`, `histogram`, `coefplot` and `binscatter`
- **Community packages:** `reghdfe`, `ivreg2`, `ivreghdfe`, `ppmlhdfe`, `gtools`, `rdrobust` and others in the [package catalog](https://rustata.org/packages)

Being listed here doesn't mean every option works. Unsupported commands and options should stop with an error. If you get a number that differs from Stata's, please [report it](CONTRIBUTING.md#report-a-gap).

## How results are checked

We run the same do-file in Rustata and in StataNow/SE 19.5, then compare the data, stored results and files each one produces. The Stata results are saved in this repository as reference snapshots, so you can run the comparison without a Stata license.

Rustata is a clean-room implementation. Stata's behavior is established by running it, never by reading StataCorp's source. The [contributor guide](CONTRIBUTING.md#the-clean-room-rule) explains what that rules out, and the test harness and pre-push check both enforce parts of it.

Rustata is an independent project. It isn't affiliated with or endorsed by StataCorp. Stata is a registered trademark of StataCorp LLC.

## Usage reports

The desktop app sends usage reports: which Rustata commands ran, whether they worked, how long they took, the rough size of the dataset, errors of the app itself, and the app's version and system, under a random number. They never hold your data, do-files, file names or variable names. To turn them off, open Settings in the app or set `RUSTATA_TELEMETRY=0`. The command-line program sends nothing, and neither does a copy you build yourself.

## Contribute

The best contribution is a short do-file that works in Stata and fails in Rustata. You don't need to know Rust. [Open an issue](https://github.com/AIEconomist/rustata/issues/new) with it. [Report a gap](CONTRIBUTING.md#report-a-gap) says what to include.

We don't take pull requests from outside the project. Fixes are written here and checked against Stata before they go in. [CONTRIBUTING.md](CONTRIBUTING.md#fix-a-gap) shows how that works, also if you want to change your own copy.

Please report security problems [by email](SECURITY.md).

## Build from source

You need Rust, installed with [rustup](https://rustup.rs). The right version is picked up from `rust-toolchain.toml`.

```bash
cargo build --release --locked -p rustata-cli
target/release/rustata-cli run analysis.do
```

To run the engine's checks, without Stata (they also need Python 3):

```bash
git config core.hooksPath .githooks
.githooks/pre-push
```

### Browser workbench

The workbench needs Node to build. `rustata-cli serve` prints an access token and listens only on your own computer unless you tell it otherwise.

```bash
cd ui && npm ci && npm run build && cd ..
cargo run --release --locked -p rustata-cli -- serve --assets-dir ui/dist --workspace-root .
```

An installed copy finds the workbench files next to the program, in `../share/rustata/ui/`, so it doesn't need `--assets-dir`.

### Desktop app

The desktop app is a separate Cargo project, so building the command-line program never requires Node or a system web view. Build `ui/` first, as above.

On Linux, install the development packages for `webkit2gtk-4.1`, `gtk+-3.0` and `librsvg-2.0`, then run:

```bash
cargo check --locked --manifest-path crates/rustata-app/Cargo.toml
cargo test --locked --manifest-path crates/rustata-app/Cargo.toml
```

The macOS and Windows installers are built on those systems by the [release workflow](.github/workflows/workbench-release.yml).

## Repository layout

| Path | Contents |
|---|---|
| [crates/rustata-kernel](crates/rustata-kernel) | The engine: datasets, commands, estimators, graphs |
| [crates/rustata-mata](crates/rustata-mata) | Mata |
| [crates/rustata-cli](crates/rustata-cli) | The command-line program and the `serve` workbench server |
| [crates/rustata-protocol](crates/rustata-protocol) | Messages between the engine and the workbench |
| [crates/rustata-stata-test](crates/rustata-stata-test) | The tests that compare Rustata with Stata |
| [crates/rustata-app](crates/rustata-app) | The desktop app, built separately |
| [crates/rustata-wasm](crates/rustata-wasm) | The browser engine, built separately |
| [ui](ui) | The workbench interface, shared by the browser and desktop versions |
| [tests/differential/golden](tests/differential/golden) | Saved Stata results used by the offline tests |
| [docs/adr](docs/adr) | Design decisions and the reasons for them |

[GLOSSARY.md](GLOSSARY.md) defines the project's terms. Maintainers' release and benchmark checks are in [docs/agents/validation-tiers.md](docs/agents/validation-tiers.md).

## License

[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your choice. The code of others that Rustata builds on keeps its own terms, which every download carries in its `licenses` folder.
