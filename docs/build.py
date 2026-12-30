#!/usr/bin/env python3
"""Build the documentation website into target/site, then check its links
and snippets.

Needs mdBook and the thumbv6m-none-eabi Rust target.
"""

from html.parser import HTMLParser
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
from urllib.parse import unquote, urldefrag

ROOT = Path(__file__).resolve().parent.parent
SITE = ROOT / "target" / "site"
TARGET = ROOT / "target" / "rustdoc"
API = TARGET / "doc"
CHIP_TARGET = "thumbv6m-none-eabi"
SOURCE_URL = "https://github.com/bruno-f-cruz/rust-core/blob/main/"


def build():
    shutil.rmtree(API, ignore_errors=True)
    API.mkdir(parents=True)
    # Cargo writes the pages for another target to a separate folder. Send them
    # to the shared one, so that all crates link to each other.
    chip_api = TARGET / CHIP_TARGET / "doc"
    chip_api.parent.mkdir(exist_ok=True)
    if not chip_api.is_symlink():
        chip_api.symlink_to("../doc")
    env = dict(os.environ, RUSTDOCFLAGS="-D warnings")
    for manifest, *options in (
        ["Cargo.toml"],
        ["platforms/harp-linux/Cargo.toml"],
        ["platforms/harp-rp/Cargo.toml", "--features", "rp2040", "--target", CHIP_TARGET],
    ):
        subprocess.run(
            ["cargo", "doc", "--locked", "--no-deps", "--target-dir", TARGET,
             "--manifest-path", ROOT / manifest, *options],
            check=True, env=env,
        )
    subprocess.run(["mdbook", "build", ROOT / "docs"], check=True)
    shutil.copytree(API, SITE / "api", ignore=shutil.ignore_patterns(".lock"))


class Page(HTMLParser):
    def __init__(self, path):
        super().__init__()
        self.links, self.ids = [], set()
        self.feed(path.read_text(encoding="utf-8"))

    def handle_starttag(self, tag, attributes):
        for name, value in attributes:
            if name == "id":
                self.ids.add(value)
            elif name in ("href", "src") and value:
                self.links.append(value)


def missing_snippets():
    """Find the includes that failed. mdBook only logs a missing file and
    ignores a missing anchor."""
    for path in SITE.glob("**/*.html"):
        if path.is_relative_to(SITE / "api"):
            continue
        page = path.read_text(encoding="utf-8")
        if "{{#include" in page or re.search(r"<code[^>]*>\s*</code>", page):
            yield path


def broken_links():
    """Check the articles, including their links to API pages and to source
    files on GitHub. Rustdoc checks the links in the API pages."""
    for path in SITE.rglob("*.html"):
        # The 404 page has links for the path of the published site.
        if path.is_relative_to(SITE / "api") or path == SITE / "404.html":
            continue
        for link in Page(path).links:
            url, fragment = urldefrag(link)
            if url.startswith(SOURCE_URL):
                target, fragment = ROOT / url.removeprefix(SOURCE_URL), ""
            elif ":" in url:
                continue
            else:
                target = path.parent / unquote(url) if url else path
            if not target.is_file():
                yield path, link
            elif fragment and unquote(fragment) not in Page(target).ids:
                yield path, link


if __name__ == "__main__":
    build()
    problems = [f"{path.relative_to(SITE)}: missing snippet" for path in missing_snippets()]
    problems += [f"{path.relative_to(SITE)}: broken link {link}" for path, link in broken_links()]
    if problems:
        sys.exit("\n".join(problems))
    print(f"Site: {SITE / 'index.html'}")
