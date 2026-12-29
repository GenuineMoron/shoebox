#!/bin/sh
# Installs Shoebox for you, and gives you permission to use the scanner. Run it again to update.
# `./install.sh --remove` takes the app off again. Neither ever touches your photos or settings.
set -eu

id=io.github.GenuineMoron.Shoebox
here=$(cd "$(dirname "$0")" && pwd)
bin=$HOME/.local/bin
data=${XDG_DATA_HOME:-$HOME/.local/share}
rule=/etc/udev/rules.d/60-ff680w.rules
model=$data/shoebox/orientation.onnx
model_url=https://huggingface.co/tinylens/image-orientation-small/resolve/dfe36fa8bc66cd6242cde1fc85baba2053c60763/onnx/model_quantized.onnx
model_sum=df53b42101d5b9eaf9acbfb88b82aed9ea491118c2f81b981571f971ceb0ee3c

if [ "${1:-}" = --remove ]; then
    rm -f "$bin/shoebox" "$data/applications/$id.desktop" "$data/icons/hicolor/scalable/apps/$id.svg" "$model"
    rmdir "$data/shoebox" 2> /dev/null || true
    [ ! -e "$rule" ] || sudo rm "$rule"
    echo "Shoebox is gone. Your photos are where you left them."
    exit
fi

# Beside this script in a download, or where cargo leaves it in a copy of the code.
for app in "$here/shoebox" "$here/../target/release/shoebox"; do
    [ -x "$app" ] && break
done
if [ ! -x "$app" ]; then
    echo "There's no shoebox to install yet. Run: cargo build --release -p shoebox" >&2
    exit 1
fi

install -Dm755 "$app" "$bin/shoebox"
install -Dm644 "$here/$id.svg" "$data/icons/hicolor/scalable/apps/$id.svg"
mkdir -p "$data/applications"
sed "s|^Exec=shoebox|Exec=\"$bin/shoebox\"|" "$here/$id.desktop" > "$data/applications/$id.desktop"

fetch() {
    if command -v curl > /dev/null; then curl -fL --progress-bar "$1" -o "$2"; else wget -q --show-progress "$1" -O "$2"; fi
}
right_model() { echo "$model_sum  $1" | sha256sum --check --status 2> /dev/null; }
if ! right_model "$model"; then
    echo "Fetching the model that turns photos the right way up (22 MB)."
    mkdir -p "$data/shoebox"
    if fetch "$model_url" "$model.part" && right_model "$model.part"; then
        mv "$model.part" "$model"
    else
        rm -f "$model.part"
        echo "That didn't work, so photos will stay the way you feed them. Run this again to retry." >&2
    fi
fi

if ! cmp -s "$here/60-ff680w.rules" "$rule"; then
    echo "Your password is needed once, for permission to use the scanner."
    sudo install -Dm644 "$here/60-ff680w.rules" "$rule"
    sudo udevadm control --reload
    sudo udevadm trigger --subsystem-match=usb --attr-match=idVendor=04b8
fi

echo "Done. Shoebox is in your apps."
