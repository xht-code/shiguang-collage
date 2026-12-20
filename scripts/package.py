#!/usr/bin/env python3
"""Build a DMG or NSIS installer through the repository's cargo-packager config."""

from __future__ import annotations

import argparse
import os
import platform
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TOOLS = ROOT / "target" / "package-tools"
PACKAGER_VERSION = "0.11.8"


def fail(message: str) -> None:
    print(f"错误：{message}", file=sys.stderr)
    raise SystemExit(2)


def configure_output_encoding() -> None:
    for stream in (sys.stdout, sys.stderr):
        if hasattr(stream, "reconfigure"):
            stream.reconfigure(encoding="utf-8", errors="replace")


def ensure_packager(env: dict[str, str]) -> None:
    executable = f"cargo-packager{'.exe' if os.name == 'nt' else ''}"
    local = TOOLS / "bin" / executable
    if not local.is_file():
        if shutil.which("cargo") is None:
            fail("未找到 cargo，请先安装 Rust 工具链")
        print(f"首次使用，将 cargo-packager {PACKAGER_VERSION} 安装到 {TOOLS} …")
        try:
            subprocess.run(
                [
                    "cargo",
                    "install",
                    "cargo-packager",
                    "--version",
                    PACKAGER_VERSION,
                    "--locked",
                    "--root",
                    str(TOOLS),
                ],
                cwd=ROOT,
                check=True,
            )
        except subprocess.CalledProcessError as error:
            fail(f"安装 cargo-packager 失败（退出码 {error.returncode}）")
    env["PATH"] = os.pathsep.join([str(local.parent), env.get("PATH", "")])


def main() -> None:
    configure_output_encoding()
    parser = argparse.ArgumentParser(description="打包拾光拼贴安装包")
    parser.add_argument("target", choices=["dmg", "exe"], help="dmg（macOS）或 exe（Windows）")
    parser.add_argument(
        "--arch",
        choices=["arm64", "x64"],
        help="DMG 目标架构，默认使用当前机器架构；x64 即 Intel",
    )
    args = parser.parse_args()

    host = platform.system()
    if args.target == "dmg" and host != "Darwin":
        fail("DMG 只能在 macOS 上打包")
    if args.target == "exe" and host != "Windows":
        fail("EXE 安装包只能在 Windows 上打包")
    if args.arch is not None and args.target != "dmg":
        fail("--arch 仅适用于 DMG")

    env = os.environ.copy()
    ensure_packager(env)
    package_format = "dmg" if args.target == "dmg" else "nsis"
    command = ["cargo", "packager", "--release", "--formats", package_format]
    if args.arch is not None:
        target_triple = (
            "aarch64-apple-darwin" if args.arch == "arm64" else "x86_64-apple-darwin"
        )
        env["CARGO_BUILD_TARGET"] = target_triple
        command.extend(["--target", target_triple])
    try:
        subprocess.run(
            command,
            cwd=ROOT,
            env=env,
            check=True,
        )
    except subprocess.CalledProcessError as error:
        fail(f"打包失败（退出码 {error.returncode}）")

    print(f"打包完成，产物目录：{ROOT / 'target' / 'package'}")


if __name__ == "__main__":
    main()
