"""v0.6.10: ejecutor UNICO de PowerShell, amigable con antivirus (incidente Bitdefender 30/11/2026).

Bitdefender ATC marco a WinOptiAI como amenaza por su comportamiento. Patrones que los antivirus
asocian con malware y que la app ya NO usa:
- ``-EncodedCommand`` / ``-enc`` (comando en Base64 escondido en la linea de comandos).
- ``-ExecutionPolicy Bypass`` (saltarse la politica de scripts).
- ``-WindowStyle Hidden`` en procesos elevados.
- ``Add-Type`` con C# que llama funciones internas de Windows (ntdll) desde PowerShell.

Ahora el script viaja LEGIBLE en texto plano como argumento de ``-Command``, sin flags de evasion
(``powershell.exe -NoLogo -NoProfile -NonInteractive -Command <script legible>``).
"""

from __future__ import annotations

from dataclasses import dataclass
import subprocess

from .win32_bridge import IS_WINDOWS

# Flags que NUNCA deben aparecer en un comando de la app (lo verifican las pruebas).
FORBIDDEN_PS_FLAGS: tuple[str, ...] = (
    "-encodedcommand", "-enc ", "-executionpolicy bypass", "-windowstyle hidden", "add-type",
)


MAX_SCRIPT_CHARS = 24_000  # limite de linea de comandos de Windows: 32.767


@dataclass(slots=True)
class PsResult:
    returncode: int
    stdout: str
    stderr: str


def _check_script(script: str) -> None:
    low = (script or "").lower()
    for flag in FORBIDDEN_PS_FLAGS:
        if flag in low:
            raise ValueError(f"Patron no permitido en scripts de WinOptiAI: {flag.strip()}")


def run_ps(script: str, timeout: float = 60.0) -> PsResult:
    """Ejecuta un script de PowerShell legible. Nunca lanza excepciones de proceso."""
    if not IS_WINDOWS:
        return PsResult(-1, "", "Solo Windows")
    _check_script(script)
    full = "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8\n" + script.strip() + "\n"
    try:
        # El script va en texto plano como argumento de -Command (stdin descartaba los bloques de
        # varias lineas como try { ... }). Sin -EncodedCommand, sin Bypass, sin ventana oculta forzada.
        if len(full) > MAX_SCRIPT_CHARS:
            return PsResult(-4, "", "Script demasiado largo")
        res = subprocess.run(
            ["powershell.exe", "-NoLogo", "-NoProfile", "-NonInteractive", "-Command", full],
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=timeout,
            creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
        )
        return PsResult(res.returncode, res.stdout or "", res.stderr or "")
    except subprocess.TimeoutExpired:
        return PsResult(-2, "", "Tiempo agotado")
    except OSError as exc:
        return PsResult(-3, "", str(exc))


def ps_single_quote(text: str) -> str:
    """Literal de PowerShell entre comillas simples (sin expansion de variables)."""
    return "'" + (text or "").replace("'", "''") + "'"
