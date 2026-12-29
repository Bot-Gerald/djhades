# Contributing

Thank you for looking at DJ HADES. One person maintains it, so a small, clear contribution has the best chance.
You can write in English or German.

**You do not have to give anything back.** To change DJ HADES for yourself, read [docs/MAKE-IT-YOURS.md](docs/MAKE-IT-YOURS.md) and do what you like. This page
is for changes you want to have in the official version. The map of the source is in [docs/INSIDE.md](docs/INSIDE.md).

## Before you start

- **Bugs:** open a bug report with the steps that lead to the problem.
- **Ideas:** open an issue and describe what you want to do.
- **Code:** open an issue first and wait for an answer. A pull request that nobody agreed on may stay open or be closed.
- **Security problems:** follow [SECURITY.md](SECURITY.md). Do not open a public issue.

## Rules for code

1. **No packages in `ui/`.** The interface uses only what the browser provides: no npm, no framework, no CDN, nothing loaded from another address.
2. **Keep the audio callback free** of memory allocation, locks, file or network access, and panics. The callback is the function that computes the sound in real time; if it waits, you hear a click.
3. **New Rust dependencies need a reason.** Name the crate and its license in the pull request. Do not add GPL, AGPL or LGPL code.
4. **Only contribute what you wrote yourself**, or what you are allowed to pass on. Say so if parts come from somewhere else.
5. **Sounds must be CC0 1.0**, in the public domain, or computed by your own code. Attribution licenses such as CC BY are not accepted for sounds.
6. **No artist, brand or model names** in presets, devices, controls or starter projects.

## Check your change

```text
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test --all
```

On Linux, install the ALSA headers first (`libasound2-dev` and `pkg-config` on Debian and Ubuntu). The automated checks use Rust 1.98.0 and set `RUST_MIN_STACK=16777216`; set it too if a test stops with a stack overflow.
If you changed the packer in `werkzeuge/` or a workflow, also run `node --test werkzeuge/*-probe.mjs`.

If you changed the interface, add a screenshot before and after.

## Language

Code identifiers are English. Comments and the texts in the source are German; the screen shows them in English through the dictionary `ui/sprache/en.json`.
If you do not write German, use English and say so.

- **A new text in the interface:** write it in the source, then add its English. `node werkzeuge/sprache/bauen.mjs` lists what is missing, and with `--setze file.json` it adds pairs of the form `{ "German": "English" }`.
- **A better translation:** change the right-hand side in `ui/sprache/en.json`. Fixed words and style are in [werkzeuge/sprache/glossar.md](werkzeuge/sprache/glossar.md).
- **Another language:** open an issue first. The program part (`ui/js/sprache.js`) is small; the 15,500 texts are the work.

## License of your contribution

By opening a pull request you agree that your contribution is published under the license of this project, the Mozilla Public License 2.0 (MPL-2.0).

## How we treat each other

See [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).
