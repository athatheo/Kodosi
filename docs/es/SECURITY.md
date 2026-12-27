# Seguridad

[English](../SECURITY.md) · [Deutsch](../de/SECURITY.md) · [Ελληνικά](../el/SECURITY.md) · **Español** · [Français](../fr/SECURITY.md) · [Italiano](../it/SECURITY.md) · [日本語](../ja/SECURITY.md) · [한국어](../ko/SECURITY.md) · [简体中文](../zh-Hans/SECURITY.md)

Tus dispositivos cifran de extremo a extremo el tráfico de las sesiones y el contenido de los
proyectos. Las claves privadas solo pueden salir del dispositivo cifradas. El servidor enruta
las conexiones y guarda los registros cifrados de los proyectos. No puede leer ni ejecutar tus
comandos.

Para ver el modelo de amenazas completo, los mecanismos criptográficos y las limitaciones
conocidas, consulta el [diseño del cifrado](../CRYPTOGRAPHY.md) (en inglés). Ningún tercero
independiente ha auditado todavía este diseño ni su implementación.

## Qué permite compartir

Compartir una sesión concede a los destinatarios control total con tus privilegios del sistema
operativo en ese ordenador. Compartir una sesión en un proyecto la pone a disposición de todos tus
amigos en ese proyecto, incluidos los que se unan más adelante. Como una sesión compartida se
ejecuta como tú, cualquiera que entre en ella también puede ejecutar `kodosi` como tú y leer o
modificar archivos en esa máquina. Comparte sesiones solo con personas a quienes confíes ese
ordenador.

Kodosi no restringe lo que los participantes o sus agentes pueden hacer dentro de una sesión o un
proyecto compartidos. Eliminar a un amigo revoca de inmediato su acceso a tus sesiones y saca a
ambos de los proyectos que pertenezcan al otro. Bloquear a un usuario hace lo mismo e impide
futuras solicitudes de amistad.

Antes de que alguien nuevo entre en tus sesiones o proyectos, Kodosi te pregunta en la app del
dispositivo donde empieza el cambio, también cuando lo pide el comando `kodosi`, por ejemplo para un
agente. Esto protege frente a errores y agentes; quien escribe en una sesión que compartiste actúa
como tú y puede saltarse esta pregunta.

Cada uno de tus dispositivos aprobados puede controlar todas tus sesiones, elegir con quién las
compartes, iniciar otras nuevas en tus demás ordenadores que ejecuten Kodosi, escribir a Dosi en
esos ordenadores y usar su lienzo (donde Dosi actúa con el mismo acceso local que cuando lo usas
directamente). Quitar un dispositivo revoca su acceso a las sesiones y a Dosi.

### Lienzo y navegador compartido

Todas las personas con acceso a una sesión pueden ver y editar los archivos de su lienzo y usar su
navegador compartido, así que accede en un navegador compartido solo a cuentas que todos
los participantes deban poder usar. Las sesiones compartidas nunca reutilizan los accesos de
navegador que tengas guardados en sesiones privadas. Las sesiones compartidas también mantienen los
controles de bloqueo de anuncios separados de los ajustes de tu ordenador, así que los participantes
no pueden desactivar el bloqueador de tu ordenador ni ver tus sitios excluidos. Los archivos del
lienzo son archivos normales en el ordenador anfitrión.

Cualquier participante de la sesión puede escuchar la pestaña activa. El sonido empieza
desactivado en cada dispositivo. Activarlo en el navegador no enciende el micrófono del equipo
anfitrión ni captura el sonido de otras aplicaciones.

Las páginas HTML y las vistas de documentos en directo se ejecutan dentro de un marco aislado sin
acceso a la red, sin acceso a archivos y sin almacenamiento persistente. Un navegador compartido no
abre ningún puerto de depuración. Los agentes llegan a cada una de sus ventanas por un puerto local
que rechaza a quien no tenga el token secreto de esa ventana. Los sitios en el navegador compartido
pueden guardar como máximo una descarga en la carpeta de la sesión por cada acción de un usuario o
agente, y solo acceden a tu portapapeles cuando copias de forma explícita.

