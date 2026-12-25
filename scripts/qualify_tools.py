#!/usr/bin/env python3
"""Run the Assistant tools qualification on the models installed in the VoiceReader app.

Uses the app's own engine, models and Python sandbox, and changes none of them. The pinned hashes
come from the reports in docs/benchmarks/assistant-tools; the Rust test checks them again.
Eject the model in the app first, and install the engine, the Python tool and the models to test.

    python3 scripts/qualify_tools.py                 # every catalogue model that is installed
    python3 scripts/qualify_tools.py gemma-4-e2b     # only these
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from datetime import date
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
REPORTS = ROOT / "docs" / "benchmarks" / "assistant-tools"
MODELS = ["gemma-4-e2b", "gemma-4-e4b", "gemma-4-12b", "gemma-4-26b-a4b", "inkling-2-mini"]
PINNED_REPORT_DATE = "2026-12-24"


def default_assistant_dir() -> Path:
    if sys.platform == "win32":
        base = Path(os.environ["LOCALAPPDATA"])
    else:
        base = Path.home() / "Library" / "Application Support"
    return base / "com.voicereader.desktop" / "data" / "assistant"


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as file:
        while chunk := file.read(1024 * 1024):
            digest.update(chunk)
    return digest.hexdigest()


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("models", nargs="*", metavar="model", help=f"any of: {', '.join(MODELS)}")
    parser.add_argument("--assistant-dir", type=Path, default=default_assistant_dir())
    parser.add_argument("--report-dir", type=Path, default=REPORTS)
    args = parser.parse_args()
    if unknown := set(args.models) - set(MODELS):
        parser.error(f"unknown model: {', '.join(sorted(unknown))}")

    results: dict[str, str] = {}
    runs = []
    for model in args.models or MODELS:
        pin = json.loads((REPORTS / f"{PINNED_REPORT_DATE}-{model}.json").read_text(encoding="utf-8"))
        folder = args.assistant_dir / "models" / model / pin["model_revision"]
        weights = [path for path in folder.glob("*.gguf") if not path.name.startswith("mmproj")]
        if len(weights) == 1:
            runs.append((model, pin, weights[0]))
        else:
            results[model] = "NOT RUN: this version is not installed in the app"

    server_name = "llama-server.exe" if sys.platform == "win32" else "llama-server"
    if runs:
        build = runs[0][1]["server_build"]
        server = args.assistant_dir / "backend" / build / server_name
        sandbox = args.assistant_dir / "sandbox"
        if not server.is_file():
            sys.exit(f"The engine {build} is not installed: {server}")
        if not sandbox.is_dir():
            sys.exit(f"The Python tool is not installed: {sandbox}")
        server_hash = sha256(server)

    platform = {"win32": "windows", "darwin": "macos"}.get(sys.platform, sys.platform)
    with tempfile.TemporaryDirectory() as temp:
        for index, (model, pin, weights) in enumerate(runs):
            if index == 0:
                # A copy: the test and an open app would otherwise see each other as "busy".
                (Path(temp) / "root").mkdir()
                shutil.copytree(sandbox, Path(temp) / "root" / "sandbox")
            report = args.report_dir / f"{date.today()}-{platform}-{model}.json"
            env = {name: value for name, value in os.environ.items() if not name.startswith("VR_TOOLS_")}
            env |= {
                "VR_TOOLS_MODEL_ID": model,
                "VR_TOOLS_MODEL_PATH": str(weights),
                "VR_TOOLS_SERVER_BIN": str(server),
                "VR_TOOLS_SERVER_SHA256": server_hash,
                "VR_TOOLS_TEMPLATE_SHA256": pin["template_sha256"],
                "VR_TOOLS_SANDBOX_ROOT": str(Path(temp) / "root"),
                "VR_TOOLS_THINKING": "app-defaults",
                "VR_TOOLS_REPORT_PATH": str(report),
            }
            print(f"\n=== {model} ({index + 1}/{len(runs)})", flush=True)
            started = time.monotonic()
            command = ["cargo", "test", "--features", "build-base", "--lib", "pinned_models_qualify_for_tools"]
            code = subprocess.run([*command, "--", "--ignored", "--nocapture"], cwd=ROOT / "src-tauri", env=env).returncode
            verdict = "PASSED" if code == 0 else "FAILED"
            if report.is_file() and report.stat().st_mtime > time.time() - (time.monotonic() - started):
                data = json.loads(report.read_text(encoding="utf-8"))
                passed = sum(record["passed"] for record in data["records"])
                verdict = f"{'PASSED' if code == 0 and data['qualified'] else 'FAILED'} {passed}/{len(data['records'])}  {report}"
            results[model] = verdict

    print("\n=== Summary")
    for model, verdict in results.items():
        print(f"{model:18} {verdict}")
    return 0 if all(verdict.startswith("PASSED") for verdict in results.values()) else 1


if __name__ == "__main__":
    raise SystemExit(main())
