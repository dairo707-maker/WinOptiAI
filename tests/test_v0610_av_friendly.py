"""v0.6.10: WinOptiAI no usa patrones que los antivirus asocian con malware (incidente Bitdefender ATC 30/11/2026).

Estas pruebas impiden que vuelvan: PowerShell codificado/oculto/con Bypass, C# compilado desde
PowerShell, manipular instantaneas (vssadmin), puentes .cmd con taskkill, bajar la prioridad de disco
de otros programas y compactar memoria de cualquier proceso grande.
"""

from __future__ import annotations

import re
from pathlib import Path

import pytest

from winoptiai import get_base_dir

SRC = Path(get_base_dir()) / "src" / "winoptiai"


def _code_lines(text: str) -> list[str]:
    """Lineas de codigo sin comentarios ni docstrings simples (aproximado y suficiente)."""
    out = []
    in_doc = False
    for raw in text.splitlines():
        line = raw.strip()
        if line.startswith(('"""', "'''")):
            if not (len(line) > 3 and line.endswith(('"""', "'''")) and len(line) >= 6):
                in_doc = not in_doc
            continue
        if in_doc or line.startswith("#"):
            continue
        out.append(line.split("  #")[0])
    return out


FORBIDDEN_IN_CODE = [
    r"-EncodedCommand", r"ExecutionPolicy\W+Bypass", r"WindowStyle\W+Hidden", r"Add-Type -TypeDefinition",
    r"\bvssadmin\b", r"\btaskkill\b", r"DllImport\(", r"Set-MpPreference",
]


@pytest.mark.parametrize("pattern", FORBIDDEN_IN_CODE)
def test_no_malware_like_patterns_in_app_code(pattern):
    rx = re.compile(pattern, re.IGNORECASE)
    hits = []
    for py in SRC.rglob("*.py"):
        if py.name == "ps_runner.py":
            continue  # define la lista de patrones prohibidos
        for line in _code_lines(py.read_text(encoding="utf-8")):
            if rx.search(line):
                hits.append(f"{py.relative_to(SRC)}: {line[:90]}")
    assert not hits, "\n".join(hits)


def test_ps_runner_rejects_evasion_flags():
    from winoptiai.core.ps_runner import run_ps

    for bad in ("Add-Type -TypeDefinition 'x'", "powershell -EncodedCommand AAA", "-ExecutionPolicy Bypass"):
        with pytest.raises(ValueError):
            run_ps(bad)


def test_ps_runner_handles_multiline_blocks_and_quotes():
    import sys

    if sys.platform != "win32":
        pytest.skip("solo Windows")
    from winoptiai.core.ps_runner import run_ps

    res = run_ps('try {\n  $a = 1\n  [Console]::Out.Write("ok$a")\n} catch { "err" }')
    assert res.returncode == 0 and res.stdout == "ok1"


def test_standby_purge_never_spawns_hidden_powershell(monkeypatch):
    from winoptiai.core import win32_bridge as wb

    calls = []
    monkeypatch.setattr(wb, "is_user_admin", lambda: False)
    monkeypatch.setattr(wb, "run_elevated_command", lambda *a, **k: calls.append(a) or True)
    ok, msg = wb.purge_standby_memory_list(allow_uac=True)
    assert not ok and "Elevar Admin" in msg and calls == []


def test_io_priority_of_other_programs_is_never_lowered():
    from winoptiai.ai_optimizer.process_manager import apply_manual_process_io_priority

    ok, msg = apply_manual_process_io_priority(999_999, "chrome.exe", True)
    assert not ok and "antivirus" in msg


def test_ai_boost_trims_only_known_background_apps():
    from winoptiai.ai_optimizer.process_manager import TRIM_ELIGIBLE_NAMES, TRIM_MAX_PER_RUN

    assert "chrome.exe" in TRIM_ELIGIBLE_NAMES and "explorer.exe" not in TRIM_ELIGIBLE_NAMES
    assert "python.exe" not in TRIM_ELIGIBLE_NAMES and TRIM_MAX_PER_RUN <= 15


def test_restore_points_use_official_windows_panel(monkeypatch):
    from winoptiai.maintenance import drives

    item = next(i for i in drives.system_space_items() if i.key == "restore")
    assert "Proteccion del sistema" in item.action_label


def test_installer_uses_onedir_build_and_version_info():
    root = Path(get_base_dir())
    iss = (root / "packaging" / "installer.iss").read_text(encoding="utf-8")
    assert r"..\dist\WinOptiAI" in iss and "recursesubdirs" in iss
    assert "WinOptiAI-Portable.exe" not in iss.split("[Files]")[1].split("[Icons]")[0]
    build = (root / "scripts" / "build_exe.py").read_text(encoding="utf-8")
    assert '"--onedir"' in build and "--version-file" in build and "CompanyName" in build


def test_backup_snapshots_are_pruned(tmp_path):
    from winoptiai.core.safety_guard import PreOpBackupManager

    mgr = PreOpBackupManager(tmp_path)
    for i in range(25):
        (mgr.backups_dir / f"20261130_1400{i:02d}_ai_boost").mkdir()
    (mgr.backups_dir / "20261130_150000_limpieza_temporales").mkdir()
    removed = mgr.prune_operation_snapshots("ai_boost", keep=20)
    left = [d.name for d in mgr.backups_dir.iterdir()]
    assert removed == 5 and sum(1 for n in left if n.endswith("_ai_boost")) == 20
    assert "20261130_150000_limpieza_temporales" in left


def test_installer_never_kills_processes_or_hides_consoles():
    """v0.6.11: el instalador ya no ejecuta taskkill/tasklist en consolas ocultas."""
    iss = (Path(get_base_dir()) / "packaging" / "installer.iss").read_text(encoding="utf-8")
    code = iss.split("[Code]")[1]
    pascal = re.sub(r"\{.*?\}", "", code, flags=re.DOTALL)  # quita los comentarios { ... }
    for forbidden in ("taskkill", "tasklist", "SW_HIDE", "cmd.exe", "powershell", "Exec("):
        assert forbidden.lower() not in pascal.lower(), forbidden


def test_installer_mutex_matches_single_instance_key():
    """El mutex que revisa Inno es el mismo que crea core/single_instance.py."""
    from winoptiai.core.single_instance import instance_key

    iss = (Path(get_base_dir()) / "packaging" / "installer.iss").read_text(encoding="utf-8")
    assert r"'Local\WinOptiAI-' + Copy(GetSHA1OfString(Utf8Encode('WinOptiAI|' + UserName)), 1, 12)" in iss
    assert "GetEnv('USERNAME')" in iss
    key = instance_key()
    assert key.startswith("WinOptiAI-") and len(key) == len("WinOptiAI-") + 12