En Linux, Kodosi solo renderiza páginas donde puede ejecutarse el sandbox de Chromium. En Ubuntu,
Kodosi incluye un perfil de AppArmor que permite a la app, a su proceso de renderizado y a Kodosi
Browser crear los user namespaces que necesita el sandbox de Chromium. Por el mismo motivo, el
navegador compartido no se ejecuta como root en Linux.

Las apps de Kodosi no incluyen Kodosi Browser de fábrica. La primera vez que abres un navegador
compartido en un ordenador, Kodosi lo descarga desde las versiones de Kodosi publicadas en GitHub, y
busca actualizaciones a diario en el feed de actualizaciones de Kodosi, en `updates.kodosi.com`. Las
descargas solo se aceptan si el feed de actualizaciones lleva una firma válida de la clave de
actualizaciones de Kodosi y el SHA-256 del archivo coincide con el del feed.

### Qué envía Kodosi Browser a Google

Kodosi Browser es Chromium, que se conecta por sí solo a estos servicios de Google, sin enviar tus
cookies a ninguno de ellos:

- Actualizaciones de sus componentes, como la lista de certificados revocados: aproximadamente cada
  cinco horas pregunta a `update.googleapis.com` si hay versiones nuevas, y las descarga de los
  servidores de descarga de Google (como `edgedl.me.gvt1.com`). Envía el ID y la versión de cada
  componente, su propia versión, y el sistema operativo y el procesador, pero ningún dato de
  navegación.
- Navegación segura: mantiene listas de sitios peligrosos obtenidas de
  `safebrowsing.googleapis.com`, y solo envía el estado de sus listas. Cuando una dirección
  coincide con una lista, envía solo los primeros 4 bytes del hash de la dirección. Si la
  comprobación de phishing que se ejecuta por separado en tu ordenador detecta una página
  sospechosa, envía la dirección completa a `sb-ssl.google.com` para confirmarlo.
- Hora de la red: si el navegador no está seguro de la hora, consulta `clients2.google.com`.
  Usa la hora que recibe para comprobar si el certificado de un sitio ha caducado, aunque tu
  reloj esté mal. La solicitud no contiene información sobre ti.

La opción **Predicciones de formularios de Google** permanece desactivada hasta que la actives en
**Ajustes › Navegador**. Una vez activada, Kodosi Browser envía a `content-autofill.googleapis.com`
un hash de cada formulario que muestra, calculado a partir del nombre del sitio y de los nombres de
los campos del formulario, y Google responde para qué sirve cada campo. Cuando envías un formulario,
también indica qué tipo de datos contenía cada campo, nunca lo que escribiste. Kodosi Browser nunca
se conecta a `www.google.com` antes de una búsqueda, y nunca pregunta a Google, con tus cookies de
Google, si la propia barra de direcciones de Chrome puede ofrecer el Modo IA.

La opción **Cookies entre sitios** también permanece desactivada hasta que la actives en
**Ajustes › Navegador**. Mientras está desactivada, un sitio que aparece dentro de la página de otro
sitio, como un vídeo de YouTube o un botón de acceso, no recibe allí sus cookies, así que
no puede reconocerte en los distintos sitios que visitas.

**Bloquear anuncios y rastreadores** funciona de forma local dentro de Kodosi Browser con las listas
de filtros EasyList y EasyPrivacy incluidas, por lo que comprobar las solicitudes nunca se comunica
con ningún servicio de terceros.

### La pantalla de un ordenador

