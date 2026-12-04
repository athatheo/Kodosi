# Seguridad

[English](../SECURITY.md) · [Deutsch](../de/SECURITY.md) · [Ελληνικά](../el/SECURITY.md) · **Español** · [Français](../fr/SECURITY.md) · [Italiano](../it/SECURITY.md) · [日本語](../ja/SECURITY.md) · [한국어](../ko/SECURITY.md) · [简体中文](../zh-Hans/SECURITY.md)

El tráfico de las sesiones y el contenido de los proyectos se cifran de extremo a extremo en tus
dispositivos, y las claves privadas nunca salen de ellos sin cifrar. El servidor enruta las
conexiones y guarda los registros cifrados de los proyectos; nunca ejecuta comandos ni ve su texto
en claro. Para ver el modelo de amenazas completo, los mecanismos criptográficos y las limitaciones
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
navegador que tengas guardados en sesiones privadas. Los archivos del lienzo son archivos
normales en el ordenador anfitrión.

Las páginas HTML y las vistas de documentos en directo se ejecutan dentro de un marco aislado sin
acceso a la red, sin acceso a archivos y sin almacenamiento persistente. Mientras un navegador
compartido está activo, su puerto de depuración y el puerto del controlador de cada ventana
escuchan en `127.0.0.1` o `::1`, lo que significa que otras cuentas locales del sistema operativo
en esa misma máquina pueden acceder a ellos. Los sitios en el navegador compartido pueden guardar
como máximo una descarga en la carpeta de la sesión por cada acción de un usuario o agente, y solo
acceden a tu portapapeles cuando copias de forma explícita.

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
  `safebrowsing.googleapis.com`, y solo envía el estado de sus listas. Cuando la dirección de una
  página coincide con una lista, envía los primeros 4 bytes de un hash de la dirección, nunca la
  dirección. Si la comprobación de phishing que hace en tu ordenador considera que una página es de
  phishing, envía la dirección de esa página a `sb-ssl.google.com` para confirmarlo.
- Hora de la red: cuando no está seguro de la hora, pregunta a `clients2.google.com`, que le indica
  si el certificado de un sitio ha caducado aunque tu reloj esté mal. La solicitud no contiene nada
  sobre ti.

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

### La pantalla de un ordenador

Si activas compartir la pantalla en los ajustes de Kodosi de un ordenador, cada uno de tus
dispositivos aprobados puede ver y controlar toda la pantalla de ese ordenador, no solo sus
sesiones, desde el lienzo de sus sesiones. Tus amigos nunca la ven, ni siquiera en una sesión
que compartes con ellos, y el vídeo, la entrada y el texto del portapapeles viajan cifrados de
extremo a extremo como las propias sesiones. Una parte independiente de Kodosi se encarga de la
captura y de la entrada. En un Mac tiene los permisos de grabación de pantalla y de accesibilidad
que esto necesita, así que los programas de tus terminales no los obtienen. En Linux, el escritorio
autoriza a Kodosi a compartir la pantalla mediante su portal de pantalla compartida y muestra su
propio aviso cuando la pantalla se está compartiendo. Un escritorio en X11 no tiene ese portal y
deja que cualquier programa del escritorio vea y controle la pantalla, así que allí basta con
activar la función en Kodosi. Kodosi solo comparte una pantalla de tu propia cuenta, nunca la de
otra cuenta del mismo ordenador. Mientras alguien mira, la barra de menús o la bandeja del sistema
del ordenador, o una notificación en un escritorio X11 sin bandeja, indica qué dispositivos están
mirando; desactivar la función, o pulsar **Dejar de compartir** allí, termina todas las vistas.

En Linux, una cuenta que no ha iniciado sesión en ningún escritorio no necesita este ajuste. Cuando
uno de tus dispositivos aprobados abre la pantalla, Kodosi inicia el escritorio de esa cuenta en una
pantalla virtual, frente a la que no hay nadie. Tus dispositivos pueden ver y controlar ese
escritorio. Esto no les da más de lo que ya les dan los terminales de esa cuenta.

En un Mac, esta parte de Kodosi además pregunta a quien está frente al Mac, en un aviso propio,
antes de atender una cuenta: una vez por cada cuenta, cuando se activa la función. Ningún programa
puede hacer que aparezca este aviso; solo puede hacerlo tu propio clic en el interruptor de Kodosi.
El aviso nombra la cuenta, y su servidor cuando no es el de Kodosi, así que un programa del Mac que
inicie su propio Kodosi con otra cuenta no obtiene nada salvo que esa persona permita esa cuenta.
Solo esta parte de Kodosi puede leer o cambiar las respuestas, que se quedan en ese Mac, y
desactivar la función, o pulsar **Dejar de compartir**, las retira todas.

Mientras un dispositivo controla la pantalla, el texto que se copia en el ordenador va a ese
dispositivo, y al pegar en él, el ordenador recibe el texto de ese dispositivo. El texto que un
gestor de contraseñas marca como privado se queda en el ordenador. Cuando la persona que está frente
al ordenador usa su ratón o su teclado, la entrada de quienes miran espera un momento, y una
pantalla bloqueada sigue bloqueada: quienes miran ven que está bloqueada, no lo que muestra.

### Una llamada que Dosi escucha

En un Mac, solo tú inicias la escucha, en la app Kodosi, después de confirmar que todos los que
hablan lo saben; los agentes y el comando `kodosi` no pueden iniciarla. El sonido de la llamada o de
la sala y de tu micrófono se convierte en texto en el Mac y nunca se guarda ni se envía a ningún
sitio. La transcripción es un archivo en la carpeta de Dosi en ese Mac, que el agente de Dosi lee
como sus otros archivos, así que su proveedor recibe el texto cuando Dosi escribe las notas.
Escuchar una llamada pide a macOS el micrófono y el sonido de otras apps, y una reunión en la sala,
solo el micrófono; los programas de tus terminales heredan ambos, como heredan los demás permisos de
Kodosi. Los modelos de voz llegan de Hugging Face por una conexión cifrada, cada uno en una versión
fija, la primera vez que haces clic en el botón de escuchar.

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

Tu conversación con Dosi, las instrucciones de Dosi y las líneas que Dosi recuerda sobre ti se
guardan de la misma forma: el servidor solo conserva el texto cifrado, y solo tus dispositivos
aprobados pueden leerlos. El agente con el que funciona Dosi, Claude Code o Codex, recibe las líneas
con cada conversación, igual que recibe tus mensajes.

Las notificaciones push móviles viajan a través de APNs de Apple o FCM de Google. Esos proveedores
ven los ID de las sesiones que están esperando, han terminado o han fallado junto con su tipo de
agente y su estado, nunca los nombres ni el contenido de las sesiones.

El cifrado no oculta estos metadatos ni protege frente a caídas del servidor. Quitar un dispositivo
corta su acceso a partir de ese momento; si pierdes o te roban un dispositivo, genera también una
clave de recuperación nueva para dejar fuera ese dispositivo. Si alguien inicia una identidad nueva
en tu cuenta mientras sigues teniendo dispositivos activos, el servidor la retrasa 24 horas y avisa
a tus dispositivos actuales para que puedas cancelarla. Las credenciales de GitHub y Gitea
permanecen en tu ordenador.

Eliminar tu cuenta borra sus dispositivos, datos de recuperación, lista de amigos, elementos
compartidos activos y proyectos propios. Los mensajes que publicaste en proyectos de otras personas
permanecen sin una cuenta asociada. El servidor conserva durante 30 días el emisor y el sujeto del
acceso eliminado para rechazar tokens emitidos anteriormente.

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
