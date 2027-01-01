#!/bin/sh
# Used by the launcher app: opens the amp on the Scarlett with the guitar on.
# Layout 1 plays the same stereo sound on outputs 1-2 (speakers) and 3-4 (the 4i4
# headphone jack).
# Prints "ok", or a message to show.
cd "$(dirname "$0")" || exit 1
# VG_APP opens another build, to try a change without replacing the usual one.
APP="${VG_APP:-$PWD/target/bundles/Azul Guitar Studio.app}"
DEVICE="${VG_DEVICE:-Scarlett 4i4 USB}"
OPEN="${VG_OPEN:-/usr/bin/open}"
RUNNING="${VG_MATCH:-$APP/Contents/MacOS/azul-standalone}"

if [ ! -d "$APP" ]; then
  echo "The amp app isn't built yet. Run ./run.sh in the project folder once, then try again."; exit 0
fi
# Already open: just bring it to the front.
if /usr/bin/pgrep -f "^$RUNNING" >/dev/null; then "$OPEN" "$APP"; echo ok; exit 0; fi

# Never start with the laptop's microphone and speakers: they would howl.
info=$(/usr/sbin/system_profiler SPAudioDataType | /usr/bin/grep -A 10 "^ *$DEVICE:")
if [ -z "$info" ]; then
  echo "I can't find the Scarlett. Plug it in, wait a few seconds, then try again."; exit 0
fi
"$OPEN" -n --stdout "$PWD/target/app.log" --stderr "$PWD/target/app.log" "$APP" --args \
  --input "$DEVICE" --output "$DEVICE" --bus-layout 1 --input-enabled on --sample-rate 48000 --buffer 128 --verbose
rate=$(echo "$info" | /usr/bin/awk '/SampleRate/ {print $3; exit}')
if [ "$rate" != 48000 ]; then
  echo "The Scarlett is set to $rate Hz. If you hear nothing, open Audio MIDI Setup, choose the Scarlett, pick 48,000 Hz, then quit and reopen the amp."; exit 0
fi
echo ok
