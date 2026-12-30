#!/bin/sh
set -eu
cd "$(dirname "$0")"
mkdir -p firmware
upstream=https://raw.githubusercontent.com/embassy-rs/embassy/50c6aac5b9b3b0af18f5a7d61725cc8e4d1f7acb/cyw43-firmware
for file in 43439A0.bin 43439A0_clm.bin nvram_rp2040.bin LICENSE-permissive-binary-license-1.0.txt; do
    curl --fail --silent --show-error --location "$upstream/$file" -o "firmware/$file"
done
sha256sum --check firmware.sha256
