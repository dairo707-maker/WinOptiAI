//! Ayudas al pasar el mouse (decision del propietario, v1.0.0).
//!
//! Cada boton explica en una o dos frases sencillas que hace y si se puede deshacer. Las ayudas se
//! buscan por el texto del boton: `trodai_button` y [`crate::widgets::button`] las ponen solas, y
//! los botones con texto traducido o ambiguo ("Ver", "Abrir", "X") usan [`attach`] con una clave
//! propia. La clave ignora mayusculas, tildes, numeros y signos: "Actualizar Seguras (5)" y
//! "Actualizar seguras" encuentran la misma ayuda.

use egui::Response;

/// Ayudas por texto exacto (clave ya normalizada con [`help_key`]).
const EXACT: &[(&str, &str)] = &[
    // Barra superior, barra lateral y Resumen
    ("ai boost", AI_BOOST),
    ("ai boost ram ecoqos", AI_BOOST),
    ("boost", AI_BOOST),
    ("enfriar", "Activa el perfil Frío / Silencioso: el procesador trabaja más suave, se calienta menos y el ventilador hace menos ruido. Pulsa otra vez para volver al perfil que tenías."),
    ("enfriar on", "El perfil Frío / Silencioso está activo. Pulsa para volver al perfil de energía que tenías antes."),
    ("modo enfoque", "Da prioridad a lo que estás haciendo: baja la prioridad de los demás programas, evita que el equipo se suspenda y usa el perfil de máximo rendimiento. Pulsa otra vez para dejar todo como estaba."),
    ("enfoque on", FOCUS_ON),
    ("modo enfoque activo", FOCUS_ON),
    ("guia de la vista", GUIDE_TOGGLE),
    ("ver que mejora", GUIDE_TOGGLE),
    ("ocultar", GUIDE_TOGGLE),
    ("elevar", "Vuelve a abrir WinOptiAI con permisos de administrador (Windows te pedirá permiso). Casi nunca hace falta: las acciones que lo necesitan lo piden solas."),
    ("tour", "Recorrido guiado de 8 pasos por la app. El último hace una prueba rápida del equipo; no cambia nada."),
    ("acerca de", "Versión instalada, buscar actualizaciones de WinOptiAI y ver las novedades de cada versión."),
    ("avisos", "Abre el Centro de avisos: mensajes de la app y las tareas en marcha o en espera, con su avance."),
    ("idioma", "Cambia el idioma de los menús principales: español, inglés o portugués."),
    ("tema", "Cambia entre modo oscuro y modo claro."),
    ("tareas en segundo plano", "Lo que la app está haciendo ahora, con su avance. Haz clic para ver todas las tareas y cancelarlas en el Centro de avisos."),
    ("ram", "Memoria RAM del equipo. Si queda poca libre, la Guardia SRE la alivia sola; en Procesos ves qué programas la usan."),
    ("disco c", "Espacio libre en el disco C:. En Almacenamiento puedes liberar espacio sin riesgo."),
    ("cpu gpu", "Uso del procesador, su velocidad actual y la tarjeta gráfica."),
    ("sre auto red", "Guardia SRE: vigila la memoria y la alivia sola cuando baja del umbral. Abajo ves el uso de la red (recibido y enviado)."),
    ("historial y graficas", "Gráficas de los últimos 7 días de memoria, procesador, disco y temperatura (un punto por minuto)."),
    ("espacio liberado", "Cuánto espacio recuperó la app cada día."),
    ("registro", "Historial de lo que hizo la app: qué, cuándo y con qué resultado."),
    ("disco commit", CHART_BAND),
    ("disco virtual", CHART_BAND),
    ("cpu", CHART_BAND),
    ("copiar fila", "Copia al portapapeles el texto de esta fila."),
    ("copiar filas", "Copia al portapapeles el texto de las filas elegidas."),
    // Aplicaciones
    ("escanear aplicaciones", "Lee los programas instalados y consulta en winget si hay versiones nuevas. Solo consulta: no instala nada."),
    ("buscar actualizaciones", "Pregunta a winget qué programas tienen una versión más nueva. Solo consulta: no instala nada."),
    ("actualizar app", UPGRADE_ONE),
    ("actualizar ahora", UPGRADE_ONE),
    ("actualizar seleccionadas", "Actualiza una por una las apps elegidas con winget. Antes te avisa de cambios de versión grandes y de apps abiertas; no se puede deshacer desde aquí."),
    ("actualizar seguras", "Actualiza en lote solo las apps sin riesgo; deja fuera entornos de programación, componentes compartidos y cambios de versión grandes. Antes te muestra la lista y pide confirmación."),
    ("confirmar actualizacion", "Empieza a actualizar las apps de la lista, una por una. Ciérralas antes; no se puede deshacer desde aquí."),
    ("cancelar lote", "Detiene el lote al terminar la app que se está actualizando; esa sigue hasta el final para no dañar su instalación."),
    ("desinstalar", "Abre el desinstalador oficial de la app elegida. Al terminar te muestra los restos que quedaron para que decidas si van a Cuarentena. Desinstalar no se puede deshacer."),
    ("confirmar desinstalacion", "Abre ahora el desinstalador oficial de la app. Desinstalar no se puede deshacer."),
    ("todas", "Muestra todo, sin filtro."),
    ("con actualizacion", "Muestra solo las apps que tienen una versión nueva."),
    ("sin uso d", "Muestra las apps que no abres hace más de 30 días, según Windows: buenas candidatas para desinstalar."),
    ("protegidas", "Muestra las apps protegidas: componentes que otros programas necesitan (Visual C++, .NET, controladores). La app nunca las desinstala."),
    ("actualizar admin uac", "Actualiza la app con permisos de administrador (Windows pedirá permiso). Úsalo si la actualización normal falló por permisos."),
    ("actualizar modo interactivo", "Abre el instalador de la app en su propia ventana para que respondas sus preguntas, como aceptar la licencia. Úsalo si la actualización silenciosa falló."),
    ("informacion del paquete", "Muestra la versión, el editor, la página oficial y la carpeta de la app."),
    ("abrir sitio oficial", "Abre la página oficial de la app en tu navegador."),
    ("ver carpeta en explorador", "Abre la carpeta donde está instalada la app."),
    ("copiar nombre e id", COPY_APP_ID),
    ("copiar nombres e id", COPY_APP_ID),
    ("ver restos", "Abre en el Explorador la carpeta de restos elegida."),
    ("mover a cuarentena", TO_QUARANTINE),
    ("mover seleccionados a cuarentena", TO_QUARANTINE),
    ("enviar a cuarentena", TO_QUARANTINE),
    ("conservar", "Deja esos restos donde están, sin tocarlos."),
    // Procesos
    ("purgar standby admin", "Vacía la memoria en espera de Windows (caché) para tener más RAM libre al momento. Solo funciona si WinOptiAI se abrió como administrador; Windows la vuelve a llenar con el uso."),
    ("aplicar ecoqos", ECO_ON),
    ("aplicar ecoqos sel", ECO_ON),
    ("activar ecoqos", ECO_ON),
    ("activar ecoqos eficiencia", ECO_ON),
    ("quitar ecoqos", ECO_OFF),
    ("quitar ecoqos sel", ECO_OFF),
    ("actualizar", "Vuelve a leer la lista para mostrar los datos al día."),
    ("apps en segundo plano", "Tus programas que siguen abiertos sin ventana y consumen memoria o procesador."),
    ("workers ia huerfanos mcp", "Procesos auxiliares de herramientas de IA que quedaron abiertos sin su programa principal."),
    ("cerrar seleccionado", CLOSE_APPS),
    ("cerrar seleccionadas", CLOSE_APPS),
    ("cerrar app", CLOSE_APPS),
    ("cerrar apps", CLOSE_APPS),
    ("buscar apps do plano", "Busca programas tuyos que siguen abiertos sin ventana. Solo consulta: no cierra nada."),
    ("finalizar worker sel", END_WORKERS),
    ("finalizar workers", END_WORKERS),
    ("finalizar worker", END_WORKERS),
    ("buscar workers mcp", "Busca procesos auxiliares de herramientas de IA que quedaron abiertos sin su programa. Solo consulta."),
    ("huerfanos y colgados", "Procesos sin ventana ni padre vivo, ventanas que no responden y restos de instaladores. Puedes revisarlos y cerrarlos con confirmación."),
    ("buscar huerfanos", "Busca procesos huérfanos, ventanas colgadas y restos de instaladores. Solo consulta: no cierra nada."),
    ("finalizar arbol sel", "Cierra el proceso elegido y todos sus procesos hijos, con confirmación previa. No toca programas protegidos ni agentes de IA."),
    ("finalizar arboles", "Cierra los árboles de los procesos elegidos, con confirmación previa. No toca programas protegidos ni agentes de IA."),
    ("finalizar arbol", "Cierra el proceso elegido y todos sus procesos hijos, con confirmación previa. No toca programas protegidos ni agentes de IA."),
    ("confirmar cierre", "Cierra ahora los programas de la lista. Lo que no esté guardado se pierde."),
    ("copiar pid y nombre", COPY_PID),
    ("copiar pid y nombres", COPY_PID),
    // Termica / BIOS
    ("auditar hardware y bios", "Revisa la BIOS, el TPM, BitLocker, el arranque seguro y la salud de los discos. Solo lee: no cambia nada."),
    ("buscar drivers firmware", "Pregunta a Windows Update si hay controladores o BIOS opcionales para tu equipo. Solo consulta: no instala nada."),
    ("perfiles termicos y auditoria bios", "Perfiles de energía y la revisión del hardware y la BIOS."),
    ("drivers y firmware windows update", "Controladores y BIOS que Windows Update ofrece para tu equipo."),
    ("restaurar fabrica", "Devuelve los planes de energía de Windows a los de fábrica. Los planes personalizados se borran y eso no se puede deshacer."),
    ("refrescar powercfg", "Vuelve a leer el plan de energía que Windows tiene activo."),
    ("aplicar perfil", "Aplica este perfil de energía; antes guarda un respaldo de la configuración actual. Puedes cambiar a otro perfil cuando quieras."),
    ("perfil activo", "Este es el perfil de energía en uso."),
    ("aplicando", "Aplicando el perfil; espera unos segundos."),
    ("ejecutar acciones seleccionadas", RUN_ACTIONS),
    ("ejecutar acciones", RUN_ACTIONS),
    ("ejecutar accion seleccionada", RUN_ACTIONS),
    ("aplicar frio silencioso", "Activa el perfil Frío / Silencioso: menos calor y ruido a cambio de algo de velocidad. Puedes volver al perfil anterior cuando quieras."),
    ("ejecutar chkdsk c scan", "Revisa el disco C: en busca de errores sin reiniciar. Pide permiso de administrador; no borra tus archivos."),
    ("optimizar trim en c", "Avisa al SSD qué espacio está libre para que siga rápido (TRIM). Pide permiso de administrador; no borra archivos."),
    ("abrir proteccion del sistema", "Abre la ventana de Windows de Protección del sistema, donde se crean los puntos de restauración."),
    ("abrir seguridad windows update", "Abre Seguridad de Windows o Windows Update para revisar el aviso."),
    ("abrir bateria y energia", "Abre la configuración de batería y energía de Windows."),
    ("abrir opciones de energia", "Abre las opciones de energía de Windows."),
    ("actualizar intel gpu", "Abre la página oficial de Intel que detecta y ofrece el controlador gráfico más nuevo. No instala nada por sí sola."),
    ("abrir windows update", "Abre Windows Update para buscar actualizaciones de Windows, controladores y BIOS."),
    ("desactivar inicio rapido uac", "Apaga el inicio rápido de Windows para que el apagado sea completo; ayuda si el equipo arranca con fallas. Pide permiso; se puede volver a activar."),
    ("desactivar hibernacion uac", "Apaga la hibernación y libera el archivo hiberfil.sys, que ocupa varios GB. Pide permiso; se puede reactivar."),
    ("reactivar hibernacion uac", "Vuelve a activar la hibernación. Pide permiso de administrador."),
    ("limpiar componentes uac", "Quita versiones viejas de componentes de Windows (WinSxS) con DISM. Pide permiso y no se puede deshacer, pero no toca tus programas ni tus archivos."),
    ("reparar imagen dism sfc", "Revisa y repara archivos de Windows dañados con DISM y SFC. Pide permiso y tarda varios minutos."),
    ("reiniciar a uefi bios", "Reinicia el equipo y entra directo a la BIOS (UEFI); antes pide confirmación. Guarda tu trabajo."),
    ("confirmar reinicio uefi", "Reinicia ahora y entra a la BIOS. Lo que no esté guardado se pierde."),
    ("abrir actualizaciones opcionales de windows", "Abre Windows Update en Actualizaciones opcionales, donde Windows ofrece controladores y BIOS para tu equipo."),
    ("copiar diagnosticos", COPY_DIAG),
    ("copiar diagnostico", COPY_DIAG),
    ("copiar nombres", COPY_DRIVER),
    ("copiar nombre del driver", COPY_DRIVER),
    // Almacenamiento
    ("ver su contenido", "Muestra en el panel lo que hay dentro de esta carpeta."),
    ("entrar", "Baja un nivel en el mapa y muestra las subcarpetas de esta carpeta."),
    ("ver sus archivos al lado", "Muestra en el panel derecho los archivos de esta carpeta."),
    ("abrir con su programa", "Abre el archivo con el programa que Windows tiene para ese tipo de archivo."),
    ("buscar duplicados aqui", "Va a Duplicados y busca copias idénticas solo dentro de esta carpeta. Solo analiza: no mueve nada."),
    ("analizar esta carpeta en el mapa", "Vuelve a armar el Mapa de Disco con esta carpeta como punto de partida. Solo analiza: no mueve nada."),
    ("buscar residuos aqui", "Va a Residuos y busca restos de programas y entornos inactivos solo dentro de esta carpeta. Solo analiza: no mueve nada."),
    ("mover carpeta a cuarentena", "Mueve la carpeta completa a la Bóveda de Cuarentena. Puedes deshacerlo con el aviso que aparece o restaurarla desde la pestaña Cuarentena."),
    ("temporales", "Archivos temporales que Windows y los programas ya no necesitan."),
    ("duplicados blake", "Copias idénticas de tus archivos personales; nunca busca en carpetas de programas."),
    ("mapa de disco", "Qué carpetas y tipos de archivo ocupan más espacio."),
    ("residuos", "Restos que dejaron programas ya desinstalados."),
    ("onedrive local", "Archivos de OneDrive guardados en este equipo que pueden quedar solo en la nube."),
    ("cuarentena", "Lo que la app movió para liberar espacio: puedes restaurarlo o borrarlo para siempre."),
    ("analizar temporales", "Busca archivos temporales que se pueden quitar sin riesgo. Solo cuenta: no borra nada."),
    ("buscar duplicados", "Busca copias idénticas en la carpeta elegida comparando su contenido. Solo busca: no mueve nada."),
    ("analizar espacio", "Mide qué carpetas y archivos ocupan más en la carpeta elegida. Solo lee."),
    ("detectar residuos", "Busca carpetas que dejaron programas ya desinstalados. Solo busca: no mueve nada."),
    ("escanear onedrive", "Busca archivos de OneDrive que ocupan espacio en este equipo. Solo lee; nunca descarga nada de la nube."),
    ("actualizar boveda", "Vuelve a leer la lista de la Cuarentena."),
    ("limpiar seleccionados", "Quita los temporales elegidos; los que están en uso se saltan. Si «Respaldar en Cuarentena» está marcado, puedes restaurarlos durante 30 días."),
    ("respaldar en cuarentena d", "Si está marcado, los temporales que limpies quedan 30 días en la Cuarentena y puedes devolverlos. Si lo quitas, se borran para siempre."),
    ("sel seguros", "Marca solo las categorías de temporales que se pueden quitar sin riesgo."),
    ("deseleccionar", "Quita todas las marcas."),
    ("ver en explorador", SHOW_IN_EXPLORER),
    ("mostrar en explorador", SHOW_IN_EXPLORER),
    ("descargas", "Analiza tu carpeta Descargas."),
    ("documentos", "Analiza tu carpeta Documentos."),
    ("perfil", "Analiza tu carpeta de usuario completa, sin carpetas de programas."),
    ("elegir carpeta", "Elige otra carpeta para analizar."),
    ("tamano minimo kb", "Solo se comparan archivos de este tamaño o más, en KB. Arrastra o escribe un número."),
    ("proteger programas y carpetas copiadas", "Deja fuera las carpetas de programas y las carpetas copiadas enteras, para no romper nada. Conviene dejarlo marcado."),
    ("regla de autolimpiar", "Elige qué copia se queda en cada grupo cuando usas Autolimpiar; las demás van a la Cuarentena."),
    ("conservar mas antiguo", "En cada grupo se queda la copia más antigua; las demás van a la Cuarentena."),
    ("conservar mas reciente", "En cada grupo se queda la copia más nueva; las demás van a la Cuarentena."),
    ("conservar ruta mas corta", "En cada grupo se queda la copia con la ubicación más corta; las demás van a la Cuarentena."),
    ("conservar fuera de descargas", "En cada grupo se queda una copia que no esté en Descargas; las demás van a la Cuarentena."),
    ("conservar esta copia", "Marca esta copia como la que se queda; las demás del grupo pueden ir a la Cuarentena."),
    ("autolimpiar", AUTOCLEAN),
    ("autolimpiar grupos", AUTOCLEAN),
    ("autolimpiar seleccionados", AUTOCLEAN),
    ("autolimpiar seleccionados grupos", AUTOCLEAN),
    ("hardlink ntfs", "Deja una sola copia real en el disco y convierte las demás en accesos a ella (hardlink NTFS). Ahorra espacio sin quitar ningún archivo, pero si editas uno cambian todos."),
    ("cuarentena copias", "Mueve a la Cuarentena las copias sobrantes elegidas; siempre queda una. Puedes restaurarlas durante 30 días."),
    ("treemap", "Mapa de rectángulos: cuanto más grande, más espacio ocupa. Clic para entrar en una carpeta y doble clic para abrirla en el Explorador."),
    ("formatos", "Espacio que ocupa cada tipo de archivo: imágenes, video, documentos y más."),
    ("top pesados", "Los 100 archivos más grandes de la carpeta analizada."),
    ("vista previa", "Muestra una vista previa del archivo dentro de WinOptiAI, sin abrir otro programa."),
    ("perfil appdata", "Busca restos de programas en tu perfil y en AppData."),
    ("inactivos dias", "Solo se proponen restos que nadie ha modificado en al menos estos días."),
    ("tamano minimo mb", "Solo se proponen archivos de este tamaño o más, en MB. Arrastra o escribe un número."),
    ("dias sin uso", "Solo se proponen archivos que no se han modificado en al menos estos días."),
    ("proteger git venv", "Deja fuera las carpetas de proyectos de código (con .git o .venv), para que sigan completas en este equipo."),
    ("liberar espacio local u p", "Deja los archivos elegidos solo en la nube de OneDrive para liberar espacio en este equipo. Siguen en tu OneDrive y se descargan de nuevo al abrirlos."),
    ("restaurar seleccionado", RESTORE),
    ("restaurar seleccionados", RESTORE),
    ("restaurar al origen", RESTORE),
    ("purgar basura d", "Borra para siempre los temporales que llevan más de 30 días en la Cuarentena. No se puede deshacer."),
    ("vaciar boveda", "Borra para siempre todo lo que hay en la Cuarentena; antes pide confirmación. No se puede deshacer."),
    ("eliminar definitivamente", "Borra para siempre lo elegido de la Cuarentena; antes pide confirmación. No se puede deshacer."),
    ("confirmar borrado", "Borra ahora para siempre lo elegido. No se puede deshacer."),
    ("marcar", "Marca los elementos elegidos para incluirlos en la acción."),
    ("desmarcar", "Quita la marca de los elementos elegidos."),
    ("copiar rutas", COPY_PATHS),
    ("copiar ruta", COPY_PATHS),
    ("deshacer", "Devuelve a su lugar lo que acabas de mover a la Cuarentena."),
    ("cerrar aviso", "Cierra este aviso."),
    ("quitar de la cola", "Saca esta tarea de la fila antes de que empiece."),
    ("cancelar tarea", "Pide a la tarea que se detenga en un punto seguro. Lo que ya hizo queda hecho."),
    ("cancelar", "Cierra sin hacer cambios."),
    ("cerrar", "Cierra esta ventana."),
    ("subir", "Vuelve a la carpeta de arriba."),
    ("volver a esta carpeta", "Vuelve a esta carpeta."),
    // Vista previa
    ("ver pdf", "Abre el PDF página por página dentro de WinOptiAI, sin abrir otro programa."),
    ("ver en grande", "Muestra la imagen en grande dentro de WinOptiAI."),
    ("ver texto completo", "Muestra el texto completo (hasta 256 KB) dentro de WinOptiAI."),
    ("abrir con app predeterminada", "Abre el archivo con el programa que Windows usa para este tipo de archivo."),
    ("anterior", "Va a la página anterior."),
    ("siguiente", "Va a la página siguiente."),
    // Inicio
    ("analizar inicio", "Lee los programas, tareas y servicios que arrancan con Windows y sugiere cuáles pausar. Solo lee."),
    ("aplicar sugerencias seguras", "Evita que arranquen con Windows los programas que la app marca como seguros de pausar. No los desinstala; puedes reactivarlos cuando quieras."),
    ("desactivar", STARTUP_OFF),
    ("desactivar seleccionadas", STARTUP_OFF),
    ("desactivar inicio", STARTUP_OFF),
    ("reactivar", STARTUP_ON),
    ("reactivar seleccionadas", STARTUP_ON),
    ("reactivar inicio", STARTUP_ON),
    ("run carpetas", "Programas que arrancan desde el Registro (Run) o desde la carpeta Inicio."),
    ("tareas", "Tareas programadas que se ejecutan al iniciar sesión."),
    ("servicios", "Servicios de Windows y de programas que arrancan solos."),
    ("solo activas", "Muestra solo lo que hoy arranca con Windows."),
    ("copiar comando", "Copia al portapapeles el comando que se ejecuta al iniciar."),
    // Mantenimiento
    ("registro roto", "Entradas del Registro que apuntan a programas que ya no existen."),
    ("unidades y discos", "Salud de tus discos y su optimización: TRIM en SSD o desfragmentar en HDD."),
    ("espacio de windows", "Ajustes que liberan espacio reservado por Windows; cada uno explica su efecto antes de aplicarse."),
    ("respaldos reg", "Copias del Registro que la app guardó antes de limpiar. Desde aquí se restauran."),
    ("escanear registro", "Busca entradas rotas en el Registro, como programas desinstalados o accesos que ya no existen. Solo lee."),
    ("revisar unidades", "Lee la salud, el desgaste y la temperatura de tus discos. Solo lee."),
    ("refrescar respaldos", "Vuelve a leer la lista de copias .reg guardadas."),
    ("respaldar reg y limpiar", REG_CLEAN),
    ("respaldar y limpiar", REG_CLEAN),
    ("seleccionar hkcu", "Marca solo las entradas de tu usuario, que no necesitan permisos de administrador."),
    ("seleccionar todo", "Marca todas las entradas de la lista."),
    ("limpiar hklm uac", "Limpia las entradas del equipo (HKLM) con permiso de administrador, con copia .reg previa. Se pueden restaurar."),
    ("copiar claves", COPY_KEY),
    ("copiar clave", COPY_KEY),
    ("optimizar unidad uac", OPTIMIZE_DRIVE),
    ("optimizar seleccionadas", OPTIMIZE_DRIVE),
    ("optimizar uac", OPTIMIZE_DRIVE),
    ("restaurar respaldo reg uac", REG_RESTORE),
    ("restaurar reg uac", REG_RESTORE),
    ("restaurar seleccionados uac", REG_RESTORE),
    ("abrir carpeta", "Abre la carpeta donde se guardan las copias .reg."),
    // Centro de avisos
    ("marcar leidos", "Marca todos los avisos como leídos."),
    ("limpiar", "Borra todos los avisos de la lista. Las tareas en marcha no se tocan."),
    ("quitar aviso", "Quita este aviso de la lista."),
    ("abrir aviso", "Abre la pestaña relacionada con este aviso."),
    // Widget flotante
    ("abrir winoptiai", "Abre la ventana principal de WinOptiAI."),
    ("ocultar widget solo reloj", "Deja el widget flotante solo con la hora."),
    ("salir de winoptiai", "Cierra WinOptiAI por completo, también el icono de la bandeja. Las tareas en marcha se detienen en un punto seguro."),
    // Acerca de, Novedades y Tour
    ("buscar actualizaciones de winoptiai", "Busca en GitHub si hay una versión nueva de WinOptiAI. Solo consulta."),
    ("descargar e instalar", "Descarga la versión nueva, comprueba su huella SHA-256 y la instala. WinOptiAI se cierra y se vuelve a abrir sola."),
    ("novedades", "Muestra las notas de cada versión en formato de lectura."),
    ("informe de fallos", "Muestra los últimos fallos y errores que anotó la app, sin tu nombre de usuario ni el del equipo, para copiarlos o enviarlos. Nada se envía solo."),
    ("copiar informe", "Copia el informe para pegarlo donde quieras. También queda guardado en la carpeta reports de WinOptiAI."),
    ("reportar", "Abre un informe de este error, sin tu nombre de usuario ni el del equipo, para copiarlo o enviarlo al autor. Nada se envía solo."),
    ("descargar desde github", "Abre en el navegador la página de la última versión en GitHub, por si la descarga desde la app no funciona. Bajas e instalas WinOptiAI-Setup.exe tú mismo."),
    ("enviar por correo", "Abre un borrador de correo con el informe para el autor de WinOptiAI. Lo revisas y decides si lo envías; nada se envía solo."),
    ("enviar por github", "Abre en GitHub un reporte con el informe ya escrito. Necesitas una cuenta de GitHub y nada se publica sin que lo confirmes."),
    ("github", "Abre la página del proyecto en GitHub."),
    ("ver todas en github", "Abre en GitHub las notas de todas las versiones."),
    ("desde tu version anterior", "Muestra todo lo nuevo desde la versión que tenías antes."),
    ("notas de esta version", "Muestra las notas de esta versión."),
    ("version de las notas", "Elige de qué versión quieres leer las notas."),
    ("paso anterior", "Vuelve al paso anterior del recorrido."),
    ("paso siguiente", "Pasa al siguiente paso del recorrido."),
    ("finalizar recorrido", "Termina el recorrido. Puedes repetirlo con el botón Tour."),
    ("prueba rapida", QUICK_CHECK),
    ("repetir prueba", QUICK_CHECK),
    // Configuracion
    ("configuracion", "Abre la configuración: actualizaciones, inicio con Windows, Guardia SRE y alertas, tema, idioma y animaciones."),
    ("actualizaciones", "Versión instalada, búsqueda automática de versiones nuevas de WinOptiAI y un botón para buscar ahora."),
    ("inicio y bandeja", "Si WinOptiAI abre al iniciar Windows, si abre junto al reloj sin ventana y si muestra el widget flotante al cerrar."),
    ("guardia y alertas", "Alivio automático de memoria, modo eficiencia, alerta de disco casi lleno y Vigía diario."),
    ("apariencia", "Tema claro u oscuro, idioma y animaciones de la app."),
    ("buscar actualizaciones solas", "Al abrir la app y cada 12 horas consulta en GitHub si hay una versión nueva y te avisa. Nunca descarga ni instala sola."),
    ("buscar ahora", "Abre Acerca de y consulta ya en GitHub si hay una versión nueva de WinOptiAI. Solo consulta."),
    ("abrir winoptiai al iniciar windows", "Hace que WinOptiAI se abra solo al entrar a Windows. No pide permisos de administrador; desmárcalo para quitarlo."),
    ("abrir en la bandeja al iniciar windows", "Al entrar a Windows la app abre junto al reloj, sin mostrar su ventana. La abres con un clic en su icono."),
    ("mostrar el widget flotante", "Al cerrar la ventana con la X aparece un widget pequeño con la memoria, el procesador y el disco. La app sigue junto al reloj."),
    ("alivio automatico de memoria ram", "Si la memoria libre se queda bajo el umbral unos minutos, pone en modo eficiencia los programas de segundo plano. No cierra nada."),
    ("umbral de ram libre", "Cuánta memoria libre debe quedar para que actúe el alivio automático. Se guarda al soltar el control."),
    ("usar recomendado", "Pone el umbral recomendado para la memoria de este equipo."),
    ("modo eficiencia para programas de segundo plano", "Deja que AI Boost y el alivio automático pongan en modo eficiencia (EcoQoS) los programas que no usas: gastan menos energía. No cierra nada."),
    ("alerta de disco casi lleno", "Te avisa, como mucho una vez al día, si en C: quedan menos GB libres que este número. En 0 no avisa."),
    ("vigia diario", "A las horas elegidas revisa si hay programas por actualizar y temporales para limpiar, y te avisa. No cambia nada."),
    ("horario del vigia", "Marca o desmarca esta hora para la revisión del Vigía diario. Siempre queda al menos una."),
    ("tema oscuro", "Usa colores oscuros en toda la app."),
    ("tema claro", "Usa colores claros en toda la app."),
    ("animaciones de la app", "Enciende o apaga las transiciones y las barras que se mueven. Apagadas, la app trabaja un poco más liviana."),
];

