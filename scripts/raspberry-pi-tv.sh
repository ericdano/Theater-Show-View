#!/bin/sh
# Turn a Raspberry Pi into a Theater Show View TV screen: at power-on it shows
# one Stage view board, full screen, from a Theater Show View server.
#
# On Raspberry Pi OS Lite (64-bit), signed in as the Pi's own user:
#
#   curl -fsSLO https://raw.githubusercontent.com/ericdano/Theater-Show-View/main/scripts/raspberry-pi-tv.sh
#   sh raspberry-pi-tv.sh "http://10.98.1.5:47100/?board=Backstage%20TV&passcode=crew"
#
# then restart it (sudo reboot). Copy the address from Stage view ▸ TV screens.
#
# The address is kept in theatershowview.txt on the SD card's boot partition,
# which any computer can open: put the card in a laptop to point the TV at a
# different board or server, without a keyboard on the Pi.
#
# What it does: installs Chromium and cage (a minimal full-screen display
# program, no desktop), signs the Pi's user in automatically on the screen,
# and starts Chromium in kiosk mode there, restarting it if it ever closes.
# Screen blanking is turned off, and so is the mouse pointer.
set -eu

url=${1:-}
if [ "$(id -u)" != 0 ]; then
  exec sudo sh "$0" "$@"
fi
user=${SUDO_USER:-}
if [ -z "$user" ] || [ "$user" = root ]; then
  user=$(getent passwd 1000 | cut -d: -f1)
fi
[ -n "$user" ] || { echo "Run this as the Pi's own user (not root)." >&2; exit 1; }
home=$(getent passwd "$user" | cut -d: -f6)

boot=/boot/firmware
[ -d "$boot" ] || boot=/boot
conf="$boot/theatershowview.txt"

echo "Installing Chromium and cage…"
apt-get update -q
apt-get install -y -q --no-install-recommends cage fonts-dejavu-core
apt-get install -y -q --no-install-recommends chromium || apt-get install -y -q --no-install-recommends chromium-browser

# No pointer on the TV: cage draws an arrow even with no mouse plugged in, and
# has no option to hide it, so give it a cursor theme whose every cursor is one
# transparent pixel. Cage ignores XCURSOR_THEME and loads the "default" theme,
# so the Pi user's default theme is pointed at it (below). (The TV page hides
# Chromium's own pointer when the mouse is still.)
cursors=/usr/share/icons/theatershowview-blank/cursors
mkdir -p "$cursors"
printf 'Xcur\020\000\000\000\000\000\001\000\001\000\000\000\002\000\375\377\001\000\000\000\034\000\000\000\044\000\000\000\002\000\375\377\001\000\000\000\001\000\000\000\001\000\000\000\001\000\000\000\000\000\000\000\000\000\000\000\000\000\000\000\000\000\000\000' > "$cursors/default"
for name in left_ptr arrow top_left_arrow pointer hand1 hand2 text xterm wait watch progress crosshair move grabbing grab not-allowed; do
  ln -sf default "$cursors/$name"
done
printf '[Icon Theme]\nName=theatershowview-blank\n' > /usr/share/icons/theatershowview-blank/index.theme
mkdir -p "$home/.icons/default"
printf '[Icon Theme]\nInherits=theatershowview-blank\n' > "$home/.icons/default/index.theme"
chown -R "$user:" "$home/.icons"

if [ -n "$url" ] || [ ! -f "$conf" ]; then
  [ -n "$url" ] || url="http://SERVER-ADDRESS:47100/?board=BOARD-NAME"
  cat > "$conf" <<EOF
# Theater Show View TV screen. The page this Pi shows at power-on:
# Stage view ▸ TV screens in the app gives each board's address.
# After changing it, restart the Pi (or unplug it and plug it in again).
URL=$url
EOF
fi

cat > /usr/local/bin/theatershowview-tv <<'EOF'
#!/bin/sh
# Started on the Pi's screen at sign-in: shows the page in theatershowview.txt, for ever.
conf=/boot/firmware/theatershowview.txt
[ -f "$conf" ] || conf=/boot/theatershowview.txt
browser=$(command -v chromium || command -v chromium-browser)
# The blank cursor theme: no arrow on the screen.
export XCURSOR_THEME=theatershowview-blank XCURSOR_SIZE=24
while true; do
  # The file may have been edited on Windows: drop carriage returns.
  url=$(sed -n 's/^URL=//p' "$conf" 2>/dev/null | tr -d '\r' | head -1)
  # A fresh profile each time: no "restore pages?" bubble after a power cut.
  profile=$(mktemp -d)
  cage -d -- "$browser" --kiosk --noerrdialogs --disable-infobars --no-first-run \
    --disable-session-crashed-bubble --disable-features=Translate,TranslateUI \
    --autoplay-policy=no-user-gesture-required --check-for-update-interval=31536000 \
    --password-store=basic --user-data-dir="$profile" "${url:-about:blank}"
  rm -rf "$profile"
  sleep 3
done
EOF
chmod 755 /usr/local/bin/theatershowview-tv

# Sign in on the screen (tty1) automatically, and start the TV page there.
if command -v raspi-config >/dev/null; then
  raspi-config nonint do_boot_behaviour B2
else
  mkdir -p /etc/systemd/system/getty@tty1.service.d
  cat > /etc/systemd/system/getty@tty1.service.d/autologin.conf <<EOF
[Service]
ExecStart=
ExecStart=-/sbin/agetty --autologin $user --noclear %I \$TERM
EOF
fi
profile="$home/.bash_profile"
if ! grep -q theatershowview-tv "$profile" 2>/dev/null; then
  cat >> "$profile" <<'EOF'

# Theater Show View TV screen (scripts/raspberry-pi-tv.sh). Other sign-ins (ssh) are left alone.
if [ "$(tty)" = /dev/tty1 ]; then
  exec /usr/local/bin/theatershowview-tv
fi
EOF
  chown "$user:" "$profile"
fi
# Video, input and rendering for the display program.
usermod -aG video,input,render "$user" 2>/dev/null || true

# The text console must not blank either.
cmdline="$boot/cmdline.txt"
if [ -f "$cmdline" ] && ! grep -q 'consoleblank=0' "$cmdline"; then
  sed -i '1 s/$/ consoleblank=0/' "$cmdline"
fi

echo
echo "Done. This Pi will show:"
sed -n 's/^URL=//p' "$conf"
echo "Change it in $conf (or theatershowview.txt on the SD card), then restart: sudo reboot"
