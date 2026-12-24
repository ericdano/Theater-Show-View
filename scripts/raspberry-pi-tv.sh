#!/bin/sh
# Turn a Raspberry Pi into a Theater Show View TV screen. This is now done by
# linux-tv.sh, which also sets up other small Linux computers; this name stays
# so that older instructions keep working:
#
#   curl -fsSLO https://raw.githubusercontent.com/ericdano/Theater-Show-View/main/scripts/raspberry-pi-tv.sh
#   sh raspberry-pi-tv.sh "http://10.98.1.5:47100/?board=Backstage%20TV&passcode=crew"
set -eu
here=$(dirname "$0")
if [ ! -f "$here/linux-tv.sh" ]; then
  curl -fsSL -o "$here/linux-tv.sh" https://raw.githubusercontent.com/ericdano/Theater-Show-View/main/scripts/linux-tv.sh
fi
exec sh "$here/linux-tv.sh" "$@"