/// Ayudas por comienzo del texto (para etiquetas que agregan un dato: "RAM: 72 %").
const PREFIX: &[(&str, &str)] = &[
    (
        "ram",
        "Memoria en uso. Haz clic para ver en Procesos qué programas la ocupan.",
    ),
    (
        "disco",
        "Espacio libre en el disco C:. Haz clic para liberar espacio en Almacenamiento.",
    ),
    (
        "termica",
        "Temperatura y perfil de energía. Haz clic para abrir Térmica / BIOS.",
    ),
    (
        "apps",
        "Estado de las actualizaciones de tus programas. Haz clic para abrir Aplicaciones.",
    ),
    (
        "inicio",
        "Programas que arrancan con Windows y sugerencias pendientes. Haz clic para abrir Inicio.",
    ),
    ("abrir soporte", OEM_SUPPORT),
    ("abrir lenovo vantage", OEM_SUPPORT),
];

/// Ayudas por palabras dentro del texto (botones que empiezan con un dato: "C: (Optimizar TRIM)").
const CONTAINS: &[(&str, &str)] = &[
    ("optimizar trim", OPTIMIZE_DRIVE),
    ("desfragmentar", OPTIMIZE_DRIVE),
    ("optimizar unidad", OPTIMIZE_DRIVE),
];

