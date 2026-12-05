# Guia de Contribucion y Convenciones Git

## Flujo de Trabajo (Rust, desde la carpeta `rust\`)

1. Pruebas, formato y lint antes de cualquier commit:
   ```powershell
   cargo test --workspace --offline
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets --offline -- -D warnings
   ```
2. Ejecutar la app en modo desarrollo:
   ```powershell
   cargo run -p winopti-app --offline
   ```

La version anterior en Python (0.6.x) queda en la etiqueta `v0.6.10`.

## Convencion de Commits y Notas Git

Usar prefijos semanticos en espanol:
- `feat(modulo): descripcion breve`
- `fix(modulo): descripcion breve`
- `docs: descripcion breve`
- `build: descripcion breve`

Para dejar contexto tecnico auditable en el historial sin ensuciar el titulo del commit, adjuntar una nota Git:
```powershell
git notes add -m "Verificacion: cargo test --workspace OK; probado en Windows 11 Build 26200." HEAD
```
Para inspeccionar el historial con notas:
```powershell
git log --show-notes --oneline
```
