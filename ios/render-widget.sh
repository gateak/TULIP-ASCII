#!/bin/zsh
# Renders the widget's pictures: the orchid on each day, 0 to 65 (Widget/orchid/orchid-NN.png), on a transparent
# background: the widget draws the New York sky and the sill itself.
# The pictures use the app's 80s pixel look at a phone's pixel density. Needs the site served on localhost:8765 (cd ../web && python3 -m http.server 8765), Google Chrome and ffmpeg.
# Square pictures; early days are framed closer so the plant fills the widget, the full plant is framed whole. The edges fade
# into the widget's background colour (black), so the picture has no visible box. Frames for days 6 and 65 are also kept for the app icon.
# Usage: ./render-widget.sh [first] [last]
cd "${0:A:h}"
CHROME="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
[[ $1 == --one ]] || TMP=$(mktemp -d)
render_one() {
  local n=$(printf "%02d" $1)
  "$CHROME" --headless=new --use-angle=swiftshader --enable-unsafe-swiftshader --force-device-scale-factor=3 --window-size=500,1083 \
    --virtual-time-budget=7000 --hide-scrollbars --user-data-dir="$TMP/c$n" --screenshot="$TMP/raw$n.png" \
    "http://localhost:8765/?t=14&flower=orchid&day=$1.5&seed=0&freeze&row=6.2&key" >/dev/null 2>&1
  # a 3:4 picture of the plant, the pot's foot at the bottom; early days are framed closer. Magenta becomes transparent.
  local box=$(python3 -c "
d=$1; x=min(1,d/36.0); e=x*x*(3-2*x)
h=1100+(2500-1100)*e; w=h*0.75
print(f'{int(w)}:{int(h)}:{int(1050-w/2)}:{int(2834-h)}')")
  ffmpeg -loglevel error -y -i "$TMP/raw$n.png" -vf "pad=iw+600:ih+300:300:0:color=0xff00ff,crop=$box,format=gbrap,colorkey=0xff00ff:0.01:0.0,premultiply=inplace=1,scale=450:600:flags=area,unpremultiply=inplace=1" "Widget/orchid/orchid-$n.png"
  rm -rf "$TMP/c$n" "$TMP/raw$n.png"
}
if [[ $1 == --one ]]; then CHROME="$CHROME" TMP="$2" render_one $3; exit; fi
seq ${1:-0} ${2:-65} | xargs -P 4 -I{} env CHROME="$CHROME" "${0:A}" --one "$TMP" {}
rm -rf "$TMP"
