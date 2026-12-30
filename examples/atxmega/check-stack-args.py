#!/usr/bin/env python3
"""Reject AVR stack arguments in the fixture's optimized Rust LLVM IR."""

from pathlib import Path
import re
import sys


def arguments(signature):
    """Split parameters without treating commas in LLVM attributes as separators."""
    depth = 0
    start = 0
    for index, char in enumerate(signature):
        if depth == 0 and char in ",)":
            if argument := signature[start:index].strip():
                yield argument
            if char == ")":
                return
            start = index + 1
        elif char in "({[<":
            depth += 1
        elif char in ")}]>":
            depth -= 1
    raise ValueError("unterminated LLVM function signature")


def register_bytes(argument):
    if "byval(" in argument:
        raise ValueError(f"unexpected by-value memory argument: {argument}")
    ty = argument.split()[0]
    if ty == "ptr":
        return 2
    if ty in ("float", "double"):
        return 4 if ty == "float" else 8
    if match := re.fullmatch(r"i(\d+)", ty):
        # Each scalar argument starts on an even register.
        return ((int(match[1]) + 15) // 16) * 2
    raise ValueError(f"unexpected LLVM parameter type: {ty}")


def main(target_dir):
    files = list(Path(target_dir).glob("avr-none/release/build/harp-atxmega-fixture*/**/out/harp_atxmega_fixture*.ll"))
    if not files:
        raise SystemExit("Missing optimized LLVM IR for the ATxmega fixture.")
    for ir in files:
        with ir.open() as source:
            for line in source:
                if not line.startswith("define "):
                    continue
                name, signature = line.split("@", 1)[1].split("(", 1)
                try:
                    used = sum(map(register_bytes, arguments(signature)))
                    if used > 18:
                        raise ValueError(f"{used} bytes exceed the 18-byte AVR argument registers")
                except ValueError as error:
                    raise SystemExit(f"{ir.name}: {name}: {error}") from error


if __name__ == "__main__":
    main(sys.argv[1])