const AI_BOOST: &str = "Libera memoria RAM de hasta 12 programas pesados que no estás usando y los pone en modo eficiencia. No cierra nada: vuelven a lo normal cuando los usas.";
const FOCUS_ON: &str = "El Modo Enfoque está activo. Pulsa para quitarlo y dejar todo como estaba.";
const GUIDE_TOGGLE: &str = "Muestra u oculta la guía de esta pantalla: qué mejora y cómo usarla.";
const CHART_BAND: &str = "Cambia la banda de abajo de la gráfica entre uso del procesador y uso del disco y la memoria virtual.";
const UPGRADE_ONE: &str = "Instala la versión nueva de la app elegida con winget. Ciérrala antes; la actualización no se puede deshacer desde aquí.";
const COPY_APP_ID: &str = "Copia al portapapeles el nombre y el identificador de winget.";
const TO_QUARANTINE: &str =
    "Mueve lo elegido a la Cuarentena de WinOptiAI. Puedes restaurarlo durante 30 días.";
const ECO_ON: &str = "Pone los procesos elegidos en modo eficiencia (EcoQoS): gastan menos energía y calientan menos. Se quita con «Quitar EcoQoS» o al cerrar el programa.";
const ECO_OFF: &str = "Devuelve los procesos elegidos a su modo normal.";
const CLOSE_APPS: &str = "Cierra las apps elegidas; antes pide confirmación. Guarda tu trabajo: lo que no esté guardado se pierde.";
const END_WORKERS: &str = "Cierra los procesos auxiliares de IA que quedaron huérfanos; antes pide confirmación. No toca tus programas abiertos.";
const COPY_PID: &str = "Copia al portapapeles el número de proceso (PID) y el nombre.";
const RUN_ACTIONS: &str =
    "Ejecuta las acciones elegidas. Las que necesitan permisos de administrador los piden antes.";
