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
| `from`, `note` | Whose photos they are, and anything else about the batch |
| `started` | When you made the batch |
| `prints` | The prints, in order of number |
| `removed` | Prints you removed. Their files are in `.removed` until you delete them for good |
| `retired` | Numbers of prints you deleted for good, so they're never used again |

Each print has these:

| Name | What it is |
|---|---|
| `id`, `scanned` | Its number, and when it was scanned |
| `front`, `back` | The file, its size, and its SHA-256 fingerprint |
| `turn`, `back_turn` | Quarter turns clockwise that make it upright. `upright` says they've been worked out |
| `when`, `place`, `people`, `note` | What you typed, as you typed it |
| `warnings` | Anything to check, such as a line drawn by dust |

`batch.before.json` is the same file from just before the last change, in case the power goes at a bad moment. `.previews` holds small pictures for the screen, and `.turn` stops two parts of Shoebox writing at once.

## Checking them

Press the shield beside "saved" and Shoebox reads every file back and compares it with its fingerprint. Removed prints are left out. You can do it without Shoebox too, from inside a batch's folder:

```sh
jq -r '.prints[] | .front, .back // empty | "\(.sha256)  \(.file)"' batch.json | sha256sum --check
```

## A second copy

Click **Add one** beside "Only one copy", and choose a folder on another drive or type a server and folder, such as `server:Photos`. Shoebox brings it up to date after every stack, and reads each file back before trusting it. Nothing in the copy is ever deleted. What you delete for good goes into its `Deleted` folder.

A server has to run Linux, have `rsync`, and let you in with `ssh` without asking for a password.
