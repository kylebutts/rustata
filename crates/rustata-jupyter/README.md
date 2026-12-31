# Rustata for Jupyter and Quarto

Run Stata code in a notebook with a native Rust kernel. The kernel runs locally and does not require a Stata installation.

## Install

With Rust and Jupyter on your PATH, run these commands from the repository root.

```sh
cargo install --locked --path crates/rustata-jupyter
rustata-jupyter install
jupyter kernelspec list
```

The second command registers the absolute path to the executable for your user account. Run it again if you move the executable. Select **Rustata** in JupyterLab or VS Code.

If the default kernels directory is read-only, use `rustata-jupyter install --prefix "$(python3 -m site --user-base)"` with the Python installation that runs your notebooks. This places the registration under that Python user's `share/jupyter/kernels` directory. Check `quarto check jupyter` to see which Python Quarto uses.

## Try Quarto

Use `jupyter: rustata` in the YAML header and `{stata}` code blocks in your Quarto document.

````markdown
---
jupyter: rustata
---

```{stata}
display 2 + 2
```
````

## Session behavior

- Cells share the dataset, local macros and stored estimates until you restart the kernel. Put each complete loop, program or Mata block in one cell.
- Commands and regression tables stream as plain text. Graphs appear inline as SVG at the end of each cell.
- Tab completion uses variables and local and global macros in the current session.
- An uncaptured error stops that cell. Interrupt requests cancel the active command. Earlier changes to the dataset can remain in effect.
- The kernel confines file access to the directory it starts in and its descendants. Keep input files under that directory. Shell commands and network package downloads are disabled.

## Development

This crate has its own lockfile. Run these checks from the repository root. The last one exercises the installed executable and needs Python with `jupyter_client`.

```sh
cargo test --locked --manifest-path crates/rustata-jupyter/Cargo.toml
cargo clippy --locked --manifest-path crates/rustata-jupyter/Cargo.toml --all-targets -- -D warnings
python3 crates/rustata-jupyter/tests/smoke.py
```

To remove the kernel registration, run `jupyter kernelspec remove rustata`. To remove the executable installed by Cargo, run `cargo uninstall rustata-jupyter`.
