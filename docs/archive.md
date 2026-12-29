# How your photos are kept

They're ordinary files in ordinary folders. If Shoebox vanished tomorrow, you'd still have everything.

```
Family Photos/
  1 Masters/
    Blue album 1985/
      FP-00010-front.tif
      FP-00010-back.jpg
      batch.json
```

**Fronts are lossless TIFF**, at 600 dpi, exactly as the scanner sent them. **Backs are JPEG** at quality 95, because they're there to be read. Photos you bring in from elsewhere are kept byte for byte.

**The scans are never changed.** Turning a photo or writing about it only changes `batch.json`. Trimming and mending happen in the copies you make.

**A number is only used once**, even if you delete the print.

## Colours

The scans use the scanner's own tones, gamma 1.8 with sRGB primaries, and carry a colour profile that says so. Photo editors read it. A simple viewer may show them a little dark. Copies are ordinary sRGB.

## batch.json

Everything Shoebox knows about a batch is in here, as text.

| Name | What it is |
|---|---|
| `name` | What you called the batch. The folder keeps its first name |
| `from` | Whose photos they are, if you said |
| `prints` | The prints, in order of number |
| `removed` | Prints you removed. Their files are in `.removed` until you delete them for good |

Each print has these:

| Name | What it is |
|---|---|
| `front`, `back` | The file, its size, and its SHA-256 fingerprint |
| `turn`, `back_turn` | Quarter turns clockwise that make it upright |
| `when`, `place`, `people`, `note` | What you typed, as you typed it |
| `warnings` | Anything to check, such as a line drawn by dust |

`batch.before.json` is the same file from just before the last change, in case the power goes at a bad moment. `.previews` holds small pictures for the screen, and `.turn` stops two parts of Shoebox writing at once.

## Checking them

Press the shield beside "saved" and Shoebox reads every file back and compares it with its fingerprint. You can do it without Shoebox too:

```sh
jq -r '.prints[] | .front, .back // empty | "\(.sha256)  \(.file)"' batch.json | sha256sum --check
```