Al activar compartir pantalla en los ajustes de Kodosi de un ordenador, cada uno de tus dispositivos
aprobados puede ver y controlar la pantalla entera de ese ordenador, no solo sus sesiones, desde el
lienzo de sus sesiones. Tus amigos nunca la ven, ni siquiera en una sesión que compartes con ellos,
y el vídeo, las entradas y el texto del portapapeles viajan cifrados de extremo a extremo igual que
las propias sesiones. En un Mac necesita los permisos de Grabación de pantalla y Accesibilidad, que
los programas de tus terminales heredan igual que el resto de permisos de Kodosi. En Linux, el
escritorio concede el uso compartido a Kodosi a través de su portal de pantalla compartida y muestra
su propio aviso mientras se comparte. Un escritorio X11 no tiene ese portal y permite a cualquier
programa ver y controlar la pantalla, así que allí basta con activar compartir en Kodosi. Kodosi
solo comparte una pantalla de tu propia cuenta, nunca la de otra cuenta en el mismo ordenador.
Mientras alguien mira, la barra de menús o la bandeja del sistema, o una notificación en un
escritorio X11 sin bandeja, indica qué dispositivos están mirando; desactivar compartir o pulsar
**Dejar de compartir** allí corta todas las vistas.

En Linux, una cuenta sin sesión iniciada en un escritorio no necesita este ajuste. Cuando uno de tus
dispositivos aprobados abre la pantalla, Kodosi inicia el escritorio de esa cuenta en una pantalla
virtual frente a la que no hay nadie. Tus dispositivos pueden ver y controlar ese escritorio. Eso no
les da más de lo que ya dan los terminales de esa cuenta.

Mientras un dispositivo controla la pantalla, el texto copiado en el ordenador va a ese dispositivo, y
pegar en él entrega al ordenador el texto de ese dispositivo. El texto que un gestor de contraseñas
marca como privado se queda en el ordenador. Mientras la persona en el ordenador usa su ratón o su
teclado, la entrada de los espectadores espera un momento, y una pantalla bloqueada sigue bloqueada:
los espectadores ven que está bloqueada, no lo que muestra.

### Ventanas de aplicaciones

En una sesión privada, el programa puede listar ventanas y controlar una a la vez sin pedir
permiso para cada una. Otro ordenador debe pertenecer a tu cuenta y permitir el uso compartido.
Las conexiones entre dispositivos están cifradas. Ver la ventana no envía ninguna entrada.
Al hacer clic o escribir en ella, el agente se pausa y se envía la entrada. El portapapeles
no se comparte. El control termina al bloquear, compartir la sesión o reiniciar,
tras cinco minutos de inactividad o al cabo de una hora como máximo. También termina si la
ventana se cierra, se minimiza o sale del escritorio visible. En un Mac, termina también al
pulsar Escape dos veces en cualquier aplicación. Lo que el programa ya leyó puede permanecer
en el historial del proveedor.

Si el agente usa otro ordenador y alguien hace clic o escribe en la ventana desde ese mismo
ordenador, el control remoto termina. Quien esté viendo la ventana no puede reanudarlo en su nombre.

**Control en vivo** se inicia con el micrófono apagado. El reconocimiento de voz y la coincidencia
exacta de nombres de controles se realizan en el dispositivo. En un Mac compatible, Apple
Intelligence puede interpretar otras frases. Si eliges Copilot Decisions, Copilot recibe las
frases sin coincidencia y los nombres de los controles candidatos, pero no audio ni imágenes.
Las solicitudes consumen la cuota de tu cuenta.

### Voz y agentes

El dictado usa el reconocimiento del dispositivo de forma predeterminada. Si activas Soniox con
tu propia clave, el audio va directamente a tu proyecto de Soniox en la región elegida. En
Android, la lectura en voz alta usa la voz del sistema si Soniox está desactivado. Algunas voces
requieren una conexión de red.

El dictado crea un borrador. Al terminar de hablar con Dosi, el texto se envía a Dosi en el
ordenador elegido. Las solicitudes de bocetos van a Dosi o a la sesión que elijas. La
configuración del agente determina si el modelo se ejecuta en local o usa un servicio remoto.

### Transcripciones de reuniones

Con el procesamiento de voz local, un agente puede iniciar una grabación en su propia sesión con `kodosi meeting start`. Con la
opción `--everyone-knows` confirma que todas las personas que hablan saben que se está
transcribiendo la conversación. Kodosi no vuelve a preguntar. macOS requiere acceso al micrófono
y, para las llamadas, al audio del sistema. Los programas de los terminales de Kodosi heredan
estos permisos.

