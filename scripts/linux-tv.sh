#!/bin/sh
# Turn a small Linux computer into a Theater Show View TV screen: at power-on
# it shows one Stage view board, full screen, from a Theater Show View server.
#
# Works on Raspberry Pi OS, Debian, Ubuntu and Armbian, on ARM boards (Raspberry
# Pi, Rock Pi, Orange Pi, Libre Computer…) and on x86 sticks and mini PCs (Intel
# Compute Stick, ASUS VivoStick, old NUCs…). Install the system without a
# desktop if you can ("Lite", "server", "minimal" or "CLI" images); a desktop
# that is already there is switched off at power-on (see below). Signed in as
# the computer's own user:
#
#   curl -fsSLO https://raw.githubusercontent.com/ericdano/Theater-Show-View/main/scripts/linux-tv.sh
#   sh linux-tv.sh "http://10.98.1.5:47100/?board=Backstage%20TV&passcode=crew"
#
# then restart it (sudo reboot). Copy the address from Stage view ▸ TV screens.
#
# The address is kept in theatershowview.txt: on a Raspberry Pi, on the SD
# card's boot partition, which any computer can open, so you can point the TV at
# a different board or server without a keyboard on the Pi. Elsewhere it is
# /etc/theatershowview.txt. Running this script again with a new address
# changes it too.
#
# What it does: installs Chromium and cage (a minimal full-screen display
# program, no desktop), signs the user in automatically on the screen, and
# starts Chromium in kiosk mode there, restarting it if it ever closes. Screen
# blanking, sleep and the mouse pointer are turned off. A desktop (GNOME, KDE,
# Xfce…) that is installed stays installed but no longer starts at power-on:
# `sudo systemctl set-default graphical.target` brings it back.
set -eu

url=${1:-}
if [ "$(id -u)" != 0 ]; then
  exec sudo sh "$0" "$@"
fi
user=${SUDO_USER:-}
if [ -z "$user" ] || [ "$user" = root ]; then
  user=$(getent passwd 1000 | cut -d: -f1)
fi
[ -n "$user" ] || { echo "Run this as the computer's own user (not root)." >&2; exit 1; }
home=$(getent passwd "$user" | cut -d: -f6)

# Where the address is kept: a FAT boot partition (Raspberry Pi) if there is
# one, so it can be edited from any computer; /etc otherwise.
conf=/etc/theatershowview.txt
for boot in /boot/firmware /boot; do
  if [ -d "$boot" ] && [ "$(findmnt -n -o FSTYPE --target "$boot" 2>/dev/null)" = vfat ]; then
    conf="$boot/theatershowview.txt"
    break
  fi
done
# Set up before with the address on the boot partition: keep using it.
for old in /boot/firmware/theatershowview.txt /boot/theatershowview.txt; do
  if [ -f "$old" ] && [ ! -f "$conf" ]; then conf=$old; fi
done

[ -f /etc/os-release ] && . /etc/os-release
echo "Installing Chromium and cage…"
apt-get update -q
apt-get install -y -q --no-install-recommends cage fonts-dejavu-core
# Ubuntu has Chromium only as a snap (its "chromium-browser" package installs the snap).
snap=
if apt-get install -y -q --no-install-recommends chromium 2>/dev/null; then
  :
elif [ "${ID:-}" = ubuntu ] || [ "${ID_LIKE:-}" = ubuntu ] || ! apt-cache show chromium-browser >/dev/null 2>&1; then
  command -v snap >/dev/null || apt-get install -y -q snapd
  snap install chromium
  snap=1
else
  apt-get install -y -q --no-install-recommends chromium-browser
fi

# No pointer on the TV: cage draws an arrow even with no mouse plugged in, and
# has no option to hide it, so give it a cursor theme whose every cursor is one
# transparent pixel. Cage ignores XCURSOR_THEME and loads the "default" theme,
# so the user's default theme is pointed at it (below). (The TV page hides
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
# Theater Show View TV screen. The page this computer shows at power-on:
# Stage view ▸ TV screens in the app gives each board's address.
# After changing it, restart (or unplug it and plug it in again).
URL=$url
EOF
fi