const COPY_DIAG: &str = "Copia al portapapeles el diagnóstico de los hallazgos elegidos.";
const COPY_DRIVER: &str = "Copia al portapapeles el nombre de los controladores elegidos.";
const SHOW_IN_EXPLORER: &str = "Abre en el Explorador de Windows la carpeta de lo elegido.";
const AUTOCLEAN: &str = "Propone qué copias sobran (siempre conserva una) y, si confirmas, las mueve a la Cuarentena. Puedes restaurarlas durante 30 días.";
const RESTORE: &str = "Devuelve lo elegido a su carpeta original. Si ya hay un archivo con el mismo nombre, no lo sobrescribe.";
const COPY_PATHS: &str = "Copia al portapapeles la ubicación completa de lo elegido.";
const STARTUP_OFF: &str = "Evita que lo elegido arranque con Windows. No lo desinstala; puedes reactivarlo cuando quieras.";
const STARTUP_ON: &str = "Hace que lo elegido vuelva a arrancar con Windows.";
const REG_CLEAN: &str = "Guarda una copia .reg de las entradas elegidas y luego las borra. Puedes restaurarlas desde «Respaldos .reg».";
const COPY_KEY: &str = "Copia al portapapeles la ruta de la clave del Registro.";
const OPTIMIZE_DRIVE: &str = "Optimiza el disco: TRIM si es SSD o desfragmentación si es HDD. Pide permiso de administrador; no borra archivos.";
const REG_RESTORE: &str =
    "Vuelve a escribir en el Registro la copia .reg elegida. Pide permiso de administrador.";