De forma predeterminada, Kodosi transcribe la conversación en tu Mac sin guardar ni enviar el audio. Descarga versiones
fijas de los modelos de voz de Hugging Face mediante HTTPS. La transcripción es un archivo
Markdown en el Mac. Las personas con las que compartes la sesión pueden leerla en directo en el
lienzo. Las reuniones de Dosi aparecen en su propio lienzo. Cuando el agente lee la
transcripción para redactar las notas, su proveedor recibe el texto.

Con **Usar Soniox para la voz**, el audio del micrófono y de la llamada seleccionada, las
indicaciones de idioma y el texto que se va a leer en voz alta se envían directamente a Soniox en
la región de tu proyecto. Soniox procesa el contenido y cobra el uso a tu cuenta. El servidor de
Kodosi guarda los ajustes y la clave cifrados para tus dispositivos aprobados, no el audio.
Inicia la reunión en la app para Mac y confirma que todos aceptan el envío o elige el
procesamiento local para esa reunión. Quitar una clave de Kodosi no la revoca. Si pierdes un
dispositivo, revoca la clave en Soniox e introduce otra.

### Versiones e instalaciones de los agentes

**Equipos** muestra qué versión de cada agente tiene un ordenador y si hay una más reciente. Para
conocer la versión más reciente, ese ordenador pregunta al editor del agente, solo por los agentes
que tiene y como mucho cada 30 minutos, salvo que le pidas que vuelva a comprobarlo: por Claude Code
en `downloads.claude.ai`; por Codex, Copilot CLI y OpenCode en sus páginas de versiones de
`github.com` (por OpenCode, primero en `registry.npmjs.org`); por Cursor en `cursor.com`; y por
Antigravity CLI en la dirección de su actualizador en Google Cloud. Cada petición lleva la versión
de Kodosi y nada sobre ti, tu cuenta ni tus sesiones. **Instalar** y **Actualizar** ejecutan en ese
ordenador el instalador o el comando de actualización del propio agente, y solo tus propios
dispositivos pueden iniciarlos.

## Conexiones directas

Cuando dos de tus propios dispositivos pueden comunicarse directamente entre sí, en la misma red
local o mediante NAT traversal, el tráfico de sesiones viaja directamente entre ambos con el mismo
cifrado de extremo a extremo en lugar de pasar por el servidor de retransmisión. Ambos dispositivos
ven las direcciones IP del otro. Cuando no pueden, el tráfico pasa por UDP a través del servidor de
retransmisión con el mismo cifrado, y ninguno de los dos ve la dirección IP del otro.

Para descubrir su dirección pública, Kodosi consulta el servidor de Kodosi, que
ya ve esa IP. Mientras busca o mantiene cualquiera de estas conexiones (y durante un minuto después), el
dispositivo mantiene abierto un único puerto UDP y solo acepta conexiones procedentes de
dispositivos que ven alguna de tus sesiones. Las sesiones compartidas con otras personas pasan siempre por el
servidor de retransmisión, de modo que otros usuarios nunca ven tus direcciones IP.

## Qué ve el servicio

El servidor ve los registros de cuentas y dispositivos, la pertenencia a proyectos, los metadatos
de proyectos y sesiones, el tipo de agente y el estado comunicado de cada sesión (como
trabajando o esperando aprobación, nunca el texto del terminal), qué sesión aloja el lienzo de Dosi,
si ya has visto ese estado, las cabeceras de enrutamiento, los tiempos y los tamaños del texto
cifrado (salvo en el tráfico que sigue una ruta directa punto a punto). También ve el estado de
actividad de cada dispositivo (en Kodosi, en otra app de escritorio o inactivo) para que las
notificaciones lleguen únicamente a un dispositivo activo. No ve cómo se reactivan tus ordenadores:
sus direcciones de red y sus ajustes de reactivación solo viajan entre tus propios dispositivos,
cifrados de extremo a extremo.

