"""Drafting for Qwen4-35B-A3B in Mantissa, from Lumo (windows/src-tauri/src/mantissa.rs).

Lumo writes this file into its own data folder and runs it with Mantissa's Python, from Mantissa's folder: it changes
Mantissa's own config through Mantissa's own code (serve/models.py's save, as the Models page's Drafting does), so Lumo
and Mantissa always show the same drafter, and the windows each drafter takes stay Mantissa's to decide.

  set CONFIG DRAFT [DFLASH2]       Drafting: auto, dflash2, mtp or none.  DFLASH2: DFlash 2's folder found on this PC,
                                   named in the config first (kept switched off until DRAFT asks for it).
  download CONFIG MANIFEST FOLDER  DFlash 2's files (pinned to the manifest's revision, sha256-checked) into FOLDER,
                                   after a yes, then Drafting DFlash 2.  Runs in a window of its own.
"""
from __future__ import annotations

import hashlib
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path.cwd() / "serve"))
import models  # noqa: E402  (Mantissa's serve/models.py)


def name_dflash2(config: str, folder: str) -> None:
    """DFlash 2's folder named in the config, switched off ("dflash2_off", as the Models page keeps it), when the
    config names none on this PC: a folder it names that is gone is replaced."""
    cfg = models.read(Path(config))
    if not cfg:
        raise ValueError(f"{Path(config).name}: not a config Mantissa can read")
    if models.qwen_dflash2(cfg) is not None:
        return
    args = [str(a) for a in cfg.get("args") or []]
    for f in models.DFLASH2_FLAGS:
        args = models.drop_flag(args, f)
    cfg["args"] = [a for a in args if a != models.DRAFT_SWITCH]
    cfg["dflash2_off"] = ["--dflash2", str(folder)]
    models.write(Path(config), cfg)


def set_drafting(config: str, draft: str, folder: str = "") -> dict:
    if folder:
        name_dflash2(config, folder)
    return models.save(Path(config), {"draft": draft})


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def download(config: str, manifest: str, folder: str) -> int:
    man = json.loads(Path(manifest).read_text(encoding="utf-8-sig"))
    repo, revision, files = man["repo"], man["revision"], man["files"]
    out = Path(folder)
    gb = sum(v[0] for v in files.values()) / 1e9
    print(f"\n  DFlash 2, the drafter of Qwen4-35B-A3B, for Mantissa ({gb:.1f} GB)")
    print(f"  from huggingface.co/{repo}")
    print(f"  into {out}\n")
    ok = input("  Go ahead? [y/N] ").strip().lower()
    if ok not in ("y", "yes", "s", "si"):
        print("  Nothing downloaded.")
        return 1
    from huggingface_hub import hf_hub_download
    out.mkdir(parents=True, exist_ok=True)
    for name, (size, digest) in files.items():
        path = out / name
        if path.is_file() and path.stat().st_size == size and sha256(path) == digest:
            print(f"  {name}: already there")
            continue
        print(f"\n  {name}...")
        hf_hub_download(repo, name, revision=revision, local_dir=str(out))
        if sha256(path) != digest:
            path.unlink(missing_ok=True)
            print(f"  {name}: its sha256 isn't the published one, so it was removed. Try again later.")
            return 1
    set_drafting(config, "dflash2", str(out))
    print("\n  Done: Qwen4-35B-A3B drafts with DFlash 2 from its next start. Go back to Lumo.")
    return 0


def main(argv: list) -> int:
    if len(argv) >= 3 and argv[0] == "set":
        try:
            out = set_drafting(argv[1], argv[2], argv[3] if len(argv) > 3 else "")
        except (ValueError, OSError) as e:
            print(str(e), file=sys.stderr)
            return 1
        print(json.dumps(out))
        return 0
    if len(argv) == 4 and argv[0] == "download":
        try:
            code = download(argv[1], argv[2], argv[3])
        except Exception as e:  # (said in the window, which stays open)
            print(f"\n  It stopped: {e}")
            code = 1
        try:
            input("\n  Press Enter to close this window.")
        except EOFError:
            pass
        return code
    print(__doc__, file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