const OEM_SUPPORT: &str = "Abre la herramienta o la página de soporte del fabricante, donde buscas BIOS y controladores nuevos.";
const QUICK_CHECK: &str = "Revisa en unos segundos memoria, disco, BIOS, OneDrive, apps e Inicio, y dice qué conviene hacer. Solo lee: no cambia nada.";

/// Ayuda de cada pestaña de la barra lateral, en el orden de `NavTab::ALL`.
pub const NAV_HELP: [&str; 7] = [
    "Estado general del equipo: memoria, disco, procesador y temperatura, con gráficas de los últimos 7 días.",
    "Libera espacio: temporales, copias repetidas, mapa del disco, restos de programas, OneDrive y Cuarentena.",
    "Programas abiertos y cuánto consumen. Libera memoria con AI Boost o pon programas en modo eficiencia.",
    "Perfiles de energía y temperatura, revisión de la BIOS y la seguridad, y controladores de Windows Update.",
    "Programas instalados: actualízalos con winget o desinstala los que no usas.",
    "Programas que arrancan con Windows: pausa los que no necesitas para que el equipo encienda más rápido.",
    "Registro roto, salud de los discos y espacio que reserva Windows.",
];

/// Clave de busqueda: minusculas, sin tildes y solo letras separadas por un espacio.
pub fn help_key(label: &str) -> String {
    let mut out = String::with_capacity(label.len());
    let mut gap = false;
    for ch in label.chars() {
        let base = fold_accent(ch);
        if base.is_alphabetic() {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.extend(base.to_lowercase());
        } else {
            gap = true;
        }
    }
    out
}

