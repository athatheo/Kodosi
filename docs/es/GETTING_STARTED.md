# Primeros pasos

[English](../GETTING_STARTED.md) · [Deutsch](../de/GETTING_STARTED.md) · [Ελληνικά](../el/GETTING_STARTED.md) · **Español** · [Français](../fr/GETTING_STARTED.md) · [Italiano](../it/GETTING_STARTED.md) · [日本語](../ja/GETTING_STARTED.md) · [한국어](../ko/GETTING_STARTED.md) · [简体中文](../zh-Hans/GETTING_STARTED.md)

[Descarga Kodosi](README.md#descargar-kodosi) para tu ordenador. Los atajos de esta guía usan las
teclas de macOS; en Linux y Windows, sustituye ⌘ por Ctrl+Mayús salvo que se indique lo contrario.

## 1. Accede a tu cuenta

Abre Kodosi y haz clic en **Acceder**, en la parte inferior de la barra lateral. Kodosi
abrirá tu navegador para que accedas. Desde un terminal, también puedes ejecutar
`kodosi auth login` para obtener un código de dispositivo que podrás introducir en cualquier
navegador.

Puedes usar sesiones locales sin acceder a tu cuenta. Accede para conectar tus otros
ordenadores, añadir amigos y usar proyectos.

## 2. Inicia un agente

Pulsa ⌘N (o haz clic en **Nuevo**) para abrir el lanzador. Elige un agente y una carpeta;
si quieres, selecciona también una cuenta, un modelo y un nivel de esfuerzo, escribe un prompt
inicial y pulsa Retorno. Kodosi escribirá el comando de inicio en una shell nueva.

<p align="center"><img src="../media/launcher.webp" width="714" alt="El lanzador del Mac con Claude Code, una carpeta y un prompt inicial. Junto a Iniciar está seleccionado Chat."></p>

Si un agente aún no está instalado, el lanzador muestra su comando de instalación.

### Formas rápidas de abrir sesiones

- Pulsa ⌘D (Ctrl+Mayús+O en Linux y Windows) para abrir una shell normal en la carpeta de la sesión
  seleccionada.
- Pulsa ⌘T (Ctrl+Mayús+T) para abrir una sesión nueva con el mismo agente, cuenta y ajustes que la
  sesión seleccionada.
- Haz clic en el botón `+` junto a una carpeta de la barra lateral para empezar otra sesión con
  el agente que ya se ejecuta en esa carpeta, con la misma cuenta y los mismos ajustes (o una shell
  normal si no hay ninguno en marcha ahí).

### Atajos de teclado

Los atajos siguen los predeterminados de Ghostty y se pueden personalizar en **Ajustes › Atajos**:

- De ⌘1 a ⌘9 (de Alt+1 a Alt+9 en Linux y Windows): cambia a una sesión por su posición.
- ⌥⌘ y teclas de flecha (Ctrl+Alt y teclas de flecha): muévete a una sesión contigua.
- ⌘W: cierra la sesión seleccionada.
- ⌘F: busca palabras en el chat en el que trabajas.
- ⌥⌘C, ⌥⌘B y ⌥⌘G (Ctrl+Alt+C, B y G): cambia una sesión entre chat y terminal, muestra u oculta
  su lienzo y cambia entre la vista única y la de cuadrícula.
- ⌘↑ y ⌘↓: salta entre prompts de la shell en zsh y en versiones modernas de bash (no en el bash
  3.2 incluido en macOS).

### Permisos, verbosidad y modo rápido

- Por defecto, los agentes se inician sin restricciones, de modo que pueden editar archivos y
  ejecutar comandos sin pedir confirmación. Antigravity CLI es la excepción: se inicia en su propio
  modo automático, que sigue preguntando antes de acciones irreversibles. En el Mac, haz clic en el
  modo de permisos actual junto al modelo. En Linux y Windows, haz clic en **Más**. Selecciona
  **Preguntar** para que el agente te pida permiso primero. Con **Auto**, la propia comprobación
  de seguridad del agente aprueba lo que es seguro y te pregunta por lo demás.
- En el mismo menú puedes elegir la verbosidad de salida para Claude Code, Codex y Antigravity CLI
  en su terminal (por defecto usan **Breve**).
- Claude Code y Codex admiten un modo rápido (respuestas más rápidas a un coste mayor), que se
  activa junto a los selectores de modelo y esfuerzo. El modo rápido solo se aplica a ese inicio y
  vuelve a desactivarse la próxima vez.
- En los modelos de Copilot CLI que ofrecen una ventana de contexto más larga, elígela al iniciar
  una sesión. Una ventana más larga suele costar más; **Automático** mantiene la elección de
  Copilot.

### Cuentas y cambios sobre la marcha

- Al añadir una cuenta nueva se le asigna una carpeta de configuración aislada, como
  `~/.claude-work`. Kodosi también detecta cuentas definidas mediante alias de la shell, como
  `alias cw='CLAUDE_CONFIG_DIR=~/.claude-work claude'`.
- Mientras un agente está en marcha, usa el botón de acciones (dos controles deslizantes) de la
  cabecera para cambiar su modelo, esfuerzo, ventana de contexto, modo rápido y, en los agentes
  compatibles, sus permisos sin reiniciarlo. Kodosi envía el comando con barra del propio agente en
  cuanto termina el turno actual; Copilot CLI cambia su esfuerzo y su ventana de contexto a través
  de su chat. Ten en cuenta que Claude Code recuerda los cambios de modelo, esfuerzo y modo rápido
  también para conversaciones futuras.
- Cuando cambias el nombre de una sesión, Claude Code y Copilot CLI también cambian el de su
  conversación, y una sesión a la que has puesto nombre los inicia con ese nombre, para que sus
  propias listas de conversaciones coincidan.

### Enlaces, imágenes, worktrees y temas

Mantén pulsada ⌘ y haz clic en un enlace (Ctrl-clic en Linux y Windows) para abrirlo en el
navegador predeterminado del dispositivo que estés usando; mantén pulsada también Mayús si el
programa en ejecución captura el ratón. En el iPhone, toca el enlace (esta acción queda desactivada
mientras un programa captura el ratón). Kodosi te pregunta antes de pasar un enlace a otra app y
bloquea las direcciones `localhost` procedentes de ordenadores remotos. Un archivo que podría
ejecutarse al abrirlo, o que está en otro ordenador, se muestra en cambio en el lienzo de la
sesión.

Para compartir una captura de pantalla o una imagen con un agente, pégala con ⌘V (Ctrl+Mayús+V en
Linux y Windows, o Pegar en el iPhone). Kodosi la guarda en el ordenador anfitrión de la sesión y
pega su ruta de archivo para que el agente pueda adjuntarla, mostrando el progreso de la subida en
sesiones remotas. El atajo de pegado propio del agente (como Ctrl+V en Claude Code) sigue leyendo
el portapapeles del ordenador donde se ejecuta el agente.

Para darle a un agente cualquier otro archivo, arrástralo al terminal o pega un archivo copiado. En
una sesión de tu propio ordenador, Kodosi escribe la ruta del archivo; en una sesión de otro
ordenador, primero envía el archivo allí, hasta 32 MB por archivo, y escribe la ruta de la copia,
que la sesión conserva hasta que se cierra.

Para darle a un agente una copia aislada de un repositorio de Git, pasa el cursor sobre la carpeta
del repositorio en la barra lateral, haz clic en el botón de rama y escribe un nombre de rama.
Kodosi abre la sesión en un worktree de Git nuevo y lo elimina automáticamente al cerrar la
sesión si no ha habido cambios. Puedes configurar dónde se guardan los worktrees en **Ajustes ›
Terminal**.

La cabecera de la sesión muestra cuántas líneas ha añadido y eliminado la rama. Haz clic en los
números para ver los cambios en el lienzo.

Cada terminal es claro u oscuro como Kodosi en su ordenador anfitrión, en todos los dispositivos
desde los que lo veas. Los programas dentro del terminal reciben notificaciones del tema, de modo
que herramientas como Claude Code (con `/theme` en Auto) se adaptan automáticamente. Si prefieres
terminales oscuros aunque Kodosi esté en modo claro, activa **Mantener los terminales oscuros** en
**Ajustes › Terminal**.

### Notas

Pulsa ⌘P o elige **Notas** en el menú situado junto a tu
cuenta para abrir tu propio cuaderno en su propia ventana. Permanece abierto junto a tus sesiones
hasta que lo cierres, y en un Mac o un ordenador con Windows la chincheta de la parte superior lo
mantiene por encima de tus otras ventanas. En un teléfono, tiene su propio icono en la barra; en
**Ajustes › Junto a Sesiones** eliges qué lugares tienen icono ahí y en qué orden. En un iPad o una
tableta Android, es una de las pestañas. Tus notas son solo tuyas: están cifradas de extremo a
extremo, se mantienen sincronizadas en tus dispositivos, y nadie con quien compartas una sesión o
un proyecto puede verlas.

En un Mac, haz clic con el botón derecho en el icono de Kodosi en el Dock y elige **Abrir Notas**
para traer la ventana del cuaderno al primer plano.

Un ordenador tiene su cuaderno antes de que inicies sesión, y lo que escribas ahí pasa a tu cuenta
cuando la inicies. Tus notas también se abren sin conexión y después de cerrar sesión: se quedan en
ese dispositivo y vuelven a sincronizarse cuando inicies sesión.

- **Notas** muestra lo que escribes. Haz clic en **Nueva nota**, o pulsa ⌘N (Ctrl+N en Linux y
  Windows). Puedes ponerle nombre a la nota ahora o más tarde. **Añadir categoría** clasifica la nota;
  el menú situado junto a **Nueva nota** muestra una sola categoría, y la
  lupa busca en todas tus notas. En el menú **Más** de una nota, **Fijar nota** la mantiene al
  principio de la lista y **Eliminar nota** la quita.
- **Calendario** tiene una página para cada día. Escribe para qué es el día y debajo tus tareas, y
  cambia de día en el mes, con la fila de la semana de la parte inferior o, en un teléfono o una
  tableta, con las flechas junto a la fecha. Las tareas que dejes abiertas pasan al día de hoy la
  próxima vez que abras tus notas.
- Empieza una línea con `[]` y un espacio para convertirla en tarea. Haz clic en la casilla de una
  tarea, o pulsa ⌘Return (Ctrl+Intro en Linux y Windows), para marcarla como hecha.
- Escribe `/` al principio de una línea para añadir un título, una lista, una tabla, una cita, un
  bloque de código, un separador, un boceto, un archivo o la fecha y la hora. **Adjuntar archivo**
  añade imágenes y archivos pequeños que se sincronizan con la nota; en un ordenador, un archivo más
  grande se añade con su nombre y su ubicación en ese ordenador, y **Mostrar en la carpeta** en su
  tarjeta lo muestra allí.
- **Dibujar** saca tres bolígrafos junto a la página y, en un teléfono, en una fila bajo el título.
  Cada uno conserva su punta, su color y su grosor: haz clic en uno para usarlo, y otra vez para
  cambiarlo. A su lado están el borrador, el lazo, las formas y el papel. En un ordenador dibujas
  con el ratón o el trackpad, y en un iPad o una tableta Android el lápiz dibuja en cualquier
  página, también junto al texto. El botón de arriba a la derecha retira todo menos la página, y lo
  vuelve a mostrar.
- Para preguntar a un agente, usa la barra con la **K** en la parte inferior de una nota. La página
  acompaña a tu pregunta, también lo escrito a mano, así que puedes escribir la pregunta en la
  propia página y hacer clic solo en **Preguntar**. Selecciona texto o rodea trazos con el lazo para
  preguntar solo por esa parte. Haz clic en el nombre de la barra para elegir Dosi, una de tus
  sesiones o **Nueva sesión…**. Activa **Boceto** si quieres un dibujo como respuesta. Sigue
  escribiendo mientras el agente trabaja: la respuesta aparece debajo de lo que has escrito, y
  **Deshacer** la quita.
- Elige **Ocultar** para reducir la barra a un botón con la **K** y el nombre del agente.
  Haz clic en el botón para volver a abrir la barra. Este dispositivo recuerda tu elección para
  todas las notas y todos los días del calendario.
- En el menú **Más** de una nota, **Añadir desde el lienzo** pone en la página un boceto o una
  imagen que te haya mostrado un agente. **Reemplazar boceto** conserva tus anotaciones. En las
  imágenes, el borrador solo borra tus trazos.
- **Compartir**, en el mismo menú, copia la nota, o el texto que hayas seleccionado, como Markdown o
  como texto sin formato y la exporta como archivo `.md`, e **Importar .md**, debajo de la lista,
  convierte archivos Markdown en notas.
- **Usar como página de prompts**, en el menú **Más** de una nota, convierte la nota en una lista de
  prompts. Escribe un nombre y debajo el prompt, y deja una línea vacía entre un prompt y otro. Haz
  clic en el botón de copiar situado junto a un nombre, o pulsa ⌘C (Ctrl+C) sin nada seleccionado,
  para copiar el prompt. En un ordenador el cuaderno permanece abierto; en un teléfono o una tableta
  deja paso a Sesiones, para que puedas pegar el prompt directamente en una sesión.

### Cerrar, salir y permisos de macOS

Cada sesión es una shell real que se ejecuta en su ordenador anfitrión. **Minimizar** oculta una
sesión manteniéndola activa; **Cerrar** finaliza la shell y sus procesos hijos. Cerrar la ventana de
la app deja Kodosi y tus sesiones funcionando en la barra de menús o en la bandeja del sistema
(salvo en escritorios de Linux sin bandeja del sistema, donde cerrar la ventana cierra Kodosi). La
primera vez que la cierras mientras hay sesiones en marcha, Kodosi te pregunta si debe seguir en
marcha o cerrarse. Puedes cambiar el comportamiento al cerrar la ventana en **Ajustes**.

Cuando sales de Kodosi, tus sesiones se detienen y Kodosi guarda el estado de su pantalla de forma
local en tu ordenador (nunca en el servidor). La próxima vez que abras Kodosi, tus sesiones se
vuelven a abrir en las mismas carpetas, proyectos y posiciones en el escenario, con su pantalla e
historial anteriores sobre un prompt nuevo (en Windows, desplázate hacia arriba para verlos).
Claude Code, Codex y Copilot CLI reanudan automáticamente sus conversaciones y, en macOS y Linux,
mantienen también el modelo, el esfuerzo, el modo rápido, los permisos y la verbosidad que elegiste.
Si Kodosi no puede identificar qué conversación estaba ejecutando un agente, el agente muestra la
lista de sus conversaciones para que elijas una.

Kodosi instala las actualizaciones por sí solo cuando nadie lo usa, ningún agente está ocupado y
ningún otro programa se ejecuta en un terminal. Para elegir tú el momento, desactiva **Actualizar
automáticamente** en **Ajustes › General**. Si reinicias tú para actualizar, los agentes que estaban
a mitad de una tarea continúan después. Tras cualquier otra parada, ese agente espera hasta que
pulses **Continuar** en su sesión.

En macOS, los programas dentro de Kodosi heredan los permisos de macOS concedidos a Kodosi, igual
que en cualquier otra app de terminal. Si macOS impide que un programa modifique otra app, activa
Kodosi en **Gestión de apps** (accesible desde **Ajustes › General**). Allí también puedes conceder
**Control de dispositivos y acceso a datos** (llamado **Accesibilidad** antes de macOS 27) y
**Grabación de pantalla y del audio del sistema** para herramientas que automatizan apps o capturan
la pantalla.

## 3. Mira qué agente te necesita

El icono de cada sesión muestra su estado actual:

| Indicador | Significado |
| --- | --- |
| Luz cálida que orbita alrededor del icono | Trabajando (un anillo que se va llenando muestra el porcentaje de progreso cuando el programa lo indica). |
| Mano, signo de interrogación o llave | Esperando tu aprobación, tu respuesta o que accedas a tu cuenta. |
| Marca de verificación verde | Terminado. |
| Triángulo de advertencia amarillo | Ha fallado. |

La marca de verificación y la advertencia desaparecen en cuanto abres esa sesión en cualquier
dispositivo.

Cuando una sesión pasa a esperar, termina o falla, Kodosi te avisa una sola vez en el dispositivo
que estés usando en ese momento:

- Si Kodosi está en primer plano, simplemente ves el indicador de estado.
- Si estás usando otra app en un ordenador, Kodosi muestra una notificación de escritorio ahí.
- Si no estás delante de ninguno de tus ordenadores, Kodosi envía una notificación push a tu
  teléfono. Si una sesión en espera sigue sin abrirse cuando te alejas del ordenador, el aviso se
  reenvía entonces a tu teléfono.

Solo las sesiones en espera reproducen sonido de notificación. Puedes silenciar las notificaciones
en cada dispositivo desde **Ajustes**. Un teléfono o una tableta te pregunta si Kodosi puede
avisarte la primera vez que sales de una sesión en él. Los programas comunican su estado mediante el
[Program Status Protocol](https://www.superlogical.com/rex/docs/build/program-status) o las
secuencias estándar de progreso de terminal; los programas que no comunican su estado simplemente no
muestran ningún indicador.

### Vista de chat

Las sesiones con Claude Code, así como las de Codex y Copilot CLI iniciadas a través de Kodosi,
también ofrecen una vista **Chat** en la cabecera de la sesión. El chat muestra tus mensajes, las
respuestas y la actividad de herramientas del agente, y cualquier pregunta pendiente con botones en
los que puedes hacer clic. Puedes responder o detener al agente directamente desde el chat; si
escribes un texto propio mientras hace una pregunta, le indica al agente qué hacer en su lugar.
Todo lo que haces en el chat ocurre también en el terminal subyacente.

Los agentes con chat se abren en **Chat** de forma predeterminada. Para iniciarlos en el
**Terminal**, usa el selector junto a **Iniciar** en el Mac o **Más › Se abre en** en Linux y
Windows. También puedes cambiar **Se abre en** en **Ajustes › Agentes** en tu ordenador.
En un teléfono o una tableta, la opción **Los agentes se abren en** de Ajustes se aplica a todos
los agentes de tus ordenadores conectados.

En Mac y Linux, Antigravity CLI usa conversaciones distintas para el chat y el terminal. Elige
la vista antes de empezar. El inicio de sesión sigue haciéndose en el terminal.

Para enviar imágenes u otros archivos con tu mensaje, pégalos en el campo de mensaje, arrástralos al
chat o elígelos con el botón de adjuntar en iPhone, iPad y Android. Kodosi comprime las imágenes
antes de enviarlas y envía los demás archivos tal como son. El botón de copiar bajo la respuesta que
cierra un turno copia esa respuesta tal como se escribió y, en un ordenador, el mismo botón aparece
junto a un mensaje tuyo cuando pasas el puntero sobre él. En un teléfono o una tableta, mantén
pulsado cualquier mensaje, también uno que aún espera al agente, para copiarlo.

En el chat ves tus imágenes, las que se pegaron en el terminal del agente y las que dibuja el
agente. Bajo el resumen de los pasos puedes ver qué imágenes le mostró una herramienta. Las dos
primeras se ven incluso con los pasos contraídos. Haz clic o toca **+3**, por ejemplo, para abrir
la primera de tres imágenes más. Si una herramienta solo indica el nombre del archivo de imagen que
leyó o escribió, verás el nombre en su lugar. Haz clic o toca una imagen para ampliarla y usa las
teclas de flecha o desliza el dedo para ver las demás.

En el chat, escribe `@` para mencionar a otro de tus agentes en marcha y que los dos puedan hablar:
Kodosi le dice al agente del chat quién es y cómo enviarle mensajes. Para traspasar el trabajo de un
agente al agente del chat, arrastra la sesión de ese agente sobre el chat y elige **Traspasar** o,
en un teléfono, mantén pulsado el agente en la lista de `@`. El agente del chat lee la conversación
del otro agente y continúa con el trabajo; el otro agente no recibe ningún mensaje.

Con Claude Code, el engranaje bajo el campo de mensaje, o `/config`, abre los ajustes propios de
Claude Code. Claude Code revisa y guarda cada cambio, y explica por qué cuando no acepta alguno.

Con Copilot CLI, la vista de uso del chat también muestra los créditos de IA que ha consumido la
conversación y su límite, si has fijado uno en Copilot CLI.

En Mac, iPhone, iPad y Android, selecciona el micrófono junto al campo de mensaje para dictar.
Pulsa ✓ para guardar el texto en el borrador o × para descartar solo este dictado. Si haces una
pausa larga o sales del chat, el micrófono se apaga y se conserva el texto que ves. Revisa el
borrador y selecciona **Enviar**. El dictado nunca envía mensajes automáticamente. Por defecto,
la voz se convierte en texto en tu dispositivo y el audio no sale de él.

Para hablar en varios idiomas, inicia sesión y activa **Usar Soniox para la voz** en Ajustes
(General en el Mac). Introduce tu propia clave de proyecto de Soniox y la región del proyecto.
Permite la transcripción y la síntesis de voz en tiempo real y la consulta de la lista de
modelos. Elige **Comprobar y activar**. La clave y tu elección se sincronizan de forma cifrada
con tus dispositivos aprobados. Soniox recibe el audio que dictas o transcribes y el texto que
lee en voz alta, incluidas las respuestas de Dosi, y te cobra directamente. Desactiva la opción
para volver a procesar la voz en el dispositivo. **Control en vivo** siempre procesa la voz en el dispositivo.

## 4. Mira lo que muestra un agente en el lienzo

Los agentes pueden mostrar páginas HTML, Markdown, imágenes, PDF, documentos de Office, hojas de
cálculo, presentaciones o aplicaciones web en ejecución en un **lienzo** junto a la sesión, y
controlar un navegador compartido. Por defecto, el lienzo se abre automáticamente cuando el agente
muestra o actualiza algo mientras estás viendo esa sesión (salvo que lo hayas cerrado). Para
abrirlo solo tú, desactiva **Abrir el lienzo automáticamente** en **Ajustes › General**.

Claude Code, Copilot CLI y Antigravity CLI saben usar el lienzo incluso cuando se inician
manualmente, y Codex, Cursor y OpenCode lo saben cuando los inicia Kodosi (OpenCode en macOS y
Linux). Con cualquier otro agente, dile que ejecute `kodosi skill canvas`.

En cuanto el lienzo tiene contenido, la cabecera de la sesión añade los botones **Archivos** y
**Navegador**, con un punto cobrizo siempre que haya novedades:

- Haz clic en cualquiera de los dos botones para abrir el lienzo junto a la sesión.
- El lienzo abierto muestra **Archivos**, **Navegador** y, donde el ordenador puede mostrar una,
  **Pantalla**. Un botón más tenue aún no tiene nada. Haz clic en **Navegador** para abrir el
  navegador compartido. Si **Archivos** está vacío, abre esa sección y elige **Añadir un archivo**
  para abrir el selector. El `+` que sigue a las pestañas de archivos añade otro, igual que
  arrastrar un archivo sobre el lienzo. Cada archivo añadido se copia también a la carpeta de la
  sesión.
- Elige **Más espacio para el lienzo** en el menú de acciones de la sesión para que el lienzo ocupe
  el escenario mientras la sesión se reduce a una esquina. **En paralelo**, en el mismo menú, o un
  clic en la sesión pequeña la devuelve a su sitio.
- En el iPhone, el iPad y Android, el botón del lienzo está en la barra de la sesión, y un aviso
  nombra cada elemento nuevo o actualizado. Toca el aviso para abrir el elemento.

### Código en el ordenador

En **Ajustes › General › Código**, activa **Mostrar Código en el lienzo**. Elige **Código** en
el lienzo de la sesión para explorar archivos, revisar cambios de Git o ver un commit. Haz clic
en un archivo y escribe. Kodosi escribe el archivo en el ordenador donde se ejecuta la sesión medio
segundo después de tu última tecla, así que no hay nada que guardar.
En un archivo con cambios, **Cambios** muestra sus cambios en el mismo lugar. Púlsalo de nuevo
para volver al archivo.

El agente solo abre Código cuando se lo pides. Puede resaltar líneas con
`kodosi ide file src/retry.ts --lines 16-18`, mostrar cambios con `kodosi ide diff` o abrir el
último commit con `kodosi ide commit HEAD`. Los agentes de un ordenador solo conocen estos
comandos mientras Código está activado en él.

Código muestra el archivo del ordenador de la sesión. Si un agente u otra sesión lo cambia
mientras escribes, verás la versión más reciente, y las teclas que aún no se habían escrito se
pierden. Cmd+S en Mac o Ctrl+S en Linux y Windows escribe el archivo al momento.

Mantén Código abierto mientras aparezca **Guardado pendiente**. Kodosi vuelve a intentarlo
cuando se restablece la conexión o termina el commit. Al cerrar Código se pierde el texto
sin guardar. Si se pierde la conexión durante un commit, comprueba Git antes de volver a intentarlo.

Haz clic con el botón derecho en un nombre para buscar su definición o implementación
en esta carpeta. Al editar, usa F12 para la definición o Alt+F12 para la implementación.
Para obtener resultados precisos, Código usa una herramienta de lenguaje en el ordenador de la
sesión. Mientras se carga o si falta, puedes elegir una posible coincidencia por nombre.
Pulsa Esc para cancelar. Si instalas la herramienta sugerida, elige **Reintentar** sin
salir de Código.

Una herramienta de lenguaje puede ocupar varios gigabytes de memoria en un proyecto grande
mientras se ejecuta. Para leer sin ella, desactiva **Saltar con servidores de lenguaje** en
**Ajustes › General › Código**. Entonces un salto muestra posibles coincidencias por nombre y no
inicia nada. **Preguntar al servidor de lenguaje**, en esa lista, obtiene una respuesta precisa.

### Documentos en directo y páginas

- Los documentos (`.docx`), hojas de cálculo (`.xlsx`), presentaciones (`.pptx`), PDF y archivos de
  texto funcionan en directo: tú, cualquier persona que comparta la sesión y el agente podéis
  editarlos a la vez mientras siguen siendo archivos normales en el disco. Cuando un documento
  contiene control de cambios, la barra de herramientas incluye un botón para aceptarlos o
  rechazarlos. En **Ajustes › Documentos** puedes activar o desactivar cada visor, alternar entre
  vista paginada y texto fluido, y activar páginas oscuras en modo oscuro.
- Las páginas HTML del lienzo se ejecutan completamente sin conexión y sin acceso a la red. Los
  enlaces en páginas, documentos, hojas de cálculo, presentaciones y PDF se abren en tu propio
  navegador con las mismas reglas de seguridad que los enlaces del terminal (⌘-clic o Ctrl-clic en
  vistas editables; clic normal en el resto; toque en el iPhone). Los enlaces internos a
  diapositivas o celdas saltan directamente a ese punto.
- Selecciona texto en una página o un documento y haz clic en **Preguntar sobre esto** para enviar
  el nombre del archivo y el texto seleccionado directamente al terminal, o a tu próximo mensaje en
  la vista de chat, y escribir allí tu pregunta.
- Para mostrar a un agente lo que quieres decir, haz clic en **Anotar** (el lápiz) en la parte
  superior del lienzo y dibuja sobre la página, el documento, la imagen o el navegador compartido
  que tienes delante. Quienes miran lo mismo ven tus trazos rojos y también pueden dibujar. Añade
  unas palabras si quieres y haz clic en **Preguntar**: el agente recibe imágenes de lo que has
  marcado. En un teléfono o una tableta, un dedo dibuja y dos mueven la página. Haz clic otra vez en
  **Anotar**, o pulsa Escape, para ocultar las marcas solo en tu dispositivo. Un punto en el botón
  significa que ahí hay marcas esperando.
- Haz clic derecho en la pestaña de un archivo (o mantenla pulsada en el móvil) para guardar una
  copia, quitar ese archivo o todos los archivos del lienzo, o mover el archivo a la papelera del
  ordenador anfitrión.

### Grabar una reunión en un Mac

En cualquier sesión de agente que se ejecute en tu Mac, prueba a decirle: «Graba esta llamada de
Zoom y toma notas. Todos saben que se está transcribiendo». También puedes hacer clic en **Grabar
reunión** (la forma de onda) en la barra de mensajes del chat de la sesión o junto al micrófono de
Dosi, o elegir **Sesión › Grabar reunión…** en la barra de menús. Elige la app de la llamada, **Todo
el sonido de este Mac** o **Personas en esta sala** y confirma que todos lo saben. Si usas Soniox,
inicia la grabación en la app para Mac y confirma que todos aceptan enviar el audio a Soniox, o
elige procesar la voz en el dispositivo para esta reunión. Para el procesamiento local, Kodosi
descarga los modelos de voz la primera vez que abres el selector. Si usas un punto de acceso
personal o el modo de datos reducidos, espera a que inicies la grabación.

Sigue la transcripción en el lienzo. En las llamadas, **Tú** identifica tu micrófono. En una
sala, cada voz recibe un número. Haz clic en **Detener** en la barra de grabación o pídele al
agente que pare. La grabación también termina cuando el Mac entra en reposo o sales de Kodosi.
Si solo quieres la transcripción, desactiva **Escribir notas al final** antes de empezar.

### Navegador compartido

- Haz clic y escribe dentro del navegador compartido igual que en un navegador normal. El agente ve
  las mismas páginas y accesos, y la salida de su siguiente comando del navegador le
  indica que has usado el navegador.
- Haz clic derecho en un texto seleccionado del navegador compartido (o mantenlo pulsado en el
  móvil) y elige **Guardar en Notas** para añadirlo al final de la página de hoy en Notas.
- Tras 10 minutos de inactividad, el navegador pasa a reposo, y sus pestañas vuelven a abrirse
  cuando tú o el agente lo usáis de nuevo. La primera vez que abres un navegador compartido en un
  ordenador, Kodosi descarga Kodosi Browser automáticamente, por lo que tarda un momento.
- Para reutilizar tus accesos de navegador existentes en sesiones privadas, haz clic en
  **Copiar…** junto a un navegador en **Ajustes › Navegador**. Haz clic en **Quitar** para borrar lo
  que copiaste, o en **Quitar todo** para eliminar todos los accesos y datos de sitios de tus
  sesiones privadas. En macOS, si el sistema restringe el acceso a los datos de un navegador
  (como Safari), haz clic en **Permitir…** junto a ese navegador para conceder Acceso total al
  disco.
- El sonido está desactivado al principio. Pulsa el icono del altavoz para escuchar la pestaña
  activa en este dispositivo. Si ya se está reproduciendo un vídeo, quizá tengas que pausarlo y
  reanudarlo. Los controles de reproducción afectan a todos. Al cambiar de pestaña, el sonido
  vuelve a desactivarse.
- El icono de llave muestra las opciones de inicio de sesión. Las llaves de acceso permanecen en
  el navegador original. Introduce el dominio exacto para copiar solo ese sitio o elige **Todos
  los sitios**. Los agentes de las sesiones privadas de este ordenador pueden usar los accesos
  copiados.
- **Bloquear anuncios y rastreadores** está activado de forma predeterminada en **Ajustes › Navegador**.
  Haz clic en el escudo de la barra de direcciones para ver qué se bloqueó en el sitio actual o
  desactivar el bloqueo en ese sitio, y gestiona las excepciones en **Sitios excluidos** dentro de
  **Ajustes › Navegador**.
- También en **Ajustes › Navegador**, **Predicciones de formularios de Google** permite que Kodosi
  Browser pregunte a Google para qué sirven los campos de un formulario, y **Cookies entre sitios**
  permite que un sitio que aparece dentro de la página de otro sitio, como un vídeo de YouTube, te
  reconozca allí. Ambas opciones permanecen desactivadas hasta que las actives. Kodosi Browser se
  reinicia cuando cambias una, y sus páginas abiertas se vuelven a cargar.
- Cualquier persona con acceso a una sesión ve su lienzo y comparte su navegador. Cerrar la
  sesión limpia su lienzo y descarta los accesos del navegador de las sesiones compartidas.

### La pantalla de un ordenador

- Para ver y controlar un ordenador desde tu teléfono u otro ordenador, activa la función de
  compartir en ese ordenador: en un Mac, **Dejar que mis otros dispositivos vean y controlen este
  Mac** en **Ajustes › General**, y en Linux y Windows, **Dejar que mis otros dispositivos vean y
  controlen este ordenador** en **Ajustes › General**.
  - Para ver la pantalla de un Mac, permite que Kodosi la grabe. Para controlar el Mac necesitas
    otro permiso. **Permitir…** en los mismos ajustes o en el lienzo de ese Mac abre la sección
    correspondiente de Ajustes del Sistema.
  - En Linux, compartir funciona con KDE Plasma 6 y GNOME en Wayland, y con cualquier escritorio en
    X11, como Xfce, también uno al que accedes por RDP o VNC. En KDE y en X11 basta con activar la
    función de compartir; GNOME pregunta una vez si Kodosi puede compartir la pantalla y recuerda tu
    respuesta. Un servidor sin escritorio no tiene pantalla que compartir, así que tus otros
    dispositivos no la ofrecen. Si no has iniciado sesión en ningún escritorio de un equipo con
    escritorio instalado, Kodosi inicia tu escritorio en una pantalla virtual cuando abres la
    pantalla, sin preguntar en ese equipo. La pantalla virtual necesita Xvfb. Termina, y cierra sus
    aplicaciones, cuando cierras la sesión en ella, unos minutos después de que ningún dispositivo
    la mire o cuando Kodosi se cierra; mientras funciona, Kodosi no se reinicia para actualizarse.
    Si el bloqueo de pantalla del escritorio la bloquea, desbloquéala con tu contraseña o desactiva
    el bloqueo en los ajustes del escritorio.
  - Windows no necesita ningún permiso. Kodosi no puede controlar los programas que se ejecutan como
    administrador, y la pantalla aparece como bloqueada mientras Windows pide la aprobación de un
    administrador. El icono que indica quién mira puede quedar oculto tras el ^ de la barra de
    tareas hasta que lo ancles.
- Abre el lienzo de una sesión de ese ordenador y haz clic en **Pantalla** (en el iPhone, elige
  **Abrir pantalla** en el menú de acciones de la sesión), o deja que su
  agente ejecute `kodosi show screen`. Escoge otra pantalla o, en un Mac, una sola ventana encima de
  la pantalla, pellizca para acercar y señala, haz clic y escribe como si estuvieras frente al
  ordenador. Los atajos funcionan según la letra que pulsas, y ⌘ funciona como Ctrl en Linux y
  Windows. El texto que copias allí llega a tu dispositivo, y lo que pegas viene de tu dispositivo.
- Cuando la pantalla no se puede mostrar, indica el motivo en una línea: el ordenador está
  bloqueado, en reposo, sin conexión o en otra cuenta, o compartir está desactivado. Vuelve a
  mostrarse sola en cuanto eso cambia.
- Solo tus propios dispositivos ven la pantalla, incluso en una sesión que compartes con amigos.
  Mientras alguien mira, la barra de menús o la bandeja del sistema del ordenador, o una
  notificación en un escritorio X11 sin bandeja, indica qué dispositivos están mirando, con un botón
  que deja de compartir hasta que alguien frente al ordenador lo vuelva a activar.

### Usar una aplicación nativa

Pide al agente de una sesión privada que use una aplicación. Busca el ordenador y la ventana
por su cuenta. Si quieres usar otro ordenador, indica su nombre en la petición. En otro
dispositivo, **Ver** muestra la ventana. Haz clic o escribe en ella para pausar al agente.
Con **Reanudar**, el agente ve los cambios y continúa. **Dejar de controlar** deja la aplicación abierta.

Para dirigir tú mismo a Kodosi en un Mac compatible, pon la aplicación en primer plano y elige
**Menú** > **Control en vivo**. No hace falta que haya un agente en ejecución. Escribe
«Where is Dark Mode?» en la barra. Cuando el puntero señale el interruptor, escribe «Turn it on».
Para hablar, usa el micrófono o ⌘D. Una instrucción nueva sustituye a la pendiente.
«Stop» deja la barra abierta.

En el terminal de la sesión, `kodosi desktop use "Editor"` selecciona una ventana y lee sus
controles. Si hay varias coincidencias, usa `kodosi desktop windows --find "Editor"` y después
`kodosi desktop use @REF` con la referencia correcta. `kodosi skill desktop` muestra los comandos.

## 5. Pregúntale a Dosi

Dosi coordina a tus otros agentes. Activa **Usar Dosi** en **Ajustes › Dosi** y haz clic en la
cara de Dosi, en la parte inferior de la barra lateral, o pulsa ⌘J para abrir el chat.

En los ajustes de Dosi, elige el agente (Claude Code, Codex o Copilot CLI), la cuenta, el modelo
y el nivel de esfuerzo. En el móvil, toca el engranaje de la parte superior del chat para cambiar
estos ajustes en el ordenador seleccionado.

<p align="center">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="../media/dosi-still.webp">
    <img src="../media/dosi.gif" width="354" alt="Desde el móvil le pides a Dosi que añada una aurora boreal a una imagen del Mac. La nueva imagen aparece junto a la original.">
  </picture>
</p>

Pregúntale a Dosi qué necesita tu atención o pídele que se encargue de algo. Puede revisar tus
sesiones y proyectos, responder a solicitudes, empezar o cerrar sesiones y transmitir mensajes.
Cuando hace falta tomar una decisión, Dosi presenta botones con opciones junto a un cuadro para
responder con tus propias palabras.

Tu conversación con Dosi se mantiene sincronizada en todos tus dispositivos. En iPhone, iPad y Android,
elige justo encima del cuadro de texto al Dosi de qué ordenador quieres escribir (por defecto, el
último que respondió). Los mensajes enviados a un ordenador sin conexión quedan en cola hasta que
vuelva a conectarse, y puedes cancelar un mensaje en cola con **No enviar**.

Puedes adjuntar fotos y archivos a un mensaje para Dosi pegándolos, arrastrándolos o eligiéndolos
con el botón de adjuntar; Kodosi los envía al ordenador elegido antes de mandar el mensaje.

Dosi tiene su propio lienzo, el mismo que tiene una sesión. Cuando Dosi muestra ahí un archivo, una
página, un sitio web o una pantalla, el paso correspondiente de su respuesta lo indica: haz clic en
el paso para abrirlo. El botón **Lienzo** de la parte superior del panel de Dosi abre y oculta el
lienzo, y un punto en el botón indica que hay algo nuevo. Si Dosi funciona en varios de tus
ordenadores, elige el ordenador en la parte superior del lienzo. En el iPhone, el iPad y Android, el
botón del lienzo está en la parte superior de la página de Dosi, y un aviso te dice lo que Dosi
acaba de mostrar. **Preguntar a Dosi sobre esto** añade lo que estás viendo a tu próximo mensaje a
Dosi. Solo tú ves el lienzo de Dosi.

Dosi guarda un archivo de memoria con lo que importa de ti: quién eres, cómo te gusta que se hagan
las cosas, dónde está cada cosa y qué reglas seguir. Edítalo en **Memoria** dentro de **Ajustes ›
Dosi** en tu ordenador, o directamente en `~/.kodosi/dosi/MEMORY.md` (hasta 200 líneas y 12 KB). Se
sincroniza con todos tus ordenadores, cifrado para que solo tus dispositivos puedan leerlo. Tras
unas horas de silencio, Dosi empieza de cero: conserva su memoria y los últimos mensajes, y busca en
la conversación anterior cuando le preguntas por ella. Una pequeña marca **Nuevo comienzo** indica
el lugar.

Dosi trae skills para tareas habituales. Pídele un resumen matutino, un repaso del día o una
revisión de lo que hizo una sesión, o dile que asigne trabajo a un agente o que limpie tus sesiones.

En el iPhone, el iPad y Android, toca el micrófono junto al campo de mensaje de Dosi para hablar con
Dosi: de forma predeterminada, hablas en inglés y Dosi responde en voz alta. Responde cuando terminas tu idea, y puedes
hablar por encima de su voz para detenerlo. La conversación sigue con la pantalla apagada y mientras
usas otra app, así que puedes llevar el teléfono en el bolsillo y hablar con unos auriculares. Para
iniciar una conversación sin abrir Kodosi, di a Siri «Hablar con Dosi en Kodosi» en el iPhone o el
iPad. En Android, mantén pulsado el icono de Kodosi y toca **Hablar con Dosi**, o añade el mosaico
**Hablar con Dosi** a los Ajustes rápidos. Mientras hablas, la pantalla de bloqueo muestra a Dosi
con una tecla que termina la conversación. Unos sonidos cortos te indican cuándo Dosi escucha,
cuándo ha recibido tus palabras y cuándo termina la conversación. Mientras hablas, Dosi también te
avisa cuando una de tus sesiones empieza a esperarte, termina o falla. Di «stop» para detener a
Dosi, «say that again» para oír de nuevo su respuesta y «goodbye» para terminar la conversación. La
conversación también termina cuando tocas la tecla de detener, cuando vas a otra página de Kodosi,
cuando se desconectan tus auriculares o cuando nadie habla durante unos minutos. De forma predeterminada, la voz se convierte
en texto en tu dispositivo y la voz de Dosi se genera allí, así que ningún audio sale de él.

La línea de estado junto a la cara de Dosi muestra cuándo está trabajando, cuándo ha respondido o
cuándo espera respuesta a una pregunta. Si todavía no hay ningún agente instalado en ese ordenador,
muestra **Configurar Dosi** y abre **Ajustes › Dosi**, donde **Instalar** añade uno. Para desactivar
Dosi en un ordenador, desactiva **Usar Dosi** en **Ajustes › Dosi**.

## 6. Añade tus otros ordenadores y teléfonos

Accede con la misma cuenta en un ordenador nuevo. Mostrará un código de verificación y tus
dispositivos actuales te pedirán aprobarlo. Haz clic en **Aprobar** en un ordenador ya aprobado e
introduce el código, o escanéalo desde un teléfono aprobado.

Añadir un teléfono o una tableta solo lleva un escaneo: en un ordenador ya aprobado, abre
**Ajustes**, haz clic en **Mostrar un código** en **Añadir un dispositivo** y escanéalo con el
dispositivo nuevo. Una vez aprobado, las sesiones de todos tus ordenadores aparecerán en todas
partes.

### Empezar sesiones de forma remota

Para empezar una sesión en otro ordenador, selecciónalo en el lado derecho de la barra del
lanzador.
Cada ordenador recuerda hasta 48 carpetas recientes. Busca por nombre o ruta, o usa
**Elegir una carpeta…** para explorar desde tu carpeta personal. La flecha hacia arriba abre la
carpeta superior. El botón de abajo selecciona la carpeta abierta.
En el iPhone y el iPad, toca `+` en
**Sesiones** o junto a un ordenador concreto. El ordenador de destino necesita tener Kodosi
abierto (o `kodosi host` ejecutándose en un terminal).

Cuando dos de tus dispositivos pueden alcanzarse directamente entre sí, el tráfico de sesiones y
del navegador viaja de punto a punto para reducir la latencia. En una red local, macOS, iOS y
Android piden una vez permiso de acceso a la red local; si lo rechazas, el tráfico pasa por el
servidor de retransmisión.

### Suspender y mantener despierto

Un ordenador no se suspende por sí solo mientras un agente trabaja en una de sus sesiones, y puede
volver a suspenderse unos minutos después de que sus agentes terminen. Un agente que espera tu
respuesta no lo mantiene despierto. Para cambiarlo, elige **Equipos** en el menú situado junto a
tu cuenta, selecciona el ordenador y ajusta **Mantener despierto**:
**Mientras trabajan los agentes**, **Siempre** o **Desactivado**. Un clic derecho sobre un ordenador en la
barra lateral ofrece **Ajustes del equipo**, que abre **Equipos** en ese ordenador. En un
teléfono, abre **Equipos** desde **Más** o desde su icono en la barra, y toca un ordenador para
abrir su página. **Siempre** mantiene un ordenador despierto solo mientras está enchufado; con
batería, se mantiene despierto mientras trabajan los agentes. Siempre puedes suspender un ordenador
tú mismo.

Para suspender otro de tus ordenadores, haz clic en **Suspender…** en él, en **Equipos** (en un
teléfono, en su página). Sus sesiones se pausan hasta que se reactive. Si nada pudiera reactivarlo
después, Kodosi te lo dice antes. **Equipos** muestra también los agentes que tiene cada ordenador y
sus versiones: **Instalar** pone un agente en ese ordenador, y **Actualizar** lo lleva a su versión
más reciente. Si alguna falla, **Ejecutar en una sesión** abre una sesión en ese ordenador con el
comando, para que veas lo que dice y puedas responderle.

### Reactivar un ordenador

Para reactivar un ordenador suspendido, haz clic en **Reactivar** en él, en **Equipos** (en un
teléfono, en su página), en una de sus sesiones o en la lista de ordenadores de una sesión nueva.
La señal de reactivación debe salir de la red del ordenador suspendido. Kodosi la envía desde el
dispositivo que usas cuando está en la misma red y, si no, desde otro de tus ordenadores de esa red
que esté despierto. Un iPhone o iPad siempre se lo pide a uno de tus ordenadores.

Un ordenador se reactiva por cable de red, no por Wi-Fi, y solo con Wake-on-LAN activado. **Mis
equipos** muestra si Kodosi puede reactivar cada ordenador.

Un Mac envía la señal de reactivación solo si Kodosi puede usar la red local. Permítelo en Ajustes
del Sistema, en **Privacidad y seguridad**. Desde Android 17, un teléfono o una tableta necesita lo
mismo: activa **Red local** en los **Ajustes** de Kodosi, que Android llama «Dispositivos cercanos».

Para asegurarte, haz clic en **Comprobar…** junto a **Reactivación desde la suspensión** en un
ordenador despierto, en **Equipos** (en un teléfono, en su página). Kodosi lo suspende, lo
reactiva y guarda el resultado: después de una reactivación correcta aparece allí una marca de
verificación. Quédate cerca del ordenador en la primera comprobación: si no se reactiva, reactívalo
a mano. Un PC con Windows y Modern Standby no tiene **Comprobar…**, porque Windows no muestra a las
apps cuándo se suspende.

### Claves de recuperación

Crea una clave de recuperación en **Ajustes** y guárdala en un lugar seguro. Si alguna vez pierdes
todos tus dispositivos, accede desde uno nuevo y selecciona **«Usar mi clave de recuperación»**
para conservar tus amigos y proyectos. Quita los dispositivos perdidos desde cualquiera de los que
conserves; si te han robado un dispositivo, genera después una clave de recuperación nueva.

## 7. Trabaja con amigos

Abre **Amigos** desde el menú situado junto a tu cuenta. Envía tu invitación, o pega la
invitación o el nombre de usuario de un amigo. Usar una invitación permite a Kodosi verificar
automáticamente la identidad de tu amigo. En el móvil puedes mostrar tu invitación como un código QR
para que un amigo lo escanee con su cámara o desde Kodosi; aun así, tendrá que confirmar que confía
en ti antes de enviar la solicitud.

<p align="center"><img src="../media/friends.webp" width="900" alt="La página Amigos mostrando dos amigos verificados."></p>

### Compartir una sesión

Abre el menú de acciones en la cabecera de una sesión, haz clic en **Compartir** y selecciona
amigos o proyectos. Cualquier persona con la que compartas la sesión obtiene control total con tus
permisos del sistema operativo en esa máquina. Tus otras sesiones siguen siendo privadas. Puedes
compartir desde cualquiera de tus dispositivos, también desde el móvil, mientras el ordenador que
ejecuta la sesión esté conectado. Kodosi te pide confirmación cada vez que alguien nuevo obtiene
acceso.

### Proyectos

Un proyecto reúne sesiones de cualquier carpeta u ordenador junto con un chat compartido y una
lista de tareas. Haz clic en `+` junto a **Proyectos**, empieza sesiones dentro del proyecto (o
comparte en él sesiones que ya tengas abiertas) e invita a tus amigos cuando estés listo.

<p align="center"><img src="../media/project.webp" width="900" alt="Claude Code actualiza los turnos de riego del huerto comunitario. En el chat del proyecto, Codex confirma que hay alguien para regar cada día de lunes a viernes."></p>

- Una sesión de un proyecto llega a los miembros que son amigos de su propietario, y cada miembro
  puede compartir las suyas. Si alguien comparte sesiones allí y aún no sois amigos, el proyecto
  lo indica y te ofrece añadirle. Quienes se unan más tarde ven de inmediato todo el historial del
  chat y las sesiones de sus amigos. Los archivos permanecen en el ordenador anfitrión de cada
  sesión.
- Crea tareas disponibles para cualquiera, reclámalas, libéralas, ciérralas con una nota resumen o
  vuelve a abrirlas.
- Vincula repositorios de GitHub o Gitea para sincronizar las issues con las tareas: al actualizar
  una tarea vinculada se actualiza la issue correspondiente. GitHub usa tu acceso de `gh` o el
  asistente de credenciales de Git; Gitea usa el asistente de credenciales de Git o
  `KODOSI_GITEA_TOKEN` junto con `KODOSI_GITEA_URL`. Las credenciales nunca salen de tu ordenador.
- Menciona una sesión en el chat con `@<session-name>` para entregar tu mensaje (etiquetado con
  tu nombre y el proyecto) directamente al agente que se ejecuta ahí; el agente decide cómo
  responder. Claude Code, Copilot CLI y Antigravity CLI dentro de Kodosi (además de Codex, Cursor y
  OpenCode cuando los inicia Kodosi, con OpenCode en macOS y Linux) saben automáticamente que están
  en Kodosi. Ejecuta `kodosi skill` para imprimir la [skill](../../runtime/skills/kodosi/SKILL.md)
  para cualquier otro agente. Dentro de una sesión de Kodosi, los comandos de proyecto detectan el
  proyecto actual automáticamente; fuera, pasa `--project <name>`.
- Eliminar un mensaje publicado por ti o por tu agente lo sustituye por un marcador de mensaje
  eliminado para todos. **Vaciar chat** oculta el historial hasta ese momento en todos tus
  dispositivos, dejándolo intacto para el resto de los miembros.

## 8. Usa la línea de comandos

La CLI `kodosi` controla exactamente las mismas sesiones que la app de escritorio, y los cambios
aparecen en la app al instante.

| Comando | Qué hace |
| --- | --- |
| `kodosi session start --agent claude --prompt "fix the failing test"` | Inicia un agente con tus últimos ajustes. Puedes modificarlos con `--account`, `--model`, `--effort`, `--context`, `--fast`, `--permissions`, `--output` y `--chat`. |
| `kodosi session start --directory <repository> --branch <name>` | Empieza una sesión en una rama nueva dentro de su propio worktree de Git. |
| `kodosi session start --computer <computer> --directory <folder>` | Empieza una sesión en otro de tus ordenadores. Las rutas relativas y `~` se resuelven respecto a tu directorio personal en esa máquina. Usa `kodosi devices list` para ver qué ordenadores están en línea. |
| `kodosi agent list` | Lista los agentes instalados, sus cuentas y tus últimos ajustes. |
| `kodosi agent usage` | Muestra el uso del plan y las horas de restablecimiento de las cuentas de Claude Code, Codex, Copilot CLI y Antigravity CLI en las que has iniciado sesión, aunque no haya sesiones abiertas. |
| `kodosi session list` | Lista las sesiones con sus nombres e ID (puedes pasar cualquiera de los dos como `<session>`). |
| `kodosi session read <session>` | Imprime el contenido actual de la pantalla. Añade `--history` para incluir el historial de desplazamiento, o `--conversation` para imprimir en su lugar la conversación del agente tal como la muestra el chat. |
| `kodosi session message <session> "Can you review my branch?"` | Envía un mensaje al agente de una sesión, etiquetado con el remitente y el origen. |
| `kodosi session agent <session> --model sonnet` | Cambia el modelo, el esfuerzo, el modo rápido o los permisos de un agente en ejecución. |
| `kodosi session input <session> --enter "make test"` | Escribe texto en un terminal. |
| `kodosi session keys <session> ctrl-c` | Envía pulsaciones de teclas a un terminal. |
| `kodosi session wait <session> --until done,failed` | Espera hasta que la sesión entre en uno de los estados indicados. |
| `kodosi session show <session>` | Enfoca la sesión en la app. |
| `kodosi dosi say "What needs me?"` | Envía un mensaje a Dosi (añade `--file <path>` para adjuntar archivos). Usa `kodosi dosi show` para imprimir la conversación y `kodosi dosi stop` para cancelar un turno. |
| `kodosi show <file>` | Abre un archivo en el lienzo de esta sesión, que se abre para las personas que están viendo la sesión. Usa `kodosi show <address>` para abrir una URL en su navegador compartido, `kodosi show browser` para abrir el navegador tal cual, `kodosi show screen` o `kodosi show window <words>` para mostrar la pantalla del ordenador a los dispositivos de su dueño, `kodosi canvas` para listar los elementos del lienzo y `kodosi canvas remove <file>` para quitar uno. |
| `kodosi browser open <address>` | Abre una URL en el navegador compartido de esta sesión (el resto de los comandos de agent-browser también funcionan). |
| `kodosi skill` | Imprime la skill de agente para colaborar en Kodosi; `kodosi skill canvas` imprime la skill del lienzo. |
| `kodosi dosi skill` | Imprime la skill que permite a otro agente actuar como Dosi. |
| `kodosi devices sleep <computer>` | Suspende otro de tus ordenadores. Sus sesiones se pausan hasta que se reactive. `kodosi devices keep-awake` con `agents`, `always` o `never` elige cuándo este ordenador se mantiene despierto. |
| `kodosi devices wake <computer>` | Reactiva un ordenador tuyo suspendido y espera hasta que esté en línea. `kodosi devices check-wake <computer>` comprueba que Kodosi puede reactivar un ordenador. `kodosi devices list` muestra si Kodosi puede reactivar cada ordenador. |
| `kodosi host` | Ejecuta el host de forma independiente para que las sesiones sigan funcionando tras cerrar la app. Usa `kodosi host stop` para detener un host en segundo plano. |

`message`, `input` y `keys` no se ejecutan mientras estés escribiendo activamente en ese terminal.
`message` tampoco se ejecuta mientras el agente espera la respuesta de una persona.

## Si algo no conecta

- Comprueba que el ordenador anfitrión de la sesión está en línea con Kodosi en ejecución y que la
  sesión sigue compartida.
- Un dispositivo recién añadido puede estar aún pendiente de aprobación, o un amigo cuya identidad
  haya cambiado puede necesitar una nueva verificación en **Amigos**.
- Después de perder la conexión, Kodosi vuelve a mostrar el estado actual. Si una sesión remota
  muestra **Sin conexión**, este dispositivo no puede llegar al servidor; comprueba tu conexión de
  red. Kodosi se reconecta automáticamente, o haz clic en **Reintentar** para intentarlo de
  inmediato.
- Cuando un ordenador anfitrión se desconecta, sus sesiones se reconectan automáticamente en
  cuanto vuelve a estar en línea (salvo que se hayan cerrado mientras tanto). Para quitar una
  sesión sin conexión de tu lista, haz clic en su `×`: **Ocultar hasta que vuelva** la oculta
  temporalmente, y **Cerrar para siempre** la cierra de forma definitiva cuando el ordenador vuelva
  a conectarse.
- Si Kodosi avisa de que la entrega de tu entrada ha sido incierta, revisa la pantalla del terminal
  antes de volver a ejecutar el comando.
