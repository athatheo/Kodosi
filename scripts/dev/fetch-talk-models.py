#!/usr/bin/env python3
"""Fetch the models of a talk with Dosi that TalkModels.lock pins, and check each file against its
SHA-256. With --output-dir <dir>, also copy them there with TalkModels.lock, by which an app knows
its copy. Prints the folder that holds them."""

# Xcode runs this with its own Python 3.9.
from __future__ import annotations

import argparse
import filecmp
import hashlib
import os
import urllib.request
from pathlib import Path

from worktree import clone_or_copy, file_lock, shared_root

ROOT = Path(__file__).resolve().parents[2]
PIN = ROOT / "clients/assets/talk/TalkModels.lock"
WORK = shared_root(ROOT) / ".tools/talk-models"
PHONON = "https://huggingface.co/gradium/phonon-31m-en/resolve/{phonon_commit}/"
SILERO_VAD = "https://raw.githubusercontent.com/snakers4/silero-vad/{silero_vad_commit}/src/silero_vad/data/"
SMART_TURN = "https://huggingface.co/pipecat-ai/smart-turn-v3/resolve/{smart_turn_commit}/"
FILES = (
    ("config.json", PHONON, "phonon_config_sha256"),
    ("tokenizer.json", PHONON, "phonon_tokenizer_sha256"),
    ("default-voice.safetensors", PHONON, "phonon_default_voice_sha256"),
    ("model.q8.gguf", PHONON, "phonon_model_sha256"),
    ("silero_vad_16k_op15.onnx", SILERO_VAD, "silero_vad_sha256"),
    ("smart-turn-v3.2-gpu.onnx", SMART_TURN, "smart_turn_sha256"),
)
LARGEST = 128 * 1024 * 1024


def pin() -> dict[str, str]:
    values = {}
    for line in PIN.read_text(encoding="utf-8").splitlines():
        name, _, value = line.partition("=")
        values[name.strip()] = value.strip()
    lengths = {"phonon_commit": 40, "silero_vad_commit": 40, "smart_turn_commit": 40}
    lengths.update({digest: 64 for _, _, digest in FILES})
    if set(values) != set(lengths) or any(
        len(values[name]) != length or not all(c in "0123456789abcdef" for c in values[name])
        for name, length in lengths.items()
    ):
        raise SystemExit("TalkModels.lock names the commit of each model and the SHA-256 of each file")
    return values


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as file:
        while chunk := file.read(1 << 20):
            digest.update(chunk)
    return digest.hexdigest()


def download(url: str, path: Path, expected: str) -> None:
    part = path.with_name(f".{path.name}.part")
    digest = hashlib.sha256()
    size = 0
    try:
        request = urllib.request.Request(url, headers={"User-Agent": "fetch-talk-models"})
        with urllib.request.urlopen(request, timeout=60) as answer, part.open("wb") as file:
            while chunk := answer.read(1 << 20):
                size += len(chunk)
                if size > LARGEST:
                    raise SystemExit(f"{url} is larger than a model of a talk")
                digest.update(chunk)
                file.write(chunk)
        if digest.hexdigest() != expected:
            raise SystemExit(f"{url} is not the file that TalkModels.lock names: its SHA-256 is {digest.hexdigest()}")
        os.replace(part, path)
    finally:
        part.unlink(missing_ok=True)


def fetch(values: dict[str, str]) -> Path:
    folder = WORK / hashlib.sha256(PIN.read_bytes()).hexdigest()[:16]
    with file_lock(WORK / ".lock"):
        folder.mkdir(parents=True, exist_ok=True)
        for name, source, digest in FILES:
            path = folder / name
            if not path.is_file() or sha256(path) != values[digest]:
                download(source.format(**values) + name, path, values[digest])
    return folder


def install(folder: Path, output: Path) -> None:
    output.mkdir(parents=True, exist_ok=True)
    for source in [*(folder / name for name, _, _ in FILES), PIN]:
        copy = output / source.name
        if not copy.is_file() or not filecmp.cmp(source, copy):
            clone_or_copy(source, copy)


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output-dir", type=Path)
    parser.add_argument("--android-index", action="store_true", help="Include model lengths for Android's extracted copy")
    arguments = parser.parse_args()
    folder = fetch(pin())
    if arguments.output_dir:
        install(folder, arguments.output_dir)
        if arguments.android_index:
            sizes = "".join(f"{name}={(folder / name).stat().st_size}\n" for name, _, _ in FILES)
            (arguments.output_dir / "TalkModels.sizes").write_text(sizes, encoding="ascii")
    print(arguments.output_dir or folder)


if __name__ == "__main__":
    main()
