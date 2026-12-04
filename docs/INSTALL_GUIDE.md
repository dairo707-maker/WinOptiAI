# Guía de instalación — WinOptiAI

Esta guía explica cómo descargar WinOptiAI, comprobar que el archivo es el oficial, instalarlo paso a paso en Windows 11 y desinstalarlo sin dejar restos.

---

## 1. Qué descargar

En la sección **Releases** de GitHub (`github.com/dairo707-maker/WinOptiAI/releases/latest`) hay tres archivos:

1. **`WinOptiAI-Setup.exe` (recomendado):** instalador de Windows con asistente paso a paso, accesos directos, actualizaciones desde la propia app y desinstalador oficial.
2. **`WinOptiAI-Portable.exe`:** la misma aplicación en un solo archivo, para usarla sin instalar (por ejemplo, desde una memoria USB). No desempaca nada en la carpeta temporal.
3. **`SHA256SUMS.txt`:** las huellas SHA-256 de los dos ejecutables, para comprobar que no fueron alterados.

Requisitos: Windows 11 de 64 bits. No necesita instalar nada más (ni Python ni el paquete Visual C++ de Microsoft).

---

## 2. Comprobar que el archivo es el oficial (recomendado)

En PowerShell, dentro de la carpeta donde descargó los archivos:

```powershell
Get-FileHash .\WinOptiAI-Setup.exe -Algorithm SHA256
Get-Content .\SHA256SUMS.txt
```

Las dos huellas deben ser idénticas. El actualizador de la app hace esta misma comprobación por su cuenta y no instala nada si no coinciden.

> **Aviso de Windows SmartScreen ("Windows protegió su PC", editor desconocido):**
> WinOptiAI es de código abierto y todavía no tiene certificado de firma de código, por eso Windows puede mostrar este aviso la primera vez.
> 1. Compruebe la huella SHA-256 como se indica arriba.
> 2. Haga clic en **Más información** y luego en **Ejecutar de todas formas** (o en PowerShell: `Unblock-File .\WinOptiAI-Setup.exe`).

---

## 3. Instalación paso a paso (`WinOptiAI-Setup.exe`)

### Paso 1: Idioma y alcance
Elija el idioma del asistente (español, inglés o portugués) y cómo instalar:
- **Solo para mí (recomendado):** instala en `%LOCALAPPDATA%\Programs\WinOptiAI` sin pedir permisos de administrador.
- **Para todos los usuarios:** instala en `C:\Program Files\WinOptiAI` y Windows pide confirmación (UAC).

### Paso 2: Licencia
Lea la licencia de código abierto **MIT**, marque **Acepto el acuerdo** y pulse **Siguiente**.

### Paso 3: Carpeta de destino
El asistente propone la carpeta según el alcance elegido. Para usar otra (por ejemplo `D:\Herramientas\WinOptiAI`), pulse **Examinar...**, elija la carpeta y pulse **Siguiente**.

### Paso 4: Carpeta del Menú Inicio
Confirme el nombre (`WinOptiAI`) o marque *No crear una carpeta en el Menú Inicio* y pulse **Siguiente**.

### Paso 5: Tareas adicionales
- **Crear un acceso directo en el Escritorio**
- **Crear acceso directo en el Menú Inicio**
- **Iniciar WinOptiAI minimizado en la bandeja al arrancar Windows** *(opcional, desmarcado por defecto)*

### Paso 6: Instalar y terminar
Pulse **Instalar**. Al terminar, deje marcada **Ejecutar WinOptiAI ahora** y pulse **Finalizar**. La primera vez se abre el recorrido guiado de 8 pasos.

Si actualiza desde una versión anterior con WinOptiAI abierta, el instalador la cierra de forma ordenada, la actualiza y la vuelve a abrir. La configuración, el historial y la Bóveda de Cuarentena se conservan. Después de actualizar, la app muestra una vez las **Novedades** de la versión.

Si creó la carpeta del Menú Inicio, allí quedan también **Novedades de WinOptiAI** y esta **Guía de instalación**.

---

## 4. Desinstalación limpia

1. Abra **Configuración** de Windows, entre en **Aplicaciones** y luego en **Aplicaciones instaladas** (o use *Desinstalar WinOptiAI* en el Menú Inicio).
2. Busque **WinOptiAI** y pulse **Desinstalar**.
3. La configuración, el historial y la Bóveda de Cuarentena quedan en `%LOCALAPPDATA%\WinOptiAI` por si vuelve a instalar. Si quiere borrarlos, restaure primero de la Bóveda cualquier archivo que necesite y luego elimine esa carpeta a mano.