Tus notas se guardan igual que el contenido de los proyectos: tus dispositivos las cifran y las
firman, y el servidor solo conserva el texto cifrado. Aun así, puede saber qué semanas tienen notas,
cuánto contiene cada semana o página y cuándo cambia, pero no lo que dicen. Cada dispositivo también
guarda una copia de tus notas en su propio almacenamiento, y la copia se queda allí cuando cierras
sesión. Al eliminar tu cuenta, tus notas se eliminan del servidor, y cada dispositivo conserva su
copia. En el dispositivo donde eliminas la cuenta, esa copia pasa a ser notas sin cuenta, que se
unen a la cuenta que inicie sesión allí después. Si inicias una identidad nueva, el servidor también
las elimina, y cada dispositivo que vuelvas a aprobar trae de vuelta las notas que conservó.

Tu conversación con Dosi, las instrucciones de Dosi y el archivo de memoria de Dosi se guardan de
la misma forma: el servidor solo conserva el texto cifrado, y solo tus dispositivos aprobados pueden
leerlos. El agente con el que funciona Dosi, Claude Code, Codex o Copilot CLI, recibe las instrucciones y la
memoria de Dosi con cada conversación, igual que recibe tus mensajes.

Las notificaciones push móviles viajan a través de APNs de Apple o FCM de Google. Esos proveedores
ven los ID de las sesiones que están esperando, han terminado o han fallado junto con su tipo de
agente y su estado, nunca los nombres ni el contenido de las sesiones.

El cifrado no oculta estos metadatos ni protege frente a caídas del servidor. Quitar un dispositivo
corta su acceso a partir de ese momento; si pierdes o te roban un dispositivo, genera también una
clave de recuperación nueva para dejar fuera ese dispositivo. Si alguien inicia una identidad nueva
en tu cuenta mientras sigues teniendo dispositivos activos, el servidor la retrasa 24 horas y avisa
a tus dispositivos actuales para que puedas cancelarla. Las credenciales de GitHub y Gitea
permanecen en tu ordenador.

Para denunciar una respuesta o imagen, mantén pulsado o haz clic derecho y elige **Denunciar…**. En
el chat del proyecto usa el menú del mensaje. Para un boceto, usa el selector de bocetos. Al iniciar
sesión, la app muestra el servidor que recibe la denuncia. Su operador puede leer el ID de tu
cuenta, lo que denuncias y el texto que escribas. Solo se incluye el texto que añadas. No se
adjuntan archivos. Las denuncias se eliminan al cabo de 30 días o antes si se elimina la cuenta
correspondiente.

Eliminar tu cuenta borra sus dispositivos, datos de recuperación, lista de amigos, elementos
compartidos activos y proyectos propios. Tus mensajes en proyectos de otras personas se eliminan. Se
conservan las tareas compartidas y los enlaces a repositorios. Los dispositivos se actualizan al
volver a conectarse. Pueden conservarse copias exportadas y el historial firmado de miembros con los
nombres de los dispositivos. El servidor conserva durante 30 días el emisor y el sujeto del acceso
eliminado para rechazar tokens emitidos anteriormente.

## Comprobar una descarga

Cada versión incluye `SHA256SUMS` (el resumen SHA-256 de cada artefacto) y `SHA256SUMS.asc`,
firmado con la misma clave de Kodosi que firma el repositorio apt. Coloca ambos archivos junto a tu
descarga y ejecuta:

```sh
curl -fsSLO https://updates.kodosi.com/apt/kodosi-archive-keyring.pgp
gpgv --keyring ./kodosi-archive-keyring.pgp SHA256SUMS.asc SHA256SUMS
shasum -a 256 --ignore-missing -c SHA256SUMS
```

`gpgv` (de GnuPG) debe indicar una firma válida de la clave
`E8007A36D199B6EE755B1EE9C612C00442E52299`, y `shasum` debe mostrar `OK` para tu archivo.

## Informar de una vulnerabilidad

Usa el [informe privado de vulnerabilidades de GitHub](https://github.com/johnkozaris/Kodosi/security/advisories/new)
o escribe a [security@kodosi.com](mailto:security@kodosi.com) indicando el commit o la versión, los
pasos para reproducirla, el impacto y los logs sin datos sensibles. Por favor, mantén los detalles
de vulnerabilidades fuera de las issues públicas.
