<p align="center">
  <img src="docs/img/logo.png" alt="Logo de Fobos: una luna con cráteres y una órbita naranja" width="128">
</p>

<h1 align="center">Fobos</h1>

<p align="center">
  Editor de fotos RAW para Linux y Windows.<br>
  No destructivo, acelerado por GPU y sin nube: todo ocurre en tu equipo.
</p>

![Fobos editando una foto: biblioteca a la izquierda, imagen en el centro y ajustes con curva a la derecha](docs/img/editor.jpg)

Fobos es para quien revela sus fotos en Lightroom y quiere hacerlo también en Linux, sin suscripción y sin perder su trabajo: **abre tus presets y catálogos de Lightroom con las máscaras incluidas**, y las deja editables.

Está construido sobre [RapidRAW](https://github.com/CyberTimon/RapidRAW), de Timon Käch y colaboradores.

> **Estado: 0.1.0, primera versión.** Probada en Fedora 44 con archivos RAF de una Fujifilm X-T20. En Windows todavía no se ha probado.

## Tus presets de Lightroom, con máscaras

![Antes y después: un preset con dos máscaras radiales sobre tierra roja y otro con máscara de cielo sobre una montaña](docs/img/antes-despues.jpg)

_Izquierda, original. Derecha, un preset en formato de Lightroom. Arriba, dos máscaras radiales; abajo, máscara de cielo calculada por IA en el equipo._

![Panel de presets importados, con miniatura de cada uno y un icono en los que llevan máscaras](docs/img/presets.jpg)

| En Lightroom                                                 | En Fobos                               |
| ------------------------------------------------------------ | -------------------------------------- |
| Degradado lineal y radial, también girado                    | Se mantiene y se puede mover           |
| Pincel, con flujo, dureza y borrador                         | Trazos editables                       |
| Seleccionar sujeto y seleccionar cielo                       | La IA local los recalcula en cada foto |
| Personas: piel, pelo, ojos, cejas, labios, dientes, ropa     | Una máscara por parte                  |
| Paisaje: agua, vegetación, montañas, edificios, suelo, nieve | Una máscara por elemento               |
| Rango de luminancia                                          | Se mantiene                            |
| Sumar, restar, intersecar e invertir                         | Se mantiene                            |
| Rango de color, rango de profundidad y objetos               | Todavía no                             |

Si a un preset le falta alguna máscara por convertir, Fobos te dice cuál al importarlo. También lee los ajustes globales, el HSL, la curva de puntos y la paramétrica, la gradación de color y el blanco y negro.

**Cómo se importa**

- **Presets** `.xmp` y `.lrtemplate`: panel _Ajustes preestablecidos_ → importar.
- **Catálogo** `.lrcat`: menú ☰ de _Fuentes_ → _Importar desde otra aplicación…_. Trae carpetas, estrellas, etiquetas, palabras clave, colecciones, recorte y revelado. Tu catálogo no se modifica. También lee catálogos de Capture One, darktable y digiKam.

## Máscaras

![Máscara radial importada, resaltada en rojo y con su contorno editable](docs/img/mascara-radial.jpg)

- Pincel, pincel inteligente, lineal, radial, rectángulo y pluma.
- Por color, luminancia y profundidad.
- Con IA local: sujeto, primer plano, cielo, partes de la cara y **cualquier cosa que escribas**, como «coche» o «agua».
- Cada máscara combina varios componentes y tiene su propio revelado completo.

![Máscara de cielo por IA: la montaña queda separada del cielo siguiendo la cresta](docs/img/mascara-cielo.jpg)

## Revelado

- **RAW** de cientos de cámaras, con demosaico por GPU para sensores Bayer y X-Trans. También JPEG, TIFF, PNG, HEIC, AVIF y JPEG XL.
- **Luz:** exposición, contraste, iluminaciones, sombras, blancos y negros, con mapeo de tonos básico o AgX.
- **Color:** balance de blancos, HSL, gradación, calibración, curvas de puntos y paramétrica, LUT y emulación de película.
- **Detalle:** claridad, estructura, neblina, enfoque y reducción de ruido clásica o con IA.
- **Óptica y geometría:** corrección de lente, perspectiva, recorte y enderezado.
- **Efectos:** viñeta, grano, resplandor, halación, desenfoque de lente, niebla y reiluminación con profundidad.
- **Retoque:** clonar, corregir, licuar y borrar objetos.
- **Fusión:** panorama, HDR, apilado de enfoque y de estrellas.

## Biblioteca

![Biblioteca con miniaturas de paisajes, carpetas y búsqueda](docs/img/biblioteca.jpg)

Carpetas, álbumes, álbumes inteligentes, palabras clave, estrellas, banderas, copias virtuales y edición por lotes. **Tus originales no se tocan:** cada edición se guarda en un archivo `.rrdata` junto a la foto.

## Desde la terminal

Revela sin abrir la interfaz, también con un preset de Lightroom:

```bash
fobos export foto.RAF --adjustments preset.xmp --output foto.jpg
```

Acepta carpetas, y salida en JPEG, PNG, TIFF, WebP, AVIF y JPEG XL.

## Instalar

Aún no hay versiones publicadas. De momento se compila, con [Rust](https://www.rust-lang.org/tools/install) 1.100 o posterior y [Node.js](https://nodejs.org) 22 o posterior.

En Fedora, primero:

```bash
sudo dnf install webkit2gtk4.1-devel gtk3-devel librsvg2-devel libappindicator-gtk3-devel gcc-c++ cmake
```

Y después, en Linux o Windows:

```bash
git clone --depth 1 https://github.com/skantos/Fobos.git
cd Fobos
npm ci
npm run tauri build
```

El instalador queda en `src-tauri/target/release/bundle`. Con menos de 16 GB de RAM, limita el enlazado:

```bash
CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16 npm run tauri build -- --bundles rpm
```

## Qué esperar

Medido con RAF de 24 MP en un portátil con Ryzen 7 5825U, gráfica integrada y 12 GB de RAM:

| Tarea                            | Tiempo    | Memoria |
| -------------------------------- | --------- | ------- |
| Exportar un RAW completo         | 5–8 s     | 1,3 GB  |
| Máscara de sujeto por IA, en CPU | unos 40 s | 6 GB    |

Los modelos de IA se descargan la primera vez que los usas.

**Limitaciones conocidas**

- En Linux, la vista previa no aplica el perfil de color del monitor salvo con _Renderizado directo WGPU_, que solo existe en Wayland y es experimental.
- Las máscaras de cielo, texto y cara pueden bloquear unos segundos una gráfica integrada. Si falla dos veces, Fobos pasa a calcularlas con el procesador. Para evitarlo desde el principio, desactiva la _Aceleración por GPU_ de la IA en _Ajustes → Procesamiento_.
- La conversión de máscaras se ha comprobado con archivos hechos según el formato de Lightroom. Si un preset tuyo no queda igual, [abre una incidencia](https://github.com/skantos/Fobos/issues) y adjúntalo.
- Incluye el editor de vídeo de RapidRAW, todavía sin probar en Fobos. En los clips, los presets de Lightroom aplican los ajustes generales y las máscaras de IA, pero no las dibujadas ni las de luminancia.
- No hay perfiles de cámara DCP, Color de punto ni pruebas de impresión en pantalla. La eliminación de manchas de Lightroom no se importa.

## Diferencias con RapidRAW

Casi todo lo que ves aquí es trabajo de RapidRAW. Fobos parte de su versión 1.7.5 y añade:

- Las máscaras de Lightroom, desde presets y catálogos.
- La lectura completa de presets: HSL, curva paramétrica, nombre y exposición en EV reales.
- Presets de Lightroom desde la terminal.
- Las fotos importadas de un catálogo conservan el revelado base de su cámara.
- La máscara de sujeto no se calcula dos veces para la misma foto.
- Arranca en el idioma del sistema, y no incluye la nube de pago ni el inicio de sesión.

Cómo funciona el motor por dentro: [referencia técnica de RapidRAW](https://www.getrapidraw.com/docs/technical/pipeline).

## Créditos y licencia

Fobos es una versión modificada de [RapidRAW](https://github.com/CyberTimon/RapidRAW). Copyright de Timon Käch y colaboradores; cambios de Fobos desde el 28 de diciembre de 2026. Todo el código se distribuye con licencia [AGPL-3.0](LICENSE).

Si te resulta útil, [apoya a Timon Käch](https://ko-fi.com/cybertimon): sin su trabajo no existiría.

También se apoya en [rawler](https://github.com/dnglab/dnglab), [lensfun](https://lensfun.github.io), [spektrafilm](https://github.com/andreavolpato/spektrafilm), [BiRefNet](https://github.com/ZhengPeng7/BiRefNet), [EfficientSAM3](https://github.com/SimonZeng7108/efficientsam3), [Segment Anything](https://github.com/facebookresearch/segment-anything), [Depth Anything](https://github.com/DepthAnything/Depth-Anything-V2), [MediaPipe](https://github.com/google-ai-edge/mediapipe), [LaMa](https://github.com/advimman/lama) y [nind-denoise](https://github.com/trougnouf/nind-denoise). La lista completa está en los agradecimientos de la aplicación y en [`src-tauri/resources/licenses`](src-tauri/resources/licenses).

Fotografías de las capturas: Timon Käch.

Fobos no está afiliado a Adobe. Lightroom es una marca de Adobe.
