# Contributing

Thanks for looking. You don't need the scanner, or much Rust, to help.

## Run it without a scanner

Point the pretend one at any folder of pictures:

```sh
cargo run --example pretend -- ~/Pictures/some-folder
```

It feeds them through as if they were prints in the tray. Your own settings and photos aren't touched.

On Debian or Ubuntu you'll need these to build it:

```sh
sudo apt install build-essential pkg-config libfontconfig-dev libwayland-dev libxkbcommon-x11-dev
```

## Where things are

| Folder | What's in it |
|---|---|
| `crates/ff680w` | The driver. It works on its own if you want to build something else |
| `crates/shoebox-core` | Scanning, checking, keeping and finishing prints, with no window |
| `crates/shoebox` | The window, made with [GPUI](https://gpui-kit.com) |

[How the scanner talks](../docs/protocol.md) covers the USB side, and [how photos are kept](../docs/archive.md) covers the files.

## Before you open a pull request

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

One change at a time, please, with a line on why and how you tested it. If it's a big one, open an issue first so neither of us wastes an evening.

Two things matter more than any feature. **Nobody loses a photo**, so anything that writes, moves or deletes files needs a test for the power going half-way through. **It stays simple**, so someone's mum can use it without being shown.

Never put real family photos in an issue or a test, not even your own.

## Things that would help

- Finding out why the scanner locks up on some small old prints
- Wi-Fi, and the button on the scanner
- Reading the handwriting on the backs, on your own computer
- Packages: Flatpak, AUR, whatever your distribution likes
- Other languages

## Another Epson scanner

If you have another Epson document scanner, it probably speaks the same language as this one. Find its product number with `lsusb -d 04b8:` and put it in two places:

- `PRODUCT` in `crates/ff680w/src/transport.rs`
- `idProduct` in `packaging/60-ff680w.rules`, then run `packaging/install.sh`

Now ask it if it's ready:

```sh
cargo run -p ff680w --example ready
```

Nothing moves. If it answers, load a few prints you don't care about and try a scan. Either way, [tell me what happened](https://github.com/GenuineMoron/shoebox/issues/new?template=scanner.yml).