fn fold_accent(ch: char) -> char {
    match ch {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'Á' | 'À' | 'Â' | 'Ä' | 'Ã' => 'a',
        'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'Ó' | 'Ò' | 'Ô' | 'Ö' | 'Õ' => 'o',
        'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
        'ñ' | 'Ñ' => 'n',
        'ç' | 'Ç' => 'c',
        other => other,
    }
}

/// Ayuda para el texto de un boton, si hay una.
pub fn tip(label: &str) -> Option<&'static str> {
    let key = help_key(label);
    if key.is_empty() {
        return None;
    }
    if let Some((_, text)) = EXACT.iter().find(|(k, _)| *k == key) {
        return Some(text);
    }
    let by_prefix = PREFIX
        .iter()
        .filter(|(p, _)| key == *p || key.starts_with(&format!("{p} ")))
        .max_by_key(|(p, _)| p.len());
    if let Some((_, text)) = by_prefix {
        return Some(text);
    }
    CONTAINS
        .iter()
        .find(|(w, _)| format!(" {key} ").contains(&format!(" {w} ")))
        .map(|(_, text)| *text)
}

/// Pone la ayuda de `label` al pasar el mouse (tambien con el boton desactivado).
pub fn attach(resp: Response, label: &str) -> Response {
    match tip(label) {
        Some(text) => resp.on_hover_text(text).on_disabled_hover_text(text),
        None => resp,
    }
}