cat > /usr/local/bin/theatershowview-tv <<EOF
#!/bin/sh
# Started on the screen at sign-in: shows the page in $conf, for ever.
conf=$conf
snap=$snap
EOF
cat >> /usr/local/bin/theatershowview-tv <<'EOF'
browser=$(command -v chromium || command -v chromium-browser || echo /snap/bin/chromium)
# The blank cursor theme: no arrow on the screen.
export XCURSOR_THEME=theatershowview-blank XCURSOR_SIZE=24
while true; do
  # The file may have been edited on Windows: drop carriage returns.
  url=$(sed -n 's/^URL=//p' "$conf" 2>/dev/null | tr -d '\r' | head -1)
  # A fresh profile each time: no "restore pages?" bubble after a power cut.
  # (The snap may only write in its own folder.)
  if [ -n "$snap" ]; then
    profile="$HOME/snap/chromium/common/theatershowview-tv"
    rm -rf "$profile"
    mkdir -p "$profile"
  else
    profile=$(mktemp -d)
  fi
  cage -d -- "$browser" --kiosk --noerrdialogs --disable-infobars --no-first-run \
    --disable-session-crashed-bubble --disable-features=Translate,TranslateUI \
    --autoplay-policy=no-user-gesture-required --check-for-update-interval=31536000 \
    --password-store=basic --ozone-platform-hint=auto --user-data-dir="$profile" "${url:-about:blank}"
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
  # A desktop's sign-in screen would take the display: start without it.
  if [ "$(systemctl get-default 2>/dev/null)" = graphical.target ]; then
    echo "A desktop is installed: it will no longer start at power-on."
    systemctl set-default multi-user.target
  fi
fi
profile="$home/.bash_profile"
# Bash reads .profile only when there is no .bash_profile: keep what .profile sets up.
if [ ! -f "$profile" ] && [ -f "$home/.profile" ]; then
  printf '[ -f ~/.profile ] && . ~/.profile\n' > "$profile"
  chown "$user:" "$profile"
fi
if ! grep -q theatershowview-tv "$profile" 2>/dev/null; then
  cat >> "$profile" <<'EOF'

# Theater Show View TV screen (scripts/linux-tv.sh). Other sign-ins (ssh) are left alone.
if [ "$(tty)" = /dev/tty1 ]; then
  exec /usr/local/bin/theatershowview-tv
fi
EOF
  chown "$user:" "$profile"
fi
# Video, input and rendering for the display program.
usermod -aG video,input,render "$user" 2>/dev/null || true

# A TV screen never sleeps (laptops, sticks and mini PCs may, when idle).
systemctl mask sleep.target suspend.target hibernate.target hybrid-sleep.target >/dev/null 2>&1 || true

# The text console must not blank either, before the board comes up.
if [ -f /boot/firmware/cmdline.txt ] || [ -f /boot/cmdline.txt ]; then
  cmdline=/boot/firmware/cmdline.txt
  [ -f "$cmdline" ] || cmdline=/boot/cmdline.txt
  grep -q 'consoleblank=0' "$cmdline" || sed -i '1 s/$/ consoleblank=0/' "$cmdline"
elif [ -f /boot/armbianEnv.txt ]; then
  if ! grep -q 'consoleblank=0' /boot/armbianEnv.txt; then
    if grep -q '^extraargs=' /boot/armbianEnv.txt; then
      sed -i 's/^extraargs=\(.*\)$/extraargs=\1 consoleblank=0/' /boot/armbianEnv.txt
    else
      echo 'extraargs=consoleblank=0' >> /boot/armbianEnv.txt
    fi
  fi
elif [ -f /etc/default/grub ] && command -v update-grub >/dev/null; then
  if ! grep -q 'consoleblank=0' /etc/default/grub; then
    sed -i 's/^GRUB_CMDLINE_LINUX_DEFAULT="\(.*\)"/GRUB_CMDLINE_LINUX_DEFAULT="\1 consoleblank=0"/' /etc/default/grub
    update-grub >/dev/null 2>&1 || true
  fi
fi

echo
echo "Done. This screen will show:"
sed -n 's/^URL=//p' "$conf"
echo "Change it in $conf (or run this script again with the new address), then restart: sudo reboot"
