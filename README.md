<div align="center">

<img src="packaging/io.github.GenuineMoron.Shoebox.svg" width="128" alt="">

# Shoebox

Scan a lifetime of family photos on Linux, fronts and backs,<br>with an Epson FastFoto FF-680W.

[Download](https://github.com/GenuineMoron/shoebox/releases/latest) · [Scanning well](docs/scanning.md) · [How your photos are kept](docs/archive.md) · [Contributing](.github/CONTRIBUTING.md)

<br>

<img src="docs/images/scanning.webp" alt="Shoebox part-way through a stack. Prints from Pie Town, New Mexico, appear as they are saved to the drive.">

</div>

Epson doesn't make its photo software for Linux. The drivers that do exist treat your photos like tax returns. They push the contrast until dark hair and white shirts turn solid black and solid white, and that detail is gone for good.

So I wrote a new one, and then an app to go with it.

| Shoebox | The usual Linux driver |
|:-:|:-:|
| <img src="docs/images/tones-shoebox.webp" alt="A farmer in a corn field. You can see the seams of his brown leather jacket."> | <img src="docs/images/tones-usual.webp" alt="The same photo. His jacket and most of the corn have gone solid black."> |

<div align="center"><sub>The same photo, through the contrast curve SANE uses for this scanner: 43% of it goes solid black.<br>Epson Scan 2 does much the same.</sub></div>

## What it does

- Feeds up to 36 prints at a time, both sides in one go, at 600 dpi. That's all this scanner can really see.
- Saves each print while the next one is still feeding, then reads it back to check. Fronts are lossless.
- Turns photos the right way up by itself, on your own computer. Nothing is sent anywhere.
- Spots the line dust draws down a photo, tells you where to wipe, and mends it in the copies you share.
- Remembers when, where and who. "About 1985" is a fine date, and so is "summer 1974".
- Keeps a [second copy](docs/archive.md#a-second-copy) on another drive or a server, and checks that too.
- Brings in the photos your relatives have already scanned, and skips any file you already have.

<img src="docs/images/details.webp" alt="One print shown large beside its back, which says Jack Whinery and his family, Pie Town, New Mexico, September 1940. The same details are typed in below.">

## Install

[Download the latest release](https://github.com/GenuineMoron/shoebox/releases/latest), unpack it and run `./install.sh`. It asks for your password once, for permission to use the scanner. You need a 64-bit Intel or AMD PC, a graphics driver with Vulkan, and Ubuntu 24.04 or anything as new.

To build it yourself, get [Rust](https://rustup.rs) and [a few libraries](.github/CONTRIBUTING.md#run-it-without-a-scanner), then:

```sh
git clone https://github.com/GenuineMoron/shoebox && cd shoebox
cargo build --release -p shoebox
packaging/install.sh
```

Then plug the scanner in with its USB cable and open Shoebox. Wi-Fi scanning isn't in yet.

## Does it work?

I've put more than 600 of my own family's prints through it, some of them from the 1960s. The scanner locked up three times on the small old ones. I haven't found out why yet, but nothing already scanned was lost, and Shoebox tells you which print to carry on from.

It has only met one scanner, mine. Several other Epson scanners speak the same language, the ES-500W and DS-530 among them, so if you've got one, [you could make it work](.github/CONTRIBUTING.md#another-epson-scanner).

## Licence

[GPL 3.0 or later](LICENSE). Epson and FastFoto are Epson's trademarks, and Epson has nothing to do with this. The photos above were taken for the US government in 1940 and [belong to everyone](docs/images/credits.md).