/// `ui.add(boton).help("clave")`: la misma ayuda de [`attach`], encadenada.
pub trait WithHelp {
    fn help(self, label: &str) -> Response;
}

impl WithHelp for Response {
    fn help(self, label: &str) -> Response {
        attach(self, label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_ignore_case_accents_numbers_and_signs() {
        assert_eq!(help_key("Actualizar Seguras (5)"), "actualizar seguras");
        assert_eq!(help_key("Vaciar Bóveda"), "vaciar boveda");
        assert_eq!(help_key("Copiar 3 PID y nombres"), "copiar pid y nombres");
        assert_eq!(
            help_key("Restaurar seleccionados (2) (UAC)"),
            "restaurar seleccionados uac"
        );
        assert_eq!(help_key("Buscar Apps 2do Plano"), "buscar apps do plano");
        assert_eq!(help_key("?"), "");
    }

    #[test]
    fn finds_help_by_exact_text_prefix_and_words() {
        assert_eq!(tip("Actualizar Seguras (12)"), tip("actualizar seguras"));
        assert!(tip("RAM: 72 %").unwrap().contains("Procesos"));
        assert_eq!(tip("RAM"), tip("ram"));
        assert_eq!(tip("C:: (Optimizar TRIM (SSD))"), Some(OPTIMIZE_DRIVE));
        assert_eq!(tip("D:: (Desfragmentar (HDD))"), Some(OPTIMIZE_DRIVE));
        assert!(tip("Abrir Soporte Dell").is_some());
        assert!(tip("Texto que no existe").is_none());
        assert!(tip("?").is_none());
    }

    #[test]
    fn table_keys_are_normalized_unique_and_texts_are_short_and_plain() {
        // Sin claves repetidas dentro de cada tabla: la tarjeta "RAM" (exacta) y el indicador
        // "RAM: 72 %" (por prefijo) son botones distintos con la misma palabra.
        for table in [EXACT, PREFIX, CONTAINS] {
            let mut seen = std::collections::HashSet::new();
            for (k, text) in table {
                assert_eq!(*k, help_key(k), "clave sin normalizar: {k}");
                assert!(seen.insert(*k), "clave repetida: {k}");
                // Una o dos frases: nada de parrafos largos ni flechas.
                assert!(text.chars().count() <= 230, "ayuda larga: {k}");
                assert!(text.ends_with('.'), "ayuda sin punto final: {k}");
                assert!(
                    !["->", "=>", "→", "←", "⇒"].iter().any(|a| text.contains(a)),
                    "flecha en la ayuda: {k}"
                );
            }
        }
        for text in NAV_HELP {
            assert!(text.ends_with('.') && text.chars().count() <= 230);
        }
    }

    /// Argumentos de la llamada que abre en `src[open]` (respeta parentesis y cadenas).
    fn call_args(src: &str, open: usize) -> Vec<String> {
        let mut chars = src[open..].chars();
        let (mut depth, mut in_str) = (0i32, false);
        let (mut args, mut cur) = (Vec::new(), String::new());
        while let Some(c) = chars.next() {
            if in_str {
                cur.push(c);
                if c == '\\' {
                    if let Some(next) = chars.next() {
                        cur.push(next);
                    }
                } else if c == '"' {
                    in_str = false;
                }
            } else if c == '"' {
                in_str = true;
                cur.push(c);
            } else if "([{".contains(c) {
                depth += 1;
                if depth > 1 {
                    cur.push(c);
                }
            } else if ")]}".contains(c) {
                depth -= 1;
                if depth == 0 {
                    args.push(cur.trim().to_string());
                    return args;
                }
                cur.push(c);
            } else if c == ',' && depth == 1 {
                args.push(cur.trim().to_string());
                cur.clear();
            } else {
                cur.push(c);
            }
        }
        args
    }

    /// Texto de un literal simple ("..."), si el argumento lo es.
    fn literal(arg: &str) -> Option<String> {
        let inner = arg.strip_prefix('"')?.strip_suffix('"')?;
        (!inner.contains('"')).then(|| inner.replace("\\\"", "\""))
    }

    /// Archivos con botones de la interfaz.
    const SOURCES: [(&str, &str); 19] = [
        ("main.rs", include_str!("main.rs")),
        ("apps_view.rs", include_str!("apps_view.rs")),
        ("storage_view.rs", include_str!("storage_view.rs")),
        ("processes_view.rs", include_str!("processes_view.rs")),
        ("startup_view.rs", include_str!("startup_view.rs")),
        ("maintenance_view.rs", include_str!("maintenance_view.rs")),
        ("thermal_bios_view.rs", include_str!("thermal_bios_view.rs")),
        (
            "notifications_drawer.rs",
            include_str!("notifications_drawer.rs"),
        ),
        (
            "about_updater_dialog.rs",
            include_str!("about_updater_dialog.rs"),
        ),
        ("whats_new_dialog.rs", include_str!("whats_new_dialog.rs")),
        (
            "crash_report_dialog.rs",
            include_str!("crash_report_dialog.rs"),
        ),
        ("tour_dialog.rs", include_str!("tour_dialog.rs")),
        ("preview.rs", include_str!("preview.rs")),
        ("floating_hud.rs", include_str!("floating_hud.rs")),
        ("fx.rs", include_str!("fx.rs")),
        ("treemap.rs", include_str!("treemap.rs")),
        ("widgets.rs", include_str!("widgets.rs")),
        ("error_report.rs", include_str!("error_report.rs")),
        ("settings_dialog.rs", include_str!("settings_dialog.rs")),
    ];

    #[test]
    fn every_button_with_fixed_text_has_help() {
        let mut missing = Vec::new();
        let mut checked = 0;
        for (name, src) in SOURCES {
            // (patron, argumento con el texto: indice o el ultimo)
            for (pat, idx) in [
                ("trodai_button(", Some(3)),
                ("icon_button(", Some(4)),
                ("widgets::button(", Some(1)),
                ("help::attach(", None),
                (".help(", Some(0)),
            ] {
                let mut from = 0;
                while let Some(pos) = src[from..].find(pat) {
                    let open = from + pos + pat.len() - 1;
                    from = open + 1;
                    let args = call_args(src, open);
                    let arg = match idx {
                        Some(i) => args.get(i),
                        None => args.last(),
                    };
                    let Some(text) = arg.and_then(|a| literal(a)) else {
                        continue;
                    };
                    // Botones solo con icono ("") o con un signo ("?"): llevan .help() aparte.
                    if help_key(&text).is_empty() {
                        continue;
                    }
                    checked += 1;
                    if tip(&text).is_none() {
                        missing.push(format!("{name}: {text}"));
                    }
                }
            }
        }
        assert!(checked > 100, "se revisaron muy pocos botones: {checked}");
        assert!(missing.is_empty(), "botones sin ayuda: {missing:#?}");
    }

    /// Cada texto pedido con `tr(idioma, "clave")` y cada pestana lateral tienen traduccion en
    /// los tres idiomas: `tr` devuelve "" si falta la clave y la etiqueta queda en blanco (paso
    /// con `status_ready`, el «Sistema listo» del pie de la barra lateral).
    #[test]
    fn every_translated_text_exists_in_all_languages() {
        use winopti_core::i18n::{tr, Lang};
        let langs = [Lang::Es, Lang::En, Lang::Pt];
        let mut keys: Vec<String> = Vec::new();
        for (_name, src) in SOURCES {
            let mut from = 0;
            while let Some(pos) = src[from..].find("tr(") {
                let start = from + pos;
                from = start + 3;
                // Solo la funcion tr, no "attr(", "str(" ni otras que terminan en tr.
                let prev = src[..start].chars().next_back();
                if prev.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let args = call_args(src, start + 2);
                if let Some(key) = args.get(1).and_then(|a| literal(a)) {
                    if !keys.contains(&key) {
                        keys.push(key);
                    }
                }
            }
        }
        assert!(
            keys.len() >= 20,
            "se revisaron muy pocas claves: {}",
            keys.len()
        );
        // Avisos que solo se muestran fuera del espanol (las notas ya estan en espanol).
        const NOT_IN_SPANISH: [&str; 1] = ["whats_new_spanish_only"];
        let mut missing = Vec::new();
        for key in &keys {
            for lang in langs {
                if lang == Lang::Es && NOT_IN_SPANISH.contains(&key.as_str()) {
                    continue;
                }
                if tr(lang, key).is_empty() {
                    missing.push(format!("{key} ({lang:?})"));
                }
            }
        }
        for tab in crate::NavTab::ALL {
            for lang in langs {
                if tab.title_i18n(lang).is_empty() {
                    missing.push(format!("pestana {tab:?} ({lang:?})"));
                }
            }
        }
        assert!(missing.is_empty(), "textos sin traduccion: {missing:#?}");
    }

    /// Controles armados a mano (no pasan por trodai_button ni widgets::button): cada uno
    /// debe llevar .help(...) antes de su .clicked() o del fin de la instruccion.
    #[test]
    fn every_raw_control_has_help() {
        let mut missing = Vec::new();
        let mut checked = 0;
        for (name, src) in SOURCES {
            if name == "widgets.rs" {
                continue; // ahi viven los ayudantes que ya ponen la ayuda
            }
            for (pat, until_semicolon) in [
                ("Button::new(", false),
                ("Button::image", false),
                (".button(", false),
                (".checkbox(", true),
                (".radio(", true),
                ("selectable_label(", true),
                ("selectable_value(", true),
                ("DragValue::new(", true),
                ("ComboBox::", true),
            ] {
                let mut from = 0;
                while let Some(pos) = src[from..].find(pat) {
                    let start = from + pos;
                    from = start + pat.len();
                    let rest = &src[start..];
                    let mut end = rest.find(".clicked()").unwrap_or(rest.len());
                    if until_semicolon {
                        end = end.min(rest.find(';').unwrap_or(rest.len()));
                    }
                    checked += 1;
                    if !rest[..end].contains(".help(") {
                        let line = src[..start].matches('\n').count() + 1;
                        missing.push(format!("{name}:{line} {pat}"));
                    }
                }
            }
        }
        assert!(checked > 40, "se revisaron muy pocos controles: {checked}");
        assert!(missing.is_empty(), "controles sin ayuda: {missing:#?}");
    }

    #[test]
    fn every_autoclean_rule_has_help() {
        use winopti_storage::duplicate_finder::AutoCleanRule;
        for r in [
            AutoCleanRule::KeepOldest,
            AutoCleanRule::KeepNewest,
            AutoCleanRule::KeepShortestPath,
            AutoCleanRule::KeepOutsideDownloads,
        ] {
            assert!(tip(r.label()).is_some(), "regla sin ayuda: {}", r.label());
        }
    }
}
