# Midway of Madness: overlay y compendio (app no oficial)

Aplicación de escritorio para Windows que acompaña el modo de evento **Midway of Madness** de
Dota 2. Muestra qué item armar, qué falta y cuánto oro cuesta sin salir de la partida, y guarda
un historial de lo jugado.

> **Aviso.** Este es un proyecto personal, desarrollado por una sola persona para su propio uso
> y publicado sin fines de lucro. No es un producto oficial ni está afiliado, patrocinado ni
> respaldado por Valve Corporation. Lee el [aviso legal](#aviso-legal) antes de usarlo.

## Funciones

- **Compendio**: héroes, items, rutas de crafteo y Recuerdos del evento, en español e inglés.
- **Overlay sobre el juego** (F6): progreso de cada item según tu inventario y tu oro. Con F7
  los clics pasan al juego.
- **Árboles fijados**: el árbol de crafteo de un item en una ventana propia sobre el juego.
- **Tienda**: bajo cada item ofrecido, qué puedes armar con él.
- **Historial de partidas**: items en orden, resultado, eventos, chat y los jugadores de la
  partida con sus items finales.
- **Builder**: una build por héroe, con los items en el orden en que quieres conseguirlos. En
  partida, el overlay, la tienda y los árboles fijados marcan con "Builder" lo que te falta.
- **Checklist**: héroes con los que ganaste y Recuerdos conseguidos, que se pueden marcar
  leyendo una captura de la colección del juego.

## Requisitos

- Windows 10 o posterior.
- Dota 2 instalado mediante Steam.
- La lectura de la tienda funciona solo a 1920 × 1080.

## Instalación

1. Descarga `midway_app.exe` desde la sección
   [Releases](https://github.com/leo-kleis/app-midway-of-madness/releases).
2. Guárdalo en una carpeta donde tengas permiso de escritura (la actualización reemplaza ese
   mismo archivo) y ábrelo. El ejecutable no está firmado digitalmente, por lo que Windows
   SmartScreen puede mostrar una advertencia la primera vez.
3. La primera vez prepara sus datos a partir de tu instalación de Dota 2 (alrededor de un
   minuto) y ofrece instalar el archivo de Game State Integration. Reinicia Dota 2 después de
   instalarlo.

## Actualizaciones

Al abrirse, la app consulta las versiones publicadas en este repositorio. Si hay una más nueva
muestra un aviso con el botón **Actualizar y reiniciar**, que descarga el ejecutable, lo deja en
el lugar del anterior y reinicia la app. Nunca se instala nada sin que lo pidas, y el botón no se
ofrece durante una partida.

Las versiones siguen [Versionado Semántico 2.0.0](https://semver.org/lang/es/).

## Cómo obtiene los datos

La app no incluye ni redistribuye contenido del juego. Todo lo obtiene en tu equipo:

- **Datos e iconos**: los lee de los archivos de tu instalación local de Dota 2.
- **Estado de la partida**: lo recibe por
  [Game State Integration](https://developer.valvesoftware.com/wiki/Counter-Strike:_Global_Offensive_Game_State_Integration),
  el mecanismo que Valve ofrece para que el juego envíe datos a programas externos. Para
  activarlo, la app copia un archivo de configuración en la carpeta `cfg` de Dota 2.
- **Tienda**: la lee de una zona de la pantalla.

La app no modifica los archivos del juego fuera de ese archivo de configuración, no inyecta
código en su proceso y no lee su memoria.

## Conexiones de red y privacidad

La app no tiene cuentas, telemetría ni publicidad. Se conecta solo a estos servicios:

| Servicio | Para qué | Qué envía |
|---|---|---|
| GitHub (este repositorio) | Saber si hay una versión nueva y descargarla | Nada propio de ti |
| GitHub (SteamDatabase/GameTracking-Dota2) | Descargar el listado de items del evento | Nada propio de ti |
| CDN de imágenes de Dota 2 | Retratos de héroes e iconos que falten en tu instalación | Nada propio de ti |
| [OpenDota](https://www.opendota.com/) | Completar el historial con los jugadores de una partida | El id de esa partida |

Todo lo demás (configuración, historial de partidas y checklist) se guarda únicamente en tu
equipo, en `%LOCALAPPDATA%\MidwayOfMadness`.

## Compilar desde el código

Requiere [Rust](https://www.rust-lang.org/) estable reciente en Windows con las herramientas de
compilación de MSVC y el Windows SDK (su `rc.exe` incluye el icono en el ejecutable).

```powershell
cargo build --release
```

El ejecutable queda en `target\release\midway_app.exe`.

## Aviso legal

- **Sin afiliación.** Dota 2, Dota, Midway of Madness y los nombres, logotipos e imágenes
  asociados son marcas comerciales o marcas registradas de Valve Corporation. Este proyecto es
  independiente: no ha sido creado, revisado ni autorizado por Valve.
- **Sin contenido del juego.** El repositorio contiene solo código propio. Los iconos, textos y
  datos del juego pertenecen a sus titulares y la app los lee de la instalación de cada usuario.
- **Sin fines de lucro.** El autor no vende ni monetiza esta aplicación, no acepta pagos por
  ella y no ofrece soporte comercial. La licencia tampoco permite que terceros la exploten
  comercialmente.
- **Sin garantía.** El software se entrega "tal cual", sin garantía de ningún tipo, en los
  términos de su licencia. El autor no responde por daños, pérdida de datos ni sanciones sobre
  una cuenta de juego derivados de su uso.
- **Uso bajo tu responsabilidad.** Las condiciones de uso de Steam y de Dota 2 pueden cambiar.
  Verificar que el uso de herramientas de terceros esté permitido es responsabilidad de quien
  las usa.

## Licencia

Publicado bajo la [PolyForm Noncommercial License 1.0.0](LICENSE.md). Es una licencia de
código disponible (*source-available*), no una licencia de código abierto en el sentido de la
OSI:

- **Permitido**: usar, estudiar, modificar y redistribuir el código para fines no comerciales,
  como uso personal, estudio, investigación o proyectos de aficionado.
- **No permitido**: vender la aplicación o usarla, completa o en parte, con fines comerciales.
- **Al redistribuir**: debes incluir los términos de la licencia (o su URL) y la línea de aviso
  que sigue.

Required Notice: Copyright (c) 2026 leo-kleis (https://github.com/leo-kleis/app-midway-of-madness)

La tipografía Geist incluida en `assets/fonts` se distribuye bajo la SIL Open Font License 1.1
(`assets/fonts/OFL.txt`).

## Disclaimer (English)

This is an unofficial, personal, non-profit fan project. It is not affiliated with, endorsed by
or sponsored by Valve Corporation. Dota 2, Dota and Midway of Madness are trademarks of Valve
Corporation. The repository contains no game assets: the app reads them from each user's own
Dota 2 installation. The software is provided "as is", without warranty of any kind, under the
terms of the PolyForm Noncommercial License 1.0.0: commercial use is not permitted. Use it at
your own risk.
