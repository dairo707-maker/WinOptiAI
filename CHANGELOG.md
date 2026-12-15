# Registro de Cambios (CHANGELOG)

Todos los cambios notables de **WinOptiAI** se documentan en este archivo siguiendo [Keep a Changelog](https://keepachangelog.com/es-ES/1.0.0/) y [Semantic Versioning](https://semver.org/lang/es/).

## [1.0.2] - 2026-12-15

La Guardia SRE deja de repetir un alivio que no servía, el EcoQoS cuenta solo procesos nuevos y la app gasta menos cuando está quieta. Tu configuración, el historial y la Bóveda se conservan.

### Novedades
- **Detección de huérfanos y ventanas colgadas:** la vista Procesos estrena la pestaña «Huérfanos y colgados». Encuentra programas que quedaron sin ventana ni proceso padre (como el caso de Lenovo Service Bridge), ventanas que Windows marca como no respondientes (como Configuración colgada) y restos de instaladores. Puedes cerrar cada caso con todo su árbol de procesos, siempre con confirmación y sin tocar programas protegidos ni agentes de IA.
- **Aviso en el Vigía diario:** si encuentra alguno de esos casos, lo resume en un solo aviso con acceso directo a la pestaña nueva.

### Mejorado
- **Alivio de RAM con memoria de resultados:** cada alivio automático mide cuánta memoria liberó. Si dos intentos seguidos no logran nada, la pausa pasa de 5 a 15, 30 y 60 minutos para no repetir el ciclo; vuelve a 5 minutos cuando un alivio funciona o la RAM libre supera el umbral con holgura. El registro dice si hubo efecto o no.
- **EcoQoS idempotente:** antes de aplicar el modo eficiencia, la app consulta el estado real de Windows y no vuelve a tocar los procesos que ya lo tenían. El resumen separa los procesos nuevos de los que ya estaban.
- **Ventana activa protegida por completo:** ya no se pone en EcoQoS ni se compacta solo el proceso principal del navegador o app en primer plano; también quedan fuera todos sus procesos hijos, como los renderizadores del navegador que estás usando.
- **Menos consumo cuando no la usas:** tras 5 segundos sin teclado ni puntero se pausan las animaciones y la ventana visible baja su repintado a unos 250 milisegundos. En la bandeja se muestrea cada 5 segundos con el widget flotante y cada 2 sin él.

### Corregido
- **Prueba de residuos estable:** la prueba de Almacenamiento ya no depende de los archivos que haya en la carpeta Descargas real del equipo.

## [1.0.1] - 2026-12-05

Recupera una limpieza automática de la versión 0.6 que faltaba en la 1.0.0 y hace más cómodo explorar el disco. Tu configuración, el historial y la Bóveda se conservan.

### Novedades
- **Mapa jerárquico con panel al lado:** un clic en un bloque baja un nivel y el panel de al lado muestra lo que contiene esa carpeta, archivo por archivo, con tamaño y fecha. Puedes entrar en subcarpetas desde el panel y ver la vista previa de un archivo sin salir del mapa. El clic derecho sobre un bloque ofrece entrar, verlo en el Explorador, copiar la ruta, buscar duplicados o residuos ahí, analizarlo en el mapa o moverlo a Cuarentena. Los archivos que están solo en la nube se marcan y nunca se descargan.
- **Animaciones del lateral y del encabezado:** ya no desaparecen mientras hay una tarea en marcha, como la revisión de actualizaciones al abrir; solo van más despacio para no cargar el equipo.
- **Clic derecho en el panel del mapa:** sobre un archivo puedes verlo, abrirlo, mostrarlo en el Explorador, copiar su ruta o moverlo a Cuarentena (también con Supr). Sobre una carpeta, además, puedes buscar duplicados o residuos solo ahí, analizarla en el mapa o moverla completa a Cuarentena. Todo lo que va a Cuarentena se puede deshacer.
- **Barra para repartir el espacio:** en Almacenamiento puedes arrastrar la línea entre la lista de resultados y la vista previa para darle más espacio a una u otra. La app recuerda la posición; doble clic sobre la barra la devuelve al centro.
- **Botones con color según lo que hacen:** azul para analizar o buscar, verde para restaurar, ámbar para mover a Cuarentena, óxido para eliminar o cerrar y cian para abrir o ver. Son tonos apagados, sin brillos.
- **Menos texto, más iconos:** las acciones que se repiten (abrir carpeta, ver en el Explorador, vista previa, copiar ruta, actualizar lista) ahora son iconos con ayuda al pasar el mouse. Las acciones principales y las de riesgo conservan su texto.

### Mejorado
- **El Explorador y los archivos abiertos desde la app aparecen al frente**, en lugar de quedar detrás de la ventana de WinOptiAI.
- **Widget flotante más pequeño:** muestra RAM, procesador y disco C: con su minigráfica en una franja compacta. El detalle (GB libres, temperatura, red) aparece al pasar el mouse. Tiene dos iconos: abrir la app y ocultar el widget; para salir de WinOptiAI, clic derecho. Ya no muestra un texto de ayuda que lo tapaba; solo cada minigráfica explica su valor al pasar el mouse.

### Corregido
- **El widget flotante vuelve a funcionar:** antes, al cerrar la ventana a la bandeja, quedaba congelado: los niveles no cambiaban, los botones no respondían y no se podía mover. Ahora se actualiza cada segundo, sus botones funcionan y puedes arrastrarlo a cualquier lugar de la pantalla. Mientras la app siga abierta, vuelve a aparecer donde lo dejaste.
- **La vigilancia sigue activa en la bandeja:** con la ventana cerrada a la bandeja, la Guardia SRE, el Vigía diario y los avisos se detenían. Ahora siguen trabajando.
- **La Bóveda vuelve a limpiarse sola, como en la versión 0.6:** unos segundos después de abrir la app se borran los lotes de Basura (temporales y cachés) que llevan más de 30 días en Cuarentena. Lo demás, como duplicados, residuos o archivos que moviste a mano, se queda hasta que lo restaures o lo borres tú. Si borra algo, lo anota en el historial del Resumen y lo dice en Almacenamiento; si no hay nada viejo, no avisa.

## [1.0.0] - 2026-12-05

WinOptiAI pasa a ser una aplicación nativa escrita en Rust: un solo ejecutable, sin Python ni archivos que se desempacan en la carpeta temporal en cada arranque. Conserva la configuración, el historial, los avisos y la Bóveda de Cuarentena de la versión 0.6.10, y mantiene todas sus reglas de seguridad.

### Motor nativo en Rust
- **Un solo ejecutable nativo** (egui y API de Windows). El instalador quita los restos de la versión anterior (carpeta `_internal`).
- **Los mismos datos de siempre:** lee `config.json`, `metrics.sqlite`, los avisos y la Bóveda de `%LOCALAPPDATA%\WinOptiAI`; no hay que configurar nada de nuevo.
- **Las mismas reglas de seguridad:** los archivos solo-nube de OneDrive nunca se abren, Duplicados no recorre carpetas de programas ni entornos, todo lo que se quita pasa por Cuarentena y siguen vigentes las reglas antivirus de la 0.6.10 (PowerShell legible, sin ventanas ocultas ni `taskkill`).
- **Actualizador sin PowerShell:** descarga por HTTPS con la API nativa de Windows (WinHTTP) y solo instala si el SHA-256 publicado coincide.

### Agregado
- **Registro de fallos:** si la app se cierra por un fallo, queda anotado en `crash.log` (hora, versión y lugar del programa donde ocurrió). Al abrirla de nuevo aparece un aviso con el informe, sin tu nombre de usuario ni el del equipo, para copiarlo o enviarlo por correo o GitHub; nada se envía solo. También se abre desde Acerca de, «Informe de fallos», y si una tarea en segundo plano se detiene por un fallo, el Centro de avisos lo dice.
- **Buscar actualizaciones sola:** como la versión 0.6, la app consulta GitHub al abrir y cada 12 horas. Si hay una versión nueva, avisa una vez en el Centro de avisos y en el menú del icono junto al reloj; nunca descarga ni instala sin tu confirmación. Una búsqueda a mano («Buscar ahora» o Acerca de) también cuenta como la última consulta.
- **Ventana Configuración:** el engranaje de la barra superior reúne los ajustes en cuatro secciones y cada cambio se guarda al momento. Actualizaciones: versión instalada, fecha de la última consulta, buscar sola cada 12 horas y «Buscar ahora». Inicio y bandeja: abrir WinOptiAI al iniciar Windows (el mismo acceso que crea el instalador), abrirla en la bandeja y mostrar el widget flotante. Guardia y alertas: alivio automático de RAM y su umbral, modo eficiencia para programas de segundo plano, alerta de disco casi lleno y Vigía diario con sus horarios. Apariencia: tema, idioma y animaciones.
- **Reportar un error:** cuando algo falla en pantalla (buscar actualizaciones, una acción de cualquier pestaña o un aviso de error en la campana) aparece el botón «Reportar», que abre un informe de ese error sin tu nombre de usuario ni el del equipo para copiarlo o enviarlo por correo o GitHub. Esos errores quedan anotados en `crash.log` aunque la app siga abierta; nada se envía solo.
- **Alerta de disco casi lleno:** si al disco C: le queda menos espacio libre que el límite elegido en Configuración (2 GB de entrada), avisa en la campana y junto al reloj, como mucho una vez al día, con un acceso a Almacenamiento. Con el límite en 0 queda apagada.
- **Cola de tareas:** puedes lanzar varias acciones seguidas; corren hasta 3 a la vez (como máximo 2 que leen mucho disco) y las demás esperan su turno en orden. Las que chocan entre sí, como dos cambios en el Registro o dos operaciones de la Bóveda, nunca corren juntas.
- **Tareas en el Centro de avisos:** lo que está en marcha y lo que espera en cola, con el tiempo transcurrido o el puesto en la fila, y botones para cancelar o quitar de la cola.
- **Barra de progreso de las tareas en segundo plano:** en el Centro de avisos cada tarea en marcha muestra su avance y la etapa en curso, con el porcentaje real cuando la tarea lo informa (por ejemplo, cuántas apps de un lote ya se actualizaron); si no hay un dato real, una barra animada y el tiempo que lleva. La barra superior muestra la primera tarea con su porcentaje y una línea de avance al pie.
- **Selección múltiple en todas las tablas:** Ctrl o Mayús para elegir varias filas y Ctrl+A para todas. El clic derecho ofrece solo lo que aplica a la selección: actualizar varias apps, activar o desactivar varios elementos de inicio, mover a Cuarentena, restaurar o copiar rutas.
- **Columnas ajustables:** arrastra el borde de una columna para cambiar su ancho o haz doble clic para ajustarlo al contenido; los anchos se recuerdan.
- **Tecla Supr en Almacenamiento:** en Top 100 y Residuos mueve lo seleccionado a Cuarentena al instante; en la Bóveda solo abre la confirmación del borrado definitivo.
- **Novedades con formato de lectura:** después de cada actualización se abre una vez esta ventana con las notas de la versión, con títulos, listas y negritas; también desde Acerca de. Las notas del actualizador se ven igual, y el instalador agrega Novedades y la Guía de instalación en HTML, con acceso directo en el Menú Inicio.
- **Tour al primer inicio:** en una instalación nueva el recorrido guiado se abre solo; cerrarlo cuenta como visto y se puede repetir desde el botón Tour.
- **Prueba rápida del equipo en el Tour:** el paso 8 revisa en unos segundos la memoria, los sensores, el disco y su salud S.M.A.R.T., la BIOS y la seguridad, si Windows espera un reinicio, OneDrive, la Bóveda, winget y los programas de inicio, y dice qué conviene hacer en cada caso. Solo lee, no cambia nada del equipo; ajusta el umbral de RAM de la Guardia SRE a la memoria de este equipo. El botón «Prueba rápida» la abre desde cualquier paso y, si cierras el Tour antes de que termine, el resultado llega a la campana.
- **Vista previa de PDF e imágenes:** en Almacenamiento, al elegir un archivo aparece su miniatura. «Ver PDF» abre un visor página por página (Anterior y Siguiente) que se ajusta al ancho de la ventana, y «Ver en grande» muestra fotos JPEG, PNG, GIF, TIFF o WebP (HEIC si Windows tiene su extensión). Lo dibuja Windows sin abrir otra app, nunca abre archivos solo-nube de OneDrive ni rutas de red, y no deja el archivo bloqueado: se puede mover a Cuarentena enseguida.
- **Vista previa de SVG y de texto completo:** los dibujos SVG se ven en miniatura y en grande, sin abrir imágenes enlazadas ni rutas de red. En los archivos de texto el panel muestra el comienzo y «Ver texto completo» abre hasta 256 KB, con tildes y eñes correctas aunque el archivo esté guardado en ANSI (CSV de Excel, .do de Stata) o en Unicode del Bloc de notas.
- **Ayuda al pasar el mouse:** cada botón, casilla, lista y campo explica en una o dos frases sencillas qué hace y si se puede deshacer; también los menús del clic derecho, la barra lateral, la barra superior, las tarjetas del Resumen y el widget flotante.
- **Botones sin borde:** estilo flotante moderno con esquinas rectas. El botón principal de cada vista va relleno; los demás son transparentes y se iluminan al pasar el mouse. Las listas desplegables abiertas siguen el mismo estilo. Las casillas, las opciones y los deslizadores llevan un recuadro gris para que se vean también desmarcados.

### Corregido
- **Arranca en cualquier Windows 11:** la app y el portable ya no necesitan el paquete «Microsoft Visual C++ Redistributable» (`VCRUNTIME140.dll`), que no viene en un Windows recién instalado y que el instalador no trae. Ese componente va ahora dentro del ejecutable: la app ya no carga esos archivos de Visual C++.
- **Bóveda de Cuarentena:** dos operaciones al mismo tiempo ya no pueden perder registros de restauración. El registro se confirma por tramos y, si estuviera dañado, se respalda en lugar de sobrescribirlo.
- **Deshacer y Optimizar unidad** ya no congelan la ventana: Deshacer pasa por la cola y la optimización espera el permiso de administrador (UAC) en segundo plano.
- **Autolimpiar duplicados** vuelve a mostrar el resumen (copias, tamaño, carpetas y grupos protegidos) y pide confirmación antes de mover nada; con varios grupos seleccionados, actúa solo sobre esos.
- **Resultados honestos en acciones con UAC:** desactivar el inicio rápido, reiniciar en la BIOS (UEFI), activar o quitar la hibernación, actualizar como administrador y desinstalar solo se dan por hechos si Windows lo confirma (código de salida real y nueva lectura del Registro).
- **Perfiles térmicos:** un cambio pedido mientras otro estaba en curso ya no se pierde; espera su turno.
- **Al salir**, la app espera hasta 5 segundos a que cada tarea llegue a un punto seguro (la Bóveda termina de registrar lo movido). Nunca cierra winget ni los instaladores.
- **Limpiador de Registro:** nunca adivina carpetas, DLL ni lanzadores; reconoce los códigos de producto MSI y el programa real de cada entrada.
- **AI Boost:** el alivio automático solo aplica el modo de eficiencia (EcoQoS); compactar memoria queda para el AI Boost manual, con al menos 2 minutos entre pasadas. Los agentes de IA y sus entornos nunca se tocan.
- **Actualizar apps vuelve a pedir confirmación:** «Actualizar Seguras» muestra antes qué apps se actualizarán, cuáles se omiten y cuáles están abiertas; al elegir apps a mano avisa de los saltos de versión mayor y de los componentes compartidos (Visual C++, .NET).
- **Textos sin recortes con la ventana pequeña:** los subtítulos, la tira GUÍA, los títulos de las tarjetas de Resumen y los avisos pasan a otra línea en lugar de quedar tapados por los botones. El tamaño mínimo de la ventana vuelve a ser 980 × 650.
- **Nunca dos versiones abiertas a la vez:** si la versión anterior (0.6) sigue abierta en la bandeja, WinOptiAI 1.0 pide cerrarla antes de abrirse. Así no repiten acciones automáticas, como los AI Boost duplicados del 16 de noviembre.
- **La ventana se abre centrada sobre la barra de tareas:** en pantallas de 1366 × 768 la parte de abajo ya no queda escondida detrás de ella.
- **Inicio no repite sugerencias:** lo que ya no arranca con Windows aparece como LISTO (antes seguía diciendo DESACTIVAR) y pasa al final de la lista; si algo esencial, como el antivirus, quedó desactivado, sugiere REACTIVAR. Al activar o desactivar un elemento, su sugerencia se actualiza al instante.
- **Menú Inicio sin accesos repetidos:** el instalador quita la guía antigua (apuntaba a un archivo que ya no existe) y el segundo acceso para desinstalar; el que queda lleva su nombre en español.
- **Tildes en toda la interfaz:** títulos de columna (TAMAÑO, ÚLTIMO USO, ACCIÓN, VERSIÓN), pestañas (Térmica / BIOS, Bóveda), etiquetas (MODO ESTÁNDAR, AL DÍA, CRÍTICO), confirmaciones y mensajes de error se escriben con sus tildes, en español y en portugués. Lo que la app lee de Windows y de winget se sigue reconociendo con o sin tildes.
- **Buscar actualizaciones dice qué pasó:** antes podía mostrar «No se pudo conectar con GitHub: envio:» sin motivo. Ahora dice la causa (tiempo agotado, sin conexión, servidor no encontrado, conexión segura, certificado o proxy) con su código, sugiere revisar la conexión y que el antivirus o el firewall no bloqueen WinOptiAI.exe, y ofrece «Descargar desde GitHub» para instalar la versión nueva a mano. Si la consulta se corta, la ventana ya no se queda esperando.
- **Actualizar desde la app sin avisos de más:** el instalador espera hasta 30 segundos a que WinOptiAI se cierre sola. Antes podía pedir que la cerraras aunque ya se estaba cerrando y, si pulsabas Cancelar, quedaba cerrada y sin actualizar.
- **La barra de avance ya no parece congelada:** en una etapa larga que no informa avance (por ejemplo, al revisar miles de archivos temporales), un tramo tenue recorre lo que falta; el porcentaje sigue siendo solo el real.
- **Inicio con otro antivirus:** cuando hay otro antivirus (como Bitdefender), Windows deja los servicios de Microsoft Defender en inicio manual; ya no se marcan REACTIVAR ni la Prueba rápida avisa de esenciales desactivados. Su estado dice MANUAL.
- **El modo eficiencia respeta tu elección:** como en la versión 0.6, AI Boost y el alivio automático aplican EcoQoS solo si está activado en Configuración; apagado, el alivio automático solo avisa cuando queda poca memoria. Enfriar lo aplica siempre.
- **Abrir con Windows queda como lo dejaste:** una actualización ya no vuelve a activarlo si lo apagaste, y al desinstalar se quita también si lo activaste desde la app.

### Seguridad
- **Restaurar copias del Registro con permisos de administrador** solo importa archivos que la propia app respaldó: comprueba su huella (SHA-256) y que escriban únicamente en las claves que limpia esta vista (programas desinstalados, App Paths y Run). Una copia hecha con una versión anterior se restaura con doble clic en su archivo .reg.
- **Actualizar como administrador** solo se usa con apps que tienen un identificador de winget válido; ya no recurre al nombre que figura en el Registro.
- **Instalador con ficha de versión:** las propiedades de `WinOptiAI-Setup.exe` muestran el editor (TRODAI), el producto y la versión, igual que la app; un ejecutable sin esos datos es una de las señales que usan los antivirus para desconfiar.

## [0.6.10] - 2026-11-30

### Seguridad y compatibilidad con antivirus (incidente Bitdefender 30/11/2026)
Bitdefender (Advanced Threat Control) detecto a WinOptiAI por su comportamiento y revirtio lo que habia creado. Se eliminaron todos los patrones que los antivirus asocian con malware:
- **PowerShell sin disfraces:** un solo ejecutor (`core/ps_runner.py`) con el script legible; nunca `-EncodedCommand`, `-ExecutionPolicy Bypass` ni ventanas ocultas.
- **Purgar memoria Standby** ya no lanza una PowerShell oculta que compilaba C#: se hace dentro de la app cuando es administradora ("Elevar Admin").
- **Modo Enfoque** ya no baja la prioridad de disco de otros programas (solo el modo Eficiencia oficial de Windows).
- **AI Boost** compacta solo apps conocidas de segundo plano (navegadores, chat), maximo 12 por pasada; el alivio automatico ya no compacta ni crea copias cada pocos minutos (se conservan las ultimas 20).
- **Puntos de restauracion:** se abre "Proteccion del sistema" de Windows en lugar de usar `vssadmin`.
- **Actualizador:** abre el instalador oficial verificado (SHA-256) de forma visible; ya no usa un .cmd oculto con `taskkill`.
- **Instalacion en carpeta:** el instalador ya no copia el ejecutable de un solo archivo que se desempacaba en la carpeta temporal en cada arranque; ademas el .exe incluye editor (TRODAI), producto y version.

### Corregido
- **Actualizar Visual C++/.NET con WinOptiAI abierta** podia cerrarla (esos archivos los usa la propia app): ahora avisa y recomienda reiniciar al terminar.

## [0.6.9] - 2026-11-28

### Corregido
- **Actualizaciones que no avanzaban:** Visual C++ y .NET salian como "ACTUALIZAR" pero el boton no hacia nada (estaban bloqueados como protegidos); ahora se actualizan y solo se impide desinstalarlos. Instaladores que fallan en silencio (1603 por licencia, como Epson) quedan como "INTERACTIVO" con "Actualizar en modo interactivo". Teams clasico (Machine-Wide Installer) se marca "RETIRADA" por Microsoft y se ofrece desinstalarlo.
- **Escanear Hardware y BIOS siempre responde:** avisa el resultado y consulta Windows Update (sin UAC) para mostrar controladores y BIOS/firmware disponibles, con acceso a "Actualizaciones opcionales"; o "Todo al dia".
- **Centro de notificaciones en modo oscuro:** ya no sale con fondo blanco.

### Agregado
- **Progreso por elemento:** los procesos agrupados (actualizar varias apps, cerrar apps, limpiar Registro) muestran una barra por elemento en un detalle desplegable del panel de tareas, y la pildora superior indica (k/n) y el elemento en curso. Cada app actualizada sale de la lista "por actualizar" en cuanto termina.
- **Informacion de la app (clic derecho):** que es (descripcion oficial del catalogo winget o del propio programa), editor, version, tamano, fechas, ultimo uso, carpeta, licencia y pagina oficial.
- **Apps en segundo plano (Procesos):** programas sin ventana que gastan memoria/CPU, con lo que liberan y aviso de efectos (OneDrive, WhatsApp, Teams); se cierran a mano. Nunca sistema, antivirus, instaladores ni agentes IA.
- **Nueva pestana Mantenimiento:** Registro (solo entradas rotas que apuntan a archivos inexistentes, con copia .reg y Restaurar), Unidades y SSD (TRIM en SSD, desfragmentar solo HDD, salud y desgaste) y Espacio del sistema (componentes viejos de Windows, puntos de restauracion al 5 %, hibernacion, memoria virtual explicada).
- **Enfriar en un clic (Resumen):** perfil termico Frio + modo eficiencia en segundo plano; pulsar de nuevo revierte.
- **Previsualizador interno:** imagenes, texto/CSV/JSON, PDF y audio/video desde el clic derecho de Almacenamiento (nunca abre archivos solo-nube).
- **Reportes de error por correo:** sin cuenta de GitHub; abre el correo del usuario con el informe anonimizado (copia completa en portapapeles y archivo).

## [0.6.8] - 2026-11-27

### Corregido
- **Actualizaciones de aplicaciones (`apps/app_manager.py`, `ui/views/apps_view.py`):**
  - Diagnostico y accion especifica por cada fallo real de `winget`: detecccion de `0x80073D28` (ofrece reintento elevado UAC para paquetes como Microsoft WSL), paquetes que `winget` prohíbe actualizar marcados como `SOLO EDITOR` (ej. Anaconda3), errores de certificado HTTPS `0x80072F0D` (mensaje claro y acceso directo HTTPS oficial sin desactivar TLS), procesos bloqueantes en subcarpetas (`Git\usr\bin\bash.exe`) y variantes `"instaló correctamente"` / codigo `3010`/`0x80070BC2`.
  - Nuevo boton contextual `Reintentar fallidas` en Aplicaciones y preservacion de diagnosticos tras el re-escaneo automatico.
- **Grafica de historial (`core/metrics_history.py`, `ui/main_window.py`):**
  - Primera muestra rapida a los ~10 s del arranque (`MinuteAggregator(interval=60, initial_interval=10)`) y registro explicito de errores en `MetricsHistory.record_async` (`last_error` + `crash.log`) para no fallar nunca en silencio.

### Agregado
- **Logo propio de WinOptiAI (`assets/icons/winoptiai_logo.svg`):** emblema 100 % poligonal (contenedor octogonal oscuro, engranaje de 8 dientes, escoba blanca/cian y basura limpiada en verde/cian), legible desde 16 px en barra clara y oscura. Se usa en el icono del `.exe`/barra de tareas, la bandeja, la cabecera de la barra lateral, Acerca de, el Tour y el instalador (`winoptiai.ico` de 16 a 256 px y `wizard_large/small.bmp` generados desde el SVG en `scripts/build_exe.py`). El escudo TRODAI (`brand.svg`) queda como sello discreto "by TRODAI" al pie de la barra lateral y en Acerca de.

### Mejorado (Estetica TRODAI desde PDF Lector)
- **Botones, barras y minianimaciones (`ui/motion.py`, `ui/theme.py`, `ui/widgets.py`):**
  - Botones planos sin bordes ni acentos cian, `StatusTag` y roles de accion 100% solidos opacos (cero `rgba`), barra lateral con indicador deslizante (`SlidingNavPanel`), selector de rango deslizante `24 h / 7 d` (`SlidingSegmentedControl`), transicion suave de vistas (`ViewTransitionController`) y minianimacion poligonal reactiva al puntero (`MotionBackdropWidget`) con pausa automatica por bateria/carga (`MotionPerformanceGuard`).
  - Retiro de etiquetas redundantes (`TRODAI SRE`, `EN REPOSO`, chip `GUIA` y badge de version en cabecera).

## [0.6.7] - 2026-11-22

### Agregado
- **Telemetria y diagnostico completo sin UAC extra:** PDH multilingue para Disco (`% Disk Time`, cola y MB/s lectura/escritura), Memoria comprometida (`Commit %` / GB / paginacion por segundo via `GetPerformanceInfo`), GPU (`VRAM` compartida y `% GPU Engine` agregado por `PdhGetFormattedCounterArrayW`) y Red local (`RX/TX MB/s`).
- **Detector de cuello de botella y alertas sostenidas:** etiqueta en vivo en Resumen (`Fluido`, `Disco Saturado`, `Presion Memoria`, `Termica Critica`) con alertas silenciosas a la campana/bandeja tras 30 s continuos de saturacion y enfriamiento antispam.
- **Historial ampliado y grafica alternable:** migracion SQLite no destructiva en `metrics.sqlite` y alternador `CPU` / `Disco/Commit` en la banda inferior del grafico 24 h / 7 d.
- **Rendimiento activo y Modo Enfoque (IA):** toggle 100% reversible en 1 clic (`Modo Enfoque` en Resumen, Procesos y Bandeja) que pasa apps secundarias a EcoQoS + prioridad de disco muy baja (`IOPRIO_VERYLOW`), evita suspension sin bloquear pantalla (`SetThreadExecutionState`) y activa perfil `IA Local Maxima` restaurando todo al desactivar o salir.
- **Controles manuales y Standby RAM:** columna `E/S MB/s` y acciones manuales de `EcoQoS` / `I/O Baja` por proceso seleccionado (protegiendo OS, antivirus, instaladores y agentes IA) + `Purgar Standby (UAC)` mediante `NtSetSystemInformation`.
- **Inicio Windows Completo y Uptime:** incorpora tareas programadas de inicio (`schtasks` no-Microsoft), servicios automaticos de terceros (`sc config` reversible con UAC) y resumen real de tiempo encendido / tiempo de arranque (`Event ID 100` en Modo Admin).

## [0.6.6] - 2026-11-22

### Corregido
- **El listado de Aplicaciones se mantiene al dia solo:** despues de actualizar se vuelve a escanear y muestra la version que de verdad quedo instalada; al abrir la pestana se refresca si tiene mas de 30 min o si el Vigia diario encontro novedades.
- **Fallos de actualizacion con motivo claro:** p. ej. "Git no se actualizo: estaban abiertos bash.exe. Cierralos y vuelve a intentar" (se lee el registro del instalador que indica winget).
- **Auditoria completa:** los fallos de actualizacion tambien quedan registrados, con su motivo.

## [0.6.5] - 2026-11-22

### Corregido
- **Pestanas del Resumen en modo oscuro:** "Historial y Graficas / Espacio liberado / Registro" (y las del Arbol) ya no quedan sobre una franja blanca nativa de Windows.
- **Leer Sensores (UAC):** decia "Autorizacion UAC cancelada" aunque se aceptara: la PowerShell externa borraba las variables del script (`$cpu`, `$tz`...). Ahora va codificado (`-EncodedCommand`), sin UAC si la app ya es administradora, con 2 min para aceptar y mensajes reales (cancelado / sin sensores / error).

### Agregado
- **Botones de confirmacion en tu idioma y visibles:** Si/No, Aceptar/Cancelar (ES/EN/PT) con estilo de boton principal/secundario (oxido en avisos de riesgo), en todos los dialogos.
- **Clic derecho en todas las tablas:** solo las acciones que aplican a lo seleccionado (p. ej. "Actualizar a 2.8.0" si esa app tiene version nueva, Desinstalar si no esta protegida, Desactivar/Reactivar segun su estado), mas Explorador / copiar. Las acciones generales siguen arriba.
- **Iconos de las apps** en Aplicaciones (16 px, sutiles): DisplayIcon, icono MSI, .exe de la carpeta o App Paths; carga por tandas sin congelar la tabla.

## [0.6.4] - 2026-11-22

### Corregido
- **Actualizaciones sin cortes ni fallos falsos:** se quito el limite fijo de 240 s que mataba winget mientras el instalador seguia (caso real: Antigravity IDE). Ahora se espera con la fase visible (descargando / instalando + minutos) y nunca se interrumpe una instalacion iniciada.
- **Cerrar WinOptiAI durante una actualizacion ya no la rompe:** winget queda protegido del cierre total y su salida va a `%LOCALAPPDATA%\WinOptiAI\logs` (no a una tuberia), asi termina aunque la app se cierre.
- **"Sin actualizacion aplicable" (0x8A15002B) ya no cuenta como fallo.**

### Rendimiento
- **Descargas a la velocidad real de la conexion:** winget usa descarga directa (WinINet) en vez de Optimizacion de distribucion, que se quedaba 60 s sin avanzar (0x80D02002) antes de reintentar. Se respalda la configuracion previa de winget.
- **AI Boost nunca compacta ni frena instaladores** (`winget`, `msiexec`, `*.tmp`, `setup`, `install`, `update`).

### Agregado
- **Aviso de apps abiertas antes de actualizar:** si el programa esta abierto, se pide cerrarlo (el instalador fallaria o se quedaria esperando).

## [0.6.3] - 2026-11-21

### Corregido
- **Ultimo uso de aplicaciones:**
  - Ya no marca "Hoy" a programas que solo tienen procesos de fondo; solo cuentan las apps con ventana abierta.
  - Lee `JumplistData` (mas reciente que UserAssist) y resuelve los accesos directos `.lnk`.
  - Reconoce los perfiles de navegador y las suites (Microsoft 365, Stata, Power BI, Zoom, Teams).

### Agregado
- **Aplicaciones:**
  - Seleccion multiple con "Actualizar seleccionadas" y nuevo boton "Actualizar todas" (winget, una por una, cancelable).
  - El lote omite entornos de desarrollo y saltos de version mayor.
- **Vigia diario:**
  - Revisa a las 9, 14 y 19 h si hay apps por actualizar o temporales acumulados.
  - Avisa con notificacion de Windows y en la campana; solo lectura, nunca actua solo.

## [0.6.2] - 2026-11-21

### Corregido y Mejorado (Columnas Redimensionables, UserAssist sin UAC, winget Automatico y Elevacion UAC)
- **Tablas y Arboles Redimensionables + Scroll Horizontal (`widgets.py`, `theme.py`, `sre_policy.py`, todas las vistas):**
  - Las 10 tablas y arboles (`Aplicaciones`, `Inicio Windows`, 5 sub-modos + 3 vistas de `Almacenamiento`, `Procesos` + MCP, `Termica/BIOS` y `Resumen`) ahora usan `QHeaderView.ResizeMode.Interactive` con `stretchLastSection(False)` y anchos minimos calculados dinamicamente con `QFontMetrics` para no recortar encabezados ni nombres de apps.
  - Scroll horizontal suave (`ScrollPerPixel`) estilo TRODAI `0px`, ajuste automatico al hacer doble clic en cualquier separador de columna, tooltips completos al pasar el cursor (`apply_table_tooltips`/`apply_tree_tooltips`), persistencia automatica por tabla/modo en `config.json` y `setSortIndicator(-1, AscendingOrder)` para preservar el orden por prioridad (`ACTUALIZAR` y `DESACTIVAR` arriba).
- **Telemetria Real de `ULTIMO USO` sin UAC (`usage_telemetry.py`, `app_manager.py`):**
  - Lectura de `HKCU\...\Explorer\UserAssist` (decodificacion ROT13, expansion de KNOWNFOLDERIDs y AUMIDs/accesos directos) en Modo Estandar sin requerir UAC.
  - Eliminado el respaldo por `st_atime` que marcaba falsamente `"Hoy"` tras escaneos de antivirus/indexador; normalizacion `"++"` (`Notepad++` vs `Notepad`), limpieza de comillas en `InstallLocation`, bloqueo de falsos positivos por palabras genericas y respaldo honesto `Inst. YYYY-MM-DD` o `Sin registro`.
- **Actualizaciones `winget` Encadenadas (`apps_view.py`):**
  - `Escanear Aplicaciones` encadena automaticamente `check_app_updates_winget` mostrando `REVISANDO` / `Consultando...` mientras consulta y `SIN REVISAR` (nunca `AL DIA` falso) si `winget` no esta disponible.
- **Correccion Critica de "Elevar Admin" (`win32_bridge.py`, `main_window.py`, `app.py`, `single_instance.py`):**
  - `run_elevated_command(..., track=False, directory=...)` protege el PID de la instancia elevada mediante `protect_child_pid` en lugar de añadirlo a `_TRACKED_CHILDREN`, evitando que `terminate_app_child_processes()` lo cierre con `TerminateProcess` al salir la instancia estandar.
  - Handles de 64 bits endurecidos en `_kernel32_proc()`, espera `--elevated-relaunch` ampliada a `30 s` y manejo de `ERROR_ACCESS_DENIED (5)` en `SingleInstanceLock`.
- **Verificacion:** `148/148` pruebas aprobadas (`tests/test_v062_tables_and_usage.py`).

## [0.6.1] - 2026-11-20

### Corregido y Mejorado (Barra de Tareas, Anillos 2x2 Claros, Ejes Completos, Tipografia y Tour 7 Pasos)
- **Identidad en Barra de Tareas y Bandeja (`app.py`, `installer.iss`, `system_tray.py`):**
  - Fijado `SetCurrentProcessExplicitAppUserModelID("TRODAI.WinOptiAI")`, icono de ventana con `assets/icons/winoptiai.ico` (Hexa-Vault a color) y `AppUserModelID` + `ChangesAssociations=yes` + refresco `ie4uinit.exe -show` en el instalador Inno Setup.
  - Tooltip de bandeja simplificado a `"WinOptiAI"`.
- **Panel Salud 2x2 Legible en Modo Claro (`history_charts.py`, `overview_view.py`):**
  - Añadido `css_qcolor()` para traducir valores `rgba(...)` sin caer en negro sobre modo claro.
  - Cuadricula radial **2x2** adaptable (`RAM`, `DISCO C:`, `CPU` y 4.o medidor dinámico `TEMP. CPU` / `MEM. VIRTUAL`) con detalle compacto debajo de cada anillo.
- **Graficas, Leyendas y Tarjetas KPI Sin Recortes (`history_charts.py`, `widgets.py`, `theme.py`, `i18n.py`):**
  - Calculo dinamico `_layout_metrics(fm)` en `TimeSeriesChart` y `FreedSpaceChart` para que el eje Y (`43.91 GB`, `128 GB`) y marcas X (`02:51 ... ahora`) nunca se recorten ni solapen.
  - `_FreedLegend` con altura de fila dinamica, `HistoryPanel.legend_lbl` en fila propia (`Caption`), `StatusTag` con politica `Fixed` y tarjetas KPI compactas (`14px` y titulos breves `RAM`, `Disco C:`, `CPU / Temp`, `SRE Auto`).
- **Jerarquia Tipografica TRODAI Estricta (`theme.py`, vistas y dialogos):**
  - Pesos unificados en `Space Grotesk` (`700` titulos, `500` botones, `400` cuerpo, `300` secundarios; cero `600`/`DemiBold`) y conversión de textos narrativos/resumenes/banners/guias de `MonoValue` a `CardTitle` / `BodyText`.
- **Barra Superior Minimalista y Tour Guiado Actualizado (`main_window.py`, `tour_dialog.py`, `onboarding_check.py`):**
  - Intercambio limpio: tema (`TopUtilityBtn`, `30x28`) e idioma (`TopLangCombo`, `52x28`) discretos arriba a la derecha; badge `MODO ESTANDAR` / `ADMIN UAC` y boton `Elevar Admin` en el pie lateral.
  - Tour Guiado ampliado a **7 pasos** cubriendo todas las pestañas (`Resumen`, `Almacenamiento + Treemap opaco + ULTIMO USO`, `Procesos e IA`, `Termica y BIOS`, `Aplicaciones winget`, `Inicio Inteligente` y `Prueba Rapida`) con **6 verificaciones diagnósticas** en el chequeo inicial.
  - Nueva suite de regresion en `tests/test_v061_ui_polish.py` (`144/144` pruebas aprobadas).

## [0.6.0] - 2026-11-20

### Agregado y Redisenado (Identidad Corporativa TRODAI + 6 Pestanas)
- **Identidad Grafica Corporativa TRODAI (`theme.py`, `widgets.py`, `system_tray.py`, `build_exe.py`, `assets/icons/`):**
  - **WinOptiAI · by TRODAI** adopta oficialmente el isotipo **Hexa-Vault Sentinel** (`brand.svg`, `trodai_favicon.svg`, `winoptiai.ico`, icono octogonal de bandeja de alto contraste y banners `wizard_large.bmp` / `wizard_small.bmp` del instalador Inno Setup).
  - Nueva paleta corporativa **Obsidian Navy (`#0A0F1D`) / Crisp White (`#F8FAFC`)** con acentos **Cyber Cyan (`#0EA5E9`)** y **Governance Blue (`#3B82F6`)**, mas tipografias embebidas **`Space Grotesk`** + **`JetBrains Mono`** y lienzo Blueprint arquitectonico `0px`.
- **Primera Pagina (`Resumen`) Sin Scroll, Semáforos Visuales y Mas Graficas (`overview_view.py`, `history_charts.py`):**
  - Eliminado el scroll vertical a `980x650` mediante cabecera eficiente, **4 tarjetas KPI en una sola fila** con señales **Semaforo** (verde/ambar/rojo legible sin neon) y tira compacta clicable **`SEMAFORO` (`RAM · Disco · Termica · Apps · Inicio`)**.
  - Nuevo panel **`SystemGaugesWidget`** con 3 medidores radiales (`RAM %`, `Disco C: %`, `CPU %`) y estado global junto al historial `24 h / 7 d` en `Cyber Cyan` / `Governance Blue`.
- **Administrador de Aplicaciones (`apps/app_manager.py`, `ui/views/apps_view.py`):**
  - Inventario combinado **Registro + `winget`** con fecha de **`ULTIMO USO`** real, verificacion de nuevas versiones (`Buscar Actualizaciones`), actualizacion en 1 clic (`winget upgrade`), desinstalacion segura protegiendo OS/antivirus/WinOptiAI y limpieza opcional de restos en `AppData` hacia Cuarentena.
- **Inicio de Windows Inteligente (`apps/startup_manager.py`, `ui/views/startup_view.py`):**
  - Escaneo de entradas `Run`, carpetas `Startup` y `StartupApproved` cruzado con telemetria real BAM/Prefetch/RAM (`core/usage_telemetry.py`) para emitir sugerencias semaforo (`MANTENER`, `PAUSAR`, `DESACTIVAR`) y aplicar cambios **100% reversibles**.
- **Columna `ULTIMO USO` en Todas las Tablas y Nuevo Treemap Moderno Opaco (`treemap.py`, `storage_view.py`, `processes_view.py`):**
  - Columna **`ULTIMO USO`** cronologicamente ordenable (`Hoy`, `Ayer`, `Hace N d`, fecha ISO) en los 6 modos de Almacenamiento (`table`, `folder_tree`, `format_table`, `heavy_tree`), Procesos, Aplicaciones e Inicio.
  - `TreemapWidget` redisenado con fondo solido opaco, paleta arquitectonica de alta opacidad por categoria dominante, cabeceras nitidas, hover `2px` en `Cyber Cyan` y migas de ruta clicables (`jump_to_depth`).
- **Notificaciones de Actualizacion Endurecidas (`main_window.py`, `system_tray.py`):**
  - Reintento automatico si falla la red al arrancar (`+60 s`, `+5 min` y al restaurar desde bandeja), banner in-app descartable en ventana principal y globo de Windows clicable (`messageClicked`) directo al actualizador.

## [0.5.14] - 2026-11-19

### Agregado
- **Tooltips Explicativos `0px` en Toda la Interfaz (`core/help_catalog.py`, `ui/theme.py`, `ui/main_window.py` y vistas):**
  - Catalogo centralizado (`TOOLTIPS`) con explicaciones claras de 2-3 lineas (`Que hace`, `Mejora` y `Seguridad`) al pasar el puntero sobre pestanas de navegacion, barra superior, tarjetas de metricas, acciones de Almacenamiento (los 6 modos y botones contextuales), Procesos IA, Termica/BIOS y `Acerca de`.
  - Estilo `QToolTip` dedicado en `0px` acorde a Obsidian Acrylic (oscuro) y Alabaster Frost (claro).
- **Franja Desplegable "¿Que mejora esta seccion?" (`ui/widgets.py`, todas las vistas):**
  - Nuevo componente reutilizable `SectionBenefitStrip` (colapsado por defecto para no recargar el diseno en `980x650`) con boton `"Ver que mejora"` / `"Ocultar"` que explica que se consigue y que protecciones aplican en Resumen, Procesos, Termica/BIOS y dinamicamente en cada uno de los 6 modos de Almacenamiento.
- **Manual de Uso Interno en `Acerca de` (`ui/dialogs/about_updater_dialog.py`):**
  - `AboutUpdaterDialog` reorganizado en 2 pestanas (`Acerca de y Actualizaciones` + `Manual de Uso`) con 7 capitulos navegables (`Inicio y Resumen`, `Almacenamiento`, `Cuarentena`, `Procesos IA`, `Termica y BIOS`, `Bandeja y Tareas`, `Actualizaciones y Seguridad`).

## [0.5.13] - 2026-11-17

### Agregado
- **Notificacion Automatica de Actualizaciones (`main_window.py`, `system_tray.py`, `about_updater_dialog.py`, `sre_policy.py`):**
  - Consulta silenciosa de solo lectura contra GitHub Releases al arrancar (+5 s) y cada 12 horas en segundo plano (`auto_check_updates = True`), sin impacto en la apertura.
  - Al detectar un Release mas reciente: actualiza el boton lateral (`Nueva vX.Y.Z`), habilita acceso directo **`Actualizar a vX.Y.Z disponible`** en el menu de la bandeja, precarga las notas y el boton de descarga en `AboutUpdaterDialog`, registra en `audit.jsonl` y notifica en la campanita + globo de bandeja **una sola vez por version** (`last_notified_version`).

## [0.5.12] - 2026-11-17

### Corregido (Issue #1 de GitHub)
- **`RuntimeError: Internal C++ object (QPushButton) already deleted` al cerrar el Tour durante la Prueba Rapida (`tour_dialog.py`, `about_updater_dialog.py`):**
  - Capturado por el reporte de errores de `v0.5.11` (Issue `#1`): si el usuario cerraba el diálogo del Tour (`WA_DeleteOnClose`) antes de que terminara `run_new_pc_quick_check()` en `QThreadPool` (~3-9 s), el callback `_done()` intentaba habilitar `recheck_btn` ya eliminado en C++.
  - Protegidos todos los callbacks asincronos (`_on_check_progress`, `_done`, `_err` y actualización de `AboutUpdaterDialog`) con `shiboken6.isValid()` + bandera de cierre (`closeEvent`/`reject`) para ignorar actualizaciones sobre widgets ya liberados y guardar `onboarding_completed = True` aunque se cierre con `X`/`Esc`.

## [0.5.11] - 2026-11-17

### Agregado y Mejorado
- **Bandeja del Sistema Visible y Modos Sincronizados (`ui/system_tray.py`, `win32_bridge.py`, `main_window.py`):**
  - Icono geometrico multi-resolucion (`16/20/24/32 px`) con placa de alto contraste adaptable automaticamente a barra de tareas clara u oscura (`SystemUsesLightTheme`), evitando que se vea lavado o casi transparente.
  - Menu contextual muestra el estado/proceso en curso, checks exclusivos (`QActionGroup`) en el modo termico activo (`Perfil Termico: Frio/Equilibrado/IA Maxima`) e interruptores sincronizados para **`Guardia SRE Automatico`** y **`Tema Claro (Alabaster)`**.
- **Tour Rapido Guiado y Prueba Rapida de Equipo Nuevo (`core/onboarding_check.py`, `ui/dialogs/tour_dialog.py`, `sre_policy.py`):**
  - Tour interactivo de 5 pasos en tarjeta `0px` que recorre en vivo las pestanas principales en el primer arranque y se puede reabrir desde la barra lateral o `Acerca de` (`Tour y Prueba Rapida`).
  - El Paso 5 ejecuta una prueba rapida segura de solo lectura (~3-5 s en `QThreadPool`) que verifica CPU/RAM + calibracion SRE, disco/S.M.A.R.T./eventos 14d, sensores `pdh.dll` + plan de energia, BIOS/OEM/seguridad/reinicio pendiente (`has_windows_reboot_pending`), OneDrive local y Boveda.
- **Branding Propio del Instalador y Soporte SmartScreen (`scripts/build_exe.py`, `packaging/installer.iss`, `docs/INSTALL_GUIDE.md`):**
  - Nuevo icono geometrico `winoptiai.ico` con mayor contraste + generacion automatica de banners `wizard_large.bmp` (`164x314`) y `wizard_small.bmp` (`55x58`) en estilo `0px` Obsidian Acrylic para reemplazar la caja/disco azul generica de Inno Setup 6.
  - Soporte opcional de firma Authenticode (`WINOPTIAI_SIGN_PFX` / `WINOPTIAI_SIGN_SHA1` + `signtool.exe`) y guia clara en 1 clic frente al aviso *"Editor desconocido"* de SmartScreen.

## [0.5.10] - 2026-11-17

### Corregido
- **Falsas alarmas de "interfaz bloqueada" tras suspender el equipo:** el vigilante de bloqueos contaba el tiempo en que el portatil estuvo dormido y escribia en `crash.log` bloqueos de 482 s, 2 h y 5 h que no existieron. Ahora reconoce la suspension y solo registra bloqueos reales.

### Verificado
- Cierre total en la app instalada (v0.5.9): al salir no queda ningun proceso de WinOptiAI ni consolas iniciadas por la app, y la sesion se marca como cerrada correctamente.

## [0.5.9] - 2026-11-17

### Corregido (P0 - incidente 17/11: Autolimpiar duplicados sobre todo el disco)
- **Duplicados ya no toca programas.** La autolimpieza de la v0.5.7 movio a Cuarentena 164.273 copias identicas que no sobraban (bibliotecas de Python de uv, Anaconda y Python 3.13, DLL de Qt, `C:\Drivers`, datos de Teams, Zoom y navegadores), dejando esas instalaciones rotas. Todo se restauro (164.096 archivos; 176 que el propio programa ya habia recreado quedaron en la Boveda; 1 de Lenovo Vantage requiere administrador). Desde ahora Duplicados no recorre carpetas de programas, entornos, sistema ni configuracion (`AppData`, `Program Files`, `ProgramData`, `C:\Drivers`, `site-packages`, `.venv`, `node_modules`, Anaconda, carpetas ocultas, `_MEI` de PyInstaller) ni carpetas con marcas de instalacion (`.exe` con `.dll`, `pyvenv.cfg`, `conda-meta`).
- **Carpetas copiadas protegidas:** si dos carpetas tienen la misma estructura (muchos archivos identicos), sus grupos se marcan "PROTEGIDO: carpeta copiada" y nunca se proponen; siempre se conserva al menos una copia del usuario.
- **Autolimpiar pide confirmacion** con un resumen (copias, tamano, carpetas con mas copias y lo protegido) y ahora se puede **cancelar**.
- **Cerrar la app cierra todo:** antes se esperaban 3 s y la tarea seguia sin ventana (la autolimpieza siguio 12 minutos tras "Salir"). Ahora se cancelan todas las tareas en un punto seguro (lo hecho queda registrado), se cierran las consolas y procesos que inicio la app (PowerShell, DISM, CHKDSK, TRIM...) y, si algo siguiera activo, el proceso termina por completo. Se respetan el navegador, el Explorador, Configuracion y el actualizador. Si hay una reparacion DISM/SFC/CHKDSK en curso, se pide confirmacion.
- **Lo enviado a Cuarentena no reaparece:** la Boveda y los datos de la app quedan fuera de todos los escaneos (antes Arbol mostraba archivos de la propia Boveda).

### Agregado
- **Cuarentena instantanea:** tecla Supr, clic derecho, icono de caneca en cada fila o arrastrar archivos desde el Explorador a la pestana "Boveda Cuarentena". Sin abrir un proceso: suena la Papelera de Windows, la fila se desvanece, la pestana muestra el contador y aparece "Deshacer" durante unos segundos.
- **Sin reescanear tras cada accion:** lo movido se quita de la lista (Duplicados, Arbol, Huerfanos, Temporales, Hardlink).
- **Microprocesos:** la Boveda registra por lotes (cada 50 elementos; los lotes masivos de temporales cada 500), Duplicados recuerda las huellas BLAKE3 ya calculadas (`hash_cache.sqlite`) y "Guardar Pausa" funciona tambien en Duplicados y Arbol ("Retomar Sesion" los relanza sin repetir lo calculado).
- **Restauracion masiva** (`restore_items_bulk`) y copia de seguridad previa COMPLETA de las autolimpiezas (`snapshot_full.jsonl`).
- Animaciones sobrias (filas, aviso, contador de la Boveda, acercamiento en el mapa) que respetan "Mostrar animaciones en Windows".
- `SECURITY.md`: politica de seguridad y como reportar vulnerabilidades de forma privada.

## [0.5.8] - 2026-11-17

### Agregado
- **Monitoreo grafico con historial en Resumen:** nuevo panel "Monitoreo e historial" con tres pestanas.
  - *Historial RAM y CPU:* graficos de las ultimas 24 h o 7 dias con la RAM libre (y la linea del umbral SRE calibrado) y el uso de CPU. Sobre la misma linea de tiempo se marcan los eventos del registro: **B** AI Boost, **L** limpiezas, **D** depuraciones de Cuarentena y **E** informes de error. Al pasar el cursor se ven los valores de ese minuto (RAM, CPU, temperatura, disco libre y RAM de la propia app) o el detalle del evento. Un resumen indica la RAM libre minima, la CPU promedio, el porcentaje del tiempo bajo el umbral y cuantos AI Boost hubo.
  - *Espacio liberado:* area acumulada del espacio en disco que reporto liberar cada limpieza, por tipo (temporales, duplicados, Cuarentena y OneDrive), con totales historicos y de los ultimos 7 dias. AI Boost no se suma aqui porque libera RAM, no disco.
  - *Registro de operaciones:* la tabla de siempre.
- **Historial local y acotado (`metrics.sqlite`):** un punto por minuto (promedio de las lecturas de 2 s) mientras la app esta abierta, tambien minimizada en la bandeja. Se guardan como maximo 7 dias (~10 000 filas) y todas las lecturas y escrituras ocurren fuera del hilo grafico. Graficos dibujados con QPainter propio: monocromo, lineas de 1 px, esquinas rectas.

### Corregido
- **Boveda: archivo suelto "bloqueado" que no se borraba.** Los elementos de un solo archivo (por ejemplo, un `.rar` enviado a Cuarentena desde Arbol) se trataban como carpeta al depurar: nunca se eliminaban, se informaban como "abiertos por otro programa" y su tamano quedaba en 0. Ahora se eliminan normalmente.
- **Eventos duplicados en el registro (AI Boost repetido el 16/11 a las 22:45:35):** habia dos copias de WinOptiAI abiertas a la vez; cada una detecto la presion de RAM y ejecuto y registro su propio AI Boost (y ambas se pisaban el archivo de notificaciones). Ahora la app es de **instancia unica**: si se abre de nuevo, la ventana ya abierta pasa al frente. El relanzamiento como Administrador espera a que la copia anterior cierre. Ademas, el registro descarta una linea identica a la anterior escrita hace menos de 2 s, y los graficos cuentan una sola vez los duplicados ya guardados.

### Cambiado (interfaz)
- Tarjetas de metricas de Resumen mas compactas y vista desplazable, para que los graficos conserven una altura legible en la ventana minima (980x650).

## [0.5.7] - 2026-11-17

### Corregido
- **"Whoops, something went wrong!" al enviar un informe a GitHub.** El informe viajaba en la direccion web (hasta 7.600 caracteres); sin sesion iniciada, GitHub redirige al inicio de sesion repitiendo esa direccion y con ~5.900 caracteres responde error 500 (reproducido el 17/11). Ahora la direccion lleva un resumen de hasta 3.000 caracteres, el informe completo queda en el portapapeles y en `%LOCALAPPDATA%\WinOptiAI\reports`, y un aviso explica los pasos (iniciar sesion, pegar con Ctrl+V, pulsar Create).
- **"Guardar Pausa" solo donde funciona:** unicamente la limpieza de temporales (y su reanudacion) guarda un punto exacto para retomar. En las demas tareas el boton no hacia nada y la tarea seguia corriendo; ahora solo aparece cuando la tarea lo admite (barra superior y centro de notificaciones).

## [0.5.6] - 2026-11-17

### Cambiado (interfaz)
- **Botones nunca recortados:** auditoria automatica de todas las vistas y dialogos en modo oscuro y claro (1200x760 y ventana minima 980x650) encontro 184 casos en 14 botones. Corregidos con filas que pasan a una segunda linea (pestanas de Almacenamiento, acciones de Acerca de y de Termica), botones adaptativos en la barra superior (texto largo o corto segun el espacio, con el texto completo en el tooltip), dialogos redimensionables en lugar de tamano fijo y subtitulos con ajuste de linea. Una prueba de regresion recorre todas las vistas en ambos temas.
- **Acciones de cada pestana con color propio:** restaurar/restablecer en salvia, mover a Cuarentena/Papelera/hardlink en ambar y eliminar definitivo/cerrar procesos en oxido (tonos apagados de la paleta). Las pestanas de modo tienen un estilo de pestana distinto (subrayado al activarse).
- **Panel superior con bordes semirredondos** (resto de la interfaz sigue con esquinas rectas).
- Barra lateral algo mas ancha para "Acerca de y Actualizaciones"; tarjetas de perfil termico con titulo y etiqueta apilados; "Autolimpiar" de Duplicados deja de competir con la accion principal.

## [0.5.5] - 2026-11-16

### Corregido
- **OneDrive Nube: error `AADSTS50011` al iniciar sesion.** La app enviaba `http://localhost:<puerto>/callback` y Microsoft lo rechazaba si el registro tenia `http://localhost` (Entra ID ignora el puerto pero compara la ruta). Ahora usa `http://localhost:<puerto>`, que coincide con el registro indicado en la guia; la guia del dialogo lo aclara.
- **Error al guardar notificaciones simultaneas:** dos avisos a la vez (p. ej. AI Boost automatico) compartian el archivo temporal `notifications.tmp` y el segundo fallaba con `FileNotFoundError`, mostrando el aviso de error. Cada escritura atomica usa ahora un temporal unico.

## [0.5.4] - 2026-11-16

### Agregado
- **Mapa jerarquico (treemap) en Arbol y Formatos (`ui/treemap.py`):** bloques proporcionales al peso de cada carpeta, con sus subcarpetas visibles dentro; clic para entrar, "Subir" para volver, doble clic o menu para abrir en el Explorador. Estilo monocromo con lineas de 1 px y bordes rectos.
- **Pestana "Archivos mas pesados":** top 100 del analisis o agrupado por extension (desplegable, hasta 30 archivos por extension), filtro por tipo (Video, Documentos, Datos y Codigo, Correo, etc.) o por extension. Doble clic abre la carpeta en el Explorador con el archivo seleccionado; menu con "Copiar ruta" y "Enviar a Cuarentena" (con confirmacion).
- Nuevas categorias: Stata/SPSS/R/SIG, Outlook (`.pst`/`.ost`), maquinas virtuales, registros y temporales.

### Corregido
- **OneDrive ignorado en Arbol y Duplicados:** OneDrive marca sus carpetas con el atributo `UNPINNED` aunque esten en disco y los escaneos las trataban como "solo en la nube", omitiendo todo su contenido. Ahora solo se omiten carpetas que realmente requieren la nube para listarse; cada archivo se sigue protegiendo igual (nunca se hidrata).
- **Boveda de Cuarentena: elemento que no se podia borrar.** Los lotes con archivos de solo lectura o rutas de mas de 260 caracteres fallaban en silencio y quedaban a medias. La purga ahora quita el atributo de solo lectura, usa rutas largas, informa los archivos que siguen bloqueados (y conserva el registro con el tamano restante) y, al vaciar toda la Boveda, elimina tambien restos sin registro de purgas anteriores.

## [0.5.3] - 2026-11-16

### Corregido (P0 - "No responde" al terminar Arbol y Formatos)
- **Render del arbol sin limite (`storage_view.py`):** al terminar el analisis se creaban de golpe hasta 40 subcarpetas x 5 niveles (cientos de miles de items en un disco completo) y luego se ordenaban en el hilo GUI; la app llego a ~1,5 GB de RAM y Windows la cerro por bloqueo (Visor de eventos, Application Hang 1002, 16/11 19:03). Ahora la carga es perezosa: raiz + primer nivel, y cada carpeta carga sus hijos al expandirla; orden inicial por PESO.
- **Memoria del analizador (`tree_analyzer.py`):** solo se conservan las 60 subcarpetas mas pesadas por nivel (los totales siguen siendo completos) y el top-100 de archivos pesados usa un heap acotado.
- **Progreso congelado (`workers.py`):** el limitador de senales descartaba la ultima etapa ("Analizando DumpStack.log" quedaba fijo); ahora tambien emite cada vez que sube el porcentaje.

### Agregado
- **Aviso "WinOptiAI se cerro inesperadamente" con envio de informe:** tras cualquier cierre inesperado (fallo nativo, bloqueo terminado por Windows o fin de tarea) aparece al abrir la app un dialogo tipo Windows que pregunta si enviar el informe. Errores de Python no controlados muestran el aviso en el acto (una vez por error, maximo 3 por sesion).
- **Envio a GitHub Issues revisado por el usuario (`core/crash_reporter.py`):** el informe se anonimiza (usuario de Windows, equipo, organizacion de OneDrive, correos), se muestra completo en "Ver informe" y solo al pulsar "Enviar informe" se abre `github.com/dairo707-maker/WinOptiAI/issues/new` precargado; el texto completo queda en el portapapeles. Nada se envia automaticamente ni hay credenciales en el .exe. Tambien disponible en Diagnostico, opcion "Enviar a GitHub".
- **Reinicio automatico tipo Office (`RegisterApplicationRestart`):** en el .exe, si Windows termina la app tras al menos 60 s abierta, la reabre con `--crash-restart` y el aviso sale de inmediato (no se reinicia por actualizaciones ni reinicios del sistema).
- **Vigilante de bloqueos (`crash_guard.py`):** si el hilo GUI no responde durante 8 s, vuelca las pilas de todos los hilos en `crash.log`; la consulta del Visor de eventos incluye ahora los bloqueos (ID 1002).

## [0.5.2] - 2026-11-16

### Corregido (P0 - causa raiz real del cierre `0xc0000005`)
- **Recursion infinita al ordenar tablas/arbol (`ui/widgets.py`):** `NumericTreeItem.__lt__` y `NumericTableItem.__lt__` llamaban a `super().__lt__()` cuando la columna no tenia valor numerico; en PySide6 eso vuelve a despachar al override de Python hasta desbordar la pila (`access violation` en `shiboken6.abi3.dll`, offset `0x2fa09`). Ocurria cada vez que terminaba un analisis de **Arbol y Formatos** (orden por la columna CARPETA) o al ordenar columnas mixtas. Capturado por `crash.log` (v0.5.1) el 16/11 a las 17:37 y reproducido de forma aislada. Ahora la comparacion de texto es propia y nunca invoca a Qt.

### Corregido (auditoria de codigo)
- **Seguridad de datos en Almacenamiento (`storage_view.py`):** un escaneo que terminaba mientras el usuario estaba en otro sub-modo dibujaba sus filas en la tabla compartida con indices de otra lista; una accion posterior (p. ej. "Enviar a Cuarentena" en Huerfanos) podia actuar sobre archivos equivocados. Cada `_render_*` solo dibuja si coincide el modo activo; los datos se conservan para cuando el usuario vuelva.
- Tras limpiar temporales o huerfanos ya no se relanza el analisis del modo *actual* (abria un selector de carpeta inesperado en Duplicados/Arbol); solo se reescanea el modo de origen.
- La carpeta de Duplicados y la de Arbol se fijan al lanzar cada analisis (`dup_root` / `tree_root`); antes un segundo analisis podia cambiar la carpeta del primero.
- **Hardlink NTFS (`duplicate_finder.py`):** re-verificacion de tamano + BLAKE3 de cada copia justo antes de enlazar (evita perder datos de un archivo editado despues del escaneo) y confirmacion explicita Si/No con advertencia en la interfaz.
- **Vista previa de duplicados:** lee solo los primeros 3500 bytes (antes cargaba el archivo completo en memoria en el hilo GUI), limita imagenes a 25 MB y nunca previsualiza archivos OneDrive solo-en-la-nube.
- **Rendimiento con muchos archivos (`workers.py`):** maximo ~10 senales de progreso por segundo por tarea (antes una por archivo, saturando el event loop).

### Cambiado
- Maximo **2 procesos de almacenamiento simultaneos** (escaneos/limpiezas); el tercero se rechaza con aviso claro.

## [0.5.1] - 2026-11-16

### Corregido (P0)
- **Crash nativo `0xc0000005` en `shiboken6.abi3.dll` al usar "Acciones Automaticas" (`thermal_bios_view.py`):**
  - El slot `clicked` de un `QPushButton` incrustado con `setCellWidget` reconstruia sincronamente la tabla (`setRowCount`), y `backup_power_scheme()` + `execute_audit_action()` (UAC / `ShellExecuteW` / PowerShell) se ejecutaban en el hilo UI, bombeando mensajes de forma reentrante dentro del slot.
  - Ahora respaldo + accion corren en `run_async` (QThreadPool); las escrituras de configuracion y `audit.jsonl` quedan en el hilo UI; el re-render se difiere y agrupa con `QTimer.singleShot(0, ...)`; los botones viejos se desconectan y retiran con `removeCellWidget` (`deleteLater`); doble clic ignorado mientras la accion esta en curso.
  - Aviso explicito cuando `CHKDSK` / `DISM` / `SFC` / WinSxS / Defrag / TRIM siguen corriendo en una consola elevada desacoplada.
  - `detect_active_servicing_processes()` (`bios_auditor.py`): si ya hay un `Dism.exe` / `DismHost.exe` / `sfc.exe` activo, WinOptiAI no encola otra accion `DISM + SFC` ni `WinSxS` y lo indica al usuario.
- **Blindaje general (`main_window.py`, `notifications_drawer.py`, `win32_bridge.py`):**
  - Senales de `AsyncTask` conectadas con `Qt.QueuedConnection` explicita y workers finalizados retenidos un ciclo del event loop antes de liberarse.
  - Re-renders del cajon de notificaciones disparados desde botones hijos diferidos con `QTimer.singleShot(0, ...)`; widgets retirados con `hide()` + `deleteLater()`.
  - `run_elevated_command()` inicializa COM (STA) en el hilo llamador, requisito de `ShellExecuteW` fuera del hilo principal.

### Agregado
- **Detector de cierres inesperados y telemetria post-mortem local (`core/crash_guard.py`, `app.py`, `main_window.py`, `dialogs/crash_report_dialog.py`):**
  - `faulthandler` (todos los hilos) + `sys.excepthook` + `threading.excepthook` + `qInstallMessageHandler` escriben en `%LOCALAPPDATA%\WinOptiAI\crash.log` (rotacion a 1 MB) con fecha, version, traceback y ultimos eventos.
  - Marcador `session_lock.json` (PID, version, inicio, latido 60 s, `clean_exit`) marcado limpio en `closeEvent`, salida desde bandeja y `aboutToQuit`.
  - Si la sesion previa no cerro limpiamente: evento en `audit.jsonl`, notificacion `ERROR` prioritaria en la campanita, consulta de solo lectura de eventos `APPCRASH` (ID 1000) de `WinOptiAI.exe` y boton `Diagnostico` en Notificaciones y Acerca de para ver, abrir o copiar el informe. Sin envio a servicios externos.
- **Casilla tri-estado "Seleccionar todo" en Almacenamiento (`storage_view.py`, `i18n.py`, `theme.py`):**
  - Disponible en `Temporales`, `Duplicados`, `Huerfanos`, `Cuarentena` y `OneDrive`; oculta en `Arbol y Formatos`; sincronizada con la seleccion manual y el cambio de sub-modo; muestra `N de M seleccionados | tamano`.
  - El borrado sigue pasando por `QuarantineVault` / `safety_guard.py` sin cambios.

## [0.5.0] - 2026-11-16

### Agregado y Mejorado (Auditoria Experta v0.5.0)
- **Control Cooperativo de Procesos y Sesiones Retomables (`core/task_control.py`, `workers.py`, `main_window.py`, `notifications_drawer.py`, `junk_scanner.py`):**
  - Nuevos controles globales en barra superior y panel de Tareas: **`Pausar` / `Reanudar`**, **`Guardar Pausa`** (persiste el progreso pendiente en `%LOCALAPPDATA%\WinOptiAI\sessions\<id>.json` tras asegurar en Cuarentena lo ya procesado) y **`Cancelar`**.
  - Nuevo boton **`Retomar Sesion (N)`** y lista interactiva de sesiones guardadas para continuar limpiezas largas tras cerrar o reiniciar el equipo (`resume_junk_session()`).
  - Cancelacion cooperativa tambien integrada en escaneo de temporales, duplicados BLAKE3 (`duplicate_finder.py`), arbol de almacenamiento (`tree_analyzer.py`) y OneDrive local (`onedrive_optimizer.py`).
- **Diagnostico Profundo de Disco S.M.A.R.T., Eventos NTFS/WHEA e Integridad OS (`thermal_bios/bios_auditor.py`, `thermal_bios_view.py`):**
  - Telemetria real S.M.A.R.T. NVMe/SSD (`Wear`, `Temperature`, `ReadErrorsTotal`, `WriteErrorsTotal`, `PowerOnHours`) y conteo de errores criticos `Disk` / `Ntfs` / `stornvme` / `WHEA-Logger` de los ultimos 14 dias.
  - Remediaciones en 1 clic con elevacion UAC: **`CHKDSK C: /scan`**, **`DISM /RestoreHealth + sfc /scannow`** y **`DISM StartComponentCleanup`** (limpieza de WinSxS).
  - Nuevas rutas profundas de limpieza (`junk_scanner.py`, `safety_guard.py`): `Windows\SoftwareDistribution\Download`, `DeliveryOptimization`, `VS Code CachedData` y bloqueos temporales `HuggingFace .locks`.
- **Auditoria UEFI/OEM, Seguridad Hardware y Verificacion Termica (`thermal_bios/`, `bios_auditor.py`):**
  - Alerta automatica si el BIOS tiene mas de 2 anos de antiguedad con deteccion multi-OEM (`Lenovo Vantage`, `Dell Command Update`, `HP Support Assistant`, `MyASUS`).
  - Auditoria de postura de seguridad: **TPM 2.0**, **BitLocker**, **HVCI / Integridad de memoria (Core Isolation)** y **Inicio Rapido (`HiberbootEnabled`)** con accion 1-clic `disable_fast_startup`.
  - Lectura de verificacion post-aplicacion via `powercfg /q` en `apply_thermal_profile()`.
- **Proteccion Activa en `AI Boost`, CPU% en Vivo y Retencion 30d (`process_manager.py`, `win32_bridge.py`, `safety_guard.py`, `installer.iss`):**
  - `run_ai_boost()` protege ahora su propio PID, la ventana en primer plano activa (`get_foreground_pid()`) y agentes IA/IDE (`AI_FOREGROUND_AGENTS`).
  - `list_top_processes()` mantiene cache de handles `psutil.Process` para reportar consumo real `% CPU` por proceso.
  - Expiracion automatica en arranque (`_phase2_warmup`) de lotes `Basura:*` en Cuarentena con mas de 30 dias (`purge_expired_items()`).
  - Escudo `[Code] PrepareToInstall` en Inno Setup 6 para detectar instancias elevadas de `WinOptiAI.exe` antes de sobrescribir binarios y escrituras atomicas compartidas (`atomic_write_text`).

## [0.4.2] - 2026-11-16

### Corregido y Optimizado
- **Eliminacion del Cuello de Botella Restart Manager en Limpieza Masiva (`junk_scanner.py`, `workers.py`):**
  - Se detecto que `_filter_unlocked_binary()` sobre 150,000+ archivos temporales ejecutaba miles de sesiones COM/RPC a `Rstrtmgr.dll` antes de mover el primer archivo y quedaba clavado en `5%` sin activar la ETA.
  - Para directorios masivos (`> 400` archivos) ahora usa deteccion atomica nativa NTFS (`WinError 32` / `PermissionError` en microsegundos al intentar `os.replace`), reusa el indice escaneado reciente (`_cached_eligible`), excluye la propia carpeta temporal `_MEIPASS` activa de PyInstaller, poda subcarpetas temporales vacias y pondera el `%` por cantidad real de archivos (de `6%` a `100%`) para mostrar tiempo restante real desde los primeros 2 segundos.
- **Oferta Directa de Elevacion Admin UAC en Limpieza Profunda (`storage_view.py`):** si la limpieza seleccionada incluye carpetas del sistema (`Windows\Temp`, `Minidump`, `WER`) en modo estandar, pregunta en 1 clic si se desea elevar por UAC o limpiar de inmediato las rutas de usuario.

## [0.4.1] - 2026-11-16

### Corregido
- **Relanzamiento Limpio PyInstaller en Auto-Actualizador y UAC (`updater.py`, `win32_bridge.py`):** al actualizar o elevar desde `--onefile`, el subproceso heredaba `_MEIPASS2` y `_PYI_APPLICATION_HOME_DIR` del proceso saliente ya borrado, provocando `Failed to load Python DLL ...\_MEI...\python311.dll` al reabrir. Ahora el script puente y `ShellExecuteW` limpian explícitamente todas las variables `_MEIPASS*` / `_PYI_*` para garantizar un arranque limpio en nueva carpeta temporal.

## [0.4.0] - 2026-11-16

### Agregado y Corregido
- **Optimizador Hibrido OneDrive Local + Nube (`onedrive_optimizer.py`, `storage_view.py`, `win32_bridge.py`):**
  - Nuevo 6to sub-modo **`OneDrive Nube`** dentro de Almacenamiento (ES/EN/PT en `i18n.py`).
  - **Modo Local (Files On-Demand):** detecta carpetas sincronizadas (`OneDriveCommercial` / `OneDrive`), protege automaticamente repositorios de codigo (`.git` / `.venv` / `node_modules`) y convierte archivos pesados/inactivos en placeholders `"Solo en la nube"` via Win32 `SetFileAttributesW` (`+U -P`) sin borrar nada.
  - **Modo Nube (Microsoft Graph OAuth 2.0 PKCE + Windows DPAPI):** soporta cuentas Personales (MSA) y Corporativas/Educativas (Entra ID) con Client ID configurable, tokens cifrados en disco con `CryptProtectData` (DPAPI), consulta de cuota `/me/drive`, deteccion de duplicados exactos sin descargas por `quickXorHash`/`sha256Hash`, exclusion de carpetas compartidas de terceros por defecto y envio seguro a la Papelera de OneDrive.
- **Auto-Actualizador Desacoplado Endurecido (`updater.py`):** reemplazado `timeout /t` (que fallaba silenciosamente sin consola por redireccion de stdin en procesos GUI) por espera real `ping -n` + `bridge.log` con deteccion de codigo de salida.
- **Guardado Atomico Resiliente (`safety_guard.py`):** reintentos breves ante bloqueos momentaneos de antivirus/indexador al reemplazar `manifest.json`.

## [0.3.3] - 2026-11-16

### Corregido y Optimizado
- **Limpieza Masiva de Temporales en Segundos (sin atasco al 5% ni esperas de horas) (`junk_scanner.py`, `safety_guard.py`):**
  - Se elimino la reescritura cuadratica $O(N^2)$ de `manifest.json` y el calculo redundante de SHA-256/Restart Manager archivo por archivo: ahora los temporales limpios se mueven en un unico lote reversible (`quarantine_batch_bundle`) con `os.replace` en NTFS y verificacion de bloqueos binaria divide-y-venceras (`_filter_unlocked_binary`), reduciendo decenas de miles de archivos de ~14 horas a segundos.
  - Se agrego barra de progreso real (de `5%` a `100%`) y tiempo restante estimado realista (`AsyncTask.eta_label()`) en todas las operaciones de Almacenamiento (temporales, duplicados, autolimpiador, hardlinks NTFS, arbol de carpetas, huerfanos y boveda de cuarentena).
- **Depuracion y Vaciado de Boveda Cuarentena (`storage_view.py`, `safety_guard.py`):** nuevo boton **Depurar / Vaciar Boveda** con eliminacion por lote `O(N)`.
- **Escaneo Rapido de Disco, Procesos y Hardware Real (`win32_bridge.py`, `process_manager.py`, `bios_auditor.py`):**
  - `os.scandir` de una sola llamada con `st_file_attributes` en los 4 motores de disco.
  - `detect_orphan_ai_workers` optimizado de ~7 s a `< 0.2 s` evitando leer `cmdline()` de procesos del sistema.
  - Correccion del ordenamiento en `Get-PhysicalDisk` excluyendo discos virtuales (`Msft Virtual Disk`) para mostrar correctamente la unidad NVMe fisica (`KINGSTON SNV3S1000G`).

## [0.3.2] - 2026-11-16

### Mejorado y Corregido
- **Contraste de Iconos en Tema Claro y Oscuro (`main_window.py`, `theme.py`):** al iniciar la app se sincroniza inmediatamente `icon_inverted` e `explorer_icon` en todas las vistas, corrigiendo los iconos oscuros sobre botones primarios oscuros y el tono tenue del boton de Explorador en modo claro.
- **Trazos de Boceto a Lapiz y Papel Medio Arrugado de Libreta (`assets/icons/*.svg`, `widgets.py`):** iconos SVG redibujados con doble trazo y sombreado sutil de lapiz tecnico, textura procedural cacheada de papel medio arrugado con pliegues y fibras organicas, cuadricula de cuaderno con guias mayores cada 120 px y doble margen vertical de libreta.
- **Activacion de Animaciones del Sistema:** guia/soporte para mantener activos los efectos visuales de Windows 11 (`MinAnimate`, `TaskbarAnimations`, `ClientAreaAnimation`).

## [0.3.1] - 2026-11-16

### Corregido y Mejorado
- **Actualizador Desacoplado con Proceso Puente Independiente (`updater.py`, `about_updater_dialog.py`):** al actualizar desde PyInstaller `--onefile`, `ShellExecuteW` lanza `apply_update.cmd` completamente fuera del Job Object padre, termina `WinOptiAI.exe` si sigue activo (`taskkill /F /T`), ejecuta `WinOptiAI-Setup.exe /SP- /SILENT /CURRENTUSER` preservando la ruta de instalacion y reabre WinOptiAI automaticamente al finalizar.
- **Aviso de Tareas Activas y Barra de Progreso % en Actualizacion:** antes de actualizar, verifica tareas en ejecucion mostrando su nombre y `%`; durante la descarga muestra barra `0–100%` y MB descargados en tiempo real.

## [0.3.0] - 2026-11-16

### Agregado y Mejorado
- **Concurrencia RAM-Aware y Progreso % en Segundo Plano (`workers.py`, `main_window.py`):** ejecucion simultanea de hasta 4 tareas en segundo plano mientras la RAM libre sea >= `1.0 GB`, sin bloquear otras vistas/acciones y con porcentaje real (`0-100%`) por tarea.
- **Campana Moderna y Centro de Notificaciones (`notifications.py`, `notifications_drawer.py`):** boton campana SVG con contador de no leidas en la barra superior, panel desplegable con barras de progreso individuales, historial persistente de tareas/sugerencias y eliminacion individual o masiva manual.
- **Asesor Periodico de Baja Frecuencia (`PeriodicAdvisor`):** verifica cambios relevantes cada 15 min (con enfriamiento de 2 horas por categoria) sin saturar al usuario.
- **Estetica Papeleria / Cuaderno hecho a Lapiz (`widgets.py`, `theme.py`, `assets/icons/*.svg`):** fondo de papel cuadriculado (`NotebookCanvas`, 24px con linea de margen), trazos de boceto a lapiz en todos los iconos SVG y conmutador Claro/Oscuro minimalista con iconos de sol y luna (`sun.svg` / `moon.svg`).
- **Permisos UAC bajo Demanda (`main_window.py`, `junk_scanner.py`, `safety_guard.py`):** soporte para elevar a Administrador al limpiar residuos de Windows (`Windows\Temp`, `Minidump`, `WER\ReportArchive`) manteniendo intactas las listas blancas del sistema operativo.

## [0.2.2] - 2026-11-16

### Agregado y Corregido
- **Copias de seguridad previas automaticas (`PreOpBackupManager`):** antes de cada optimizacion termica/energia, AI Boost o limpieza de almacenamiento, WinOptiAI guarda un respaldo `.pow` del plan de energia activo o instantanea `snapshot.json` en `%LOCALAPPDATA%\WinOptiAI\Backups` y registra el respaldo en el historial.
- **Indicador explicito de reinicio y retiro de pendientes en Auditoria (`bios_auditor.py`, `thermal_bios_view.py`):** columna `REINICIO` en cada recomendacion (*NO (inmediato)* vs *SI (reinicia a UEFI / tras driver)*), confirmacion explicita antes de reiniciar a UEFI, eliminacion automatica de la lista de pendientes al ejecutarse y registro inmediato en el historial de operaciones.
- **Hora local sincronizada con Windows (`sre_policy.py`, `safety_guard.py`, `overview_view.py`):** todas las marcas de tiempo en registros, cuarentena, copias de seguridad e historial usan la hora local exacta del sistema.

## [0.2.1] - 2026-11-16

### Corregido
- **Conectividad HTTPS del Auto-Actualizador en binario compilado (`build_exe.py`, `updater.py`):** se priorizan las DLLs `libssl-3-x64.dll` y `libcrypto-3-x64.dll` propias de Python en PyInstaller (evitando colisiones con otras instalaciones en `PATH`) y se agrega respaldo nativo con `curl.exe` SChannel de Windows 11, ademas del mensaje claro *"No hay actualizacion disponible: ya tienes la version mas reciente"*.
- **Cierre limpio en actualizaciones (`installer.iss`, `about_updater_dialog.py`):** `PrepareToInstall` termina `WinOptiAI.exe` antes de sobrescribir archivos y el dialogo invoca `_quit_app()` al relanzar el instalador.

## [0.2.0] - 2026-11-16

### Agregado
- **Perfilador Universal Multi-Hardware (`bios_auditor.py`):** deteccion dinamica de CPU (Intel/AMD/ARM64), GPU (NVIDIA/AMD/Intel), tipo de disco (NVMe/SSD/HDD), RAM total con calibracion dinamica SRE y acciones automaticas 1-clic directamente desde la tabla de Auditoria.
- **Telemetria en Tiempo Real (`telemetry.py`):** lectura independiente de idioma via `pdh.dll` de frecuencia real (GHz), Turbo Boost (%), carga por nucleo y sensores termicos ACPI/NVMe (con lectura elevada UAC bajo demanda).
- **Vista Previa y Autolimpiador Inteligente de Duplicados (`storage_view.py`, `duplicate_finder.py`):** previsualizacion de imagenes, texto y binarios, selector automatico (*mas antiguo*, *mas reciente*, *ruta mas corta*, *fuera de Descargas*) y autolimpieza hacia Cuarentena.
- **Vista Jerarquica por Carpetas y Formatos (`tree_analyzer.py`):** arbol expandible de carpetas por peso real y desglose por extension/categoria con envio directo del archivo mas pesado a Cuarentena.
- **Acceso Directo al Explorador y Tablas Ordenables (`widgets.py`, `win32_bridge.py`):** ordenamiento numerico/alfabetico en todas las tablas y arboles, boton *Ver en Explorador*, doble clic y menu contextual para inspeccionar cualquier resultado antes de limpiar.
- **Temas Claro / Oscuro, Multi-Idioma e Instalador Multilingue (`theme.py`, `i18n.py`, `installer.iss`):** conmutador entre *Obsidian Acrylic* (oscuro) y *Alabaster Frost* (claro) manteniendo `0px`, soporte **ES / EN / PT** en la app e instalador Inno Setup 6.
- **Acerca de y Auto-Actualizador (`about_updater_dialog.py`, `updater.py`):** creditos de **Dairo (`dairo707-maker`)**, verificacion contra GitHub Releases y descarga/instalacion verificada por SHA-256.

## [0.1.0] - 2026-11-16

### Agregado
- **Puente nativo Win32 (`win32_bridge.py`):**
  - Deteccion de archivos OneDrive Cloud-Only (`GetFileAttributesW`) para evitar hidratacion involuntaria.
  - Verificacion de bloqueos de archivos en uso a nivel de kernel mediante Windows Restart Manager (`Rstrtmgr.dll`).
  - Activacion de modo eficiencia **EcoQoS** (`SetProcessInformation`) y compactacion segura de memoria (`EmptyWorkingSet`).
  - Creacion de enlaces duros NTFS (`CreateHardLinkW`) y envio a Papelera nativa (`SHFileOperationW`).
  - Integracion DWM Acrylic con esquinas rectas `0px` (`DWMWCP_DONOTROUND`) en Windows 11.
- **Seguridad y Politica Hibrida SRE (`safety_guard.py`, `sre_policy.py`):**
  - Listas blancas inmutables de rutas del sistema y procesos criticos/antivirus (incluyendo Bitdefender y OneDrive).
  - **Boveda de Cuarentena** transaccional con validacion SHA-256 y restauracion 1-clic.
  - Guardia SRE automatico con umbral `< 1.8 GB` de RAM libre e histeresis de `300 s`, con auditoria `audit.jsonl`.
- **Motor de Almacenamiento (`storage/`):**
  - Escaneo de temporales y caches (`Temp`, `D3DSCache`, `uv`, `pip`, `npm`, `NuGet`, caches web).
  - Buscador de duplicados **BLAKE3 en 4 etapas** con soporte de Cuarentena y Hardlinks NTFS.
  - Detector de archivos sueltos/huerfanos y residuos de aplicaciones desinstaladas.
- **Optimizacion para IA Agentica y Termica (`ai_optimizer/`, `thermal_bios/`):**
  - Accion **AI Boost**, proteccion de agentes activos (`Antigravity`, `Claude`, `Code`, `Ollama`) y cazador de workers MCP zombis.
  - Tres perfiles termicos oficiales via `powercfg` (*Frio / Silencioso*, *Equilibrado Inteligente*, *IA Local Maxima*).
  - Auditoria SMBIOS/WMI de BIOS, driver GPU Intel Iris Xe, salud NVMe/TRIM y reinicio guiado a UEFI (`shutdown /r /fw`).
- **Interfaz Obsidian Acrylic y Empaquetado (`ui/`, `scripts/build_exe.py`, `packaging/`):**
  - UI minimalista `0px` con tipografia embebida **Instrument Sans + IBM Plex Mono** (OFL) e iconos **SVG** propios (cero emojis).
  - Icono ligero en System Tray y compilacion a `WinOptiAI-Portable.exe` y `WinOptiAI-Setup.exe` (asistente nativo Inno Setup 6 paso a paso con seleccion de modo de usuario/sistema, selector de directorio, tareas opcionales y desinstalador Windows).
  - Guia completa de instalacion paso a paso en `docs/INSTALL_GUIDE.md`.
