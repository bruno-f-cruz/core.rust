#!/bin/sh
set -eu

mcu=${1:?usage: build.sh MCU [cargo feature flags]}
shift
case "$mcu" in
    atxmega32a4u) app_flash=32768 ;;
    atxmega64a4u) app_flash=65536 ;;
    atxmega128a4u|atxmega128a1u) app_flash=131072 ;;
    *) echo "Unsupported MCU: $mcu" >&2; exit 2 ;;
esac

panic_flags=
if [ "$mcu" = atxmega32a4u ]; then
    # The fixture has no panic reporting. Keep panic formatting out of 32 KiB flash.
    panic_flags="-Zunstable-options -Cpanic=immediate-abort"
fi

cd "$(dirname "$0")"
export HARP_ATXMEGA_MCU="$mcu"
export CARGO_TARGET_AVR_NONE_RUSTFLAGS="$panic_flags -Ctarget-cpu=$mcu -Clinker=avr-gcc -Clink-arg=-Wl,--relax,--defsym=__TEXT_REGION_LENGTH__=$app_flash"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target/$mcu}"
case "$mcu" in
    atxmega128a4u|atxmega128a1u)
        # LLVM 23 misaddresses incoming stack arguments on three-byte-PC AVR.
        # ThinLTO avoids the argument promotion that triggered it in the fixture.
        export CARGO_PROFILE_RELEASE_LTO=thin
        cargo +nightly-2026-12-30 rustc --locked --release -Zbuild-std=core --target avr-none "$@" -- --emit=llvm-ir,link
        python3 check-stack-args.py "$CARGO_TARGET_DIR"
        ;;
    *) cargo +nightly-2026-12-30 build --locked --release -Zbuild-std=core --target avr-none "$@" ;;
esac
elf="$CARGO_TARGET_DIR/avr-none/release/harp-atxmega-fixture.elf"
avr-size -A "$elf"
flash_used=$(avr-size -A "$elf" | awk '$1 == ".text" || $1 == ".data" { sum += $2 } END { print sum }')
if [ "$flash_used" -gt "$app_flash" ]; then
    echo "Application uses $flash_used bytes and exceeds the $app_flash-byte application area" >&2
    exit 1
fi
avr-objcopy -O ihex -j .text -j .data "$elf" "${elf%.elf}.hex"
