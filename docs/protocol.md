# How the FF-680W talks

The scanner speaks ESC/I-2 over USB (04b8:016b, interface 0, bulk out 0x01, bulk in 0x82). Most of this was worked out by asking the scanner and recording its answers. SANE's `epsonds` backend was the map for the commands both use.

## A conversation

Send `0x1C 0x58` and it answers `0x06`. From then until `FIN` nobody else can use it.

A command is 12 bytes: a 4-letter name, `x`, and the size of what follows as 7 hex digits. The answer is 64 bytes with the same start, then tokens such as `#ERRADF PE  ` padded with `#---`, then as many bytes of data as it announced.

| Command | What it does |
|---|---|
| `INFO` | Model, firmware, serial number, paper sizes |
| `CAPA` | What it says it can do |
| `STAT` | Trouble, if any: `PE` tray empty, `PJ` jam, `OPN` cover open, `DFED` two sheets together |
| `PARA` | Settings for the next scan. Answers `#parOK` or `#parFAIL` |
| `TRDT` | Start |
| `IMG ` | The next piece of picture. Keep asking |
| `CAN ` | Stop |
| `FIN ` | Goodbye |

While it is starting up it answers with the token `#nrdBUSY`, sometimes under the name `INVD`. Wait and ask again. If a conversation is cut off without `FIN`, the next hello gets `UNKN` back instead of `0x06`. Send `FIN` and say hello again.

Wait at least half a millisecond between the end of an answer and the next command. Without the gap the scanner ignores the command and never answers again until it is switched off. The Feedshot project found this first.

## Things the manual doesn't say

**It can send uncompressed pictures.** `CAPA` only lists `JPG`, but `#FMTRAW ` is accepted. The pixels come as tiles of 16 by 16, left to right and top to bottom, and inside each tile they run down the columns. Tiles at the right edge are cut to size. Tiles at the bottom are not: they come full height, and the scanner stops when it has sent width x height pixels, wherever that happens to be. So the last row of tiles never arrives whole, and up to 15 rows at the end of a side are lost.

**You can ask for a margin, which saves them.** `#CRPd006` leaves about 30 pixels of backing round a cropped sheet at 600 dpi, about 5 for each step up to 20. Then the rows that get lost are only backing. Negative numbers such as `#CRPi-000010` crop into the sheet.

**24-bit colour is the most it gives.** `#COLC048` is refused.

**600 dpi is the most it sees.** `RSM` goes no higher. The 1200 dpi in Epson's software is enlarged on the computer.

**The tones are fine until software gets hold of them.** With `#GMMUG18#CMXUNIT` and no tone tables, pictures come at gamma 1.8 with nothing cut off. SANE's `epsonds` sends a contrast table for this model, and Epson Scan 2 applies the same kind of table afterwards. It was made for documents: tones 0 to 38 turn black and tones above about 210 turn white. On our test prints that was up to 31% of a photo gone solid black.

## While it feeds

Each `IMG ` answer can carry these:

| Token | Meaning |
|---|---|
| `typIMGA`, `typIMGB` | Which side the data is. A faces down in the tray, B faces up |
| `pst` | A side starts: width, padding, height |
| `pen` | A side ends, with its real width and height once it has been cropped |
| `lftd000` | Nothing left to come |
| `err` | Trouble, named as in `STAT` |
| `atnCAN` | Someone pressed stop on the scanner |

An answer with no tokens and no data means "nothing yet".

## When it locks up

This is the open mystery. In about 620 prints it happened three times, always among small prints from the 1960s and 70s.

- Once it went silent on the first `IMG ` after `TRDT`.
- Once a print went all the way through, but it kept answering "nothing yet" for a minute. It accepted `CAN `, then refused `FIN `.
- Once we only saw it afterwards, not taking a single byte.

Clearing the endpoints and resetting the USB port don't wake it. Only the power button does, and it pushes out any print it was holding. If you can make it happen on purpose, please [say how](https://github.com/GenuineMoron/shoebox/issues).
