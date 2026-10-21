#!/bin/sh
# Packs the theme Telegram Desktop imports (Settings > Chat settings > Choose from file): a zip of the palette and its background.
set -eu
cd "$(dirname "$0")"
rm -f fabric.tdesktop-theme
zip -qX fabric.tdesktop-theme colors.tdesktop-theme background.png
