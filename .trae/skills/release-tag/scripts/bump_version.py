#!/usr/bin/env python3
"""把版本号同步写入 package.json / src-tauri/Cargo.toml / src-tauri/tauri.conf.json。

用法: bump_version.py <x.y.z> [--dry-run]
"""

import re
import sys
from pathlib import Path

PROJECT = Path(__file__).resolve().parents[4]

TARGETS = [
    PROJECT / "package.json",
    PROJECT / "src-tauri" / "tauri.conf.json",
    PROJECT / "src-tauri" / "Cargo.toml",
]


def rewrite(path: Path, version: str, dry_run: bool) -> str:
    text = path.read_text(encoding="utf-8")
    if path.suffix == ".toml":
        pattern = re.compile(r'(?m)^(version\s*=\s*")([^"]+)(")')
    else:
        pattern = re.compile(r'("version"\s*:\s*")([^"]+)(")')

    match = pattern.search(text)
    if not match:
        raise SystemExit(f"未在 {path} 中找到 version 字段")

    old = match.group(2)
    if old == version:
        return f"{path.name}: 已是 {version}"

    updated = text[: match.start()] + match.group(1) + version + match.group(3) + text[match.end():]
    if not dry_run:
        path.write_text(updated, encoding="utf-8")
    return f"{path.name}: {old} -> {version}"


def main() -> None:
    args = [arg for arg in sys.argv[1:] if arg != "--dry-run"]
    dry_run = "--dry-run" in sys.argv
    if len(args) != 1:
        raise SystemExit("用法: bump_version.py <x.y.z> [--dry-run]")

    version = args[0]
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        raise SystemExit(f"版本号不合法: {version}")

    for target in TARGETS:
        print(rewrite(target, version, dry_run))


if __name__ == "__main__":
    main()