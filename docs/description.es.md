# Dynamia Platform para OpenIDEA

Todo lo que necesitas para construir aplicaciones con [Dynamia Platform](https://dynamia.tools) sin salir del editor: ayuda inteligente en tus pantallas ZUL, en los descriptores de vistas y en `application.yml`, iconos claros para las clases del framework y un comando **New Project** que deja un proyecto completo listo.

## Qué incluye

**Pantallas ZUL (ZK)**
- Sugerencias de etiquetas y atributos para los componentes estándar de ZK, para los propios de Dynamia (`<viewer>`, `<entitypicker>`…) y para cualquier add-on de ZK que use tu proyecto.
- Ayuda con el ViewModel: escribe `vm.` dentro de `@bind(...)`, `@load(...)` o `@save(...)` y elige entre las propiedades de tu ViewModel; completa los nombres de `@command('...')` y la clase de `@init('...')`.
- Hover, Ctrl+clic hasta la clase o el campo, etiquetas de componentes resaltadas, y ayuda de CSS o de scripts dentro de `<style>` y `<zscript>`.

**Descriptores de vistas (`META-INF/descriptors/*.yml`)**
- Sugerencias de claves, vistas y componentes, y de los campos de tu `beanClass` (incluso `customer.address.city`).
- Avisos si una clave está mal escrita, si usas `autofields: true` o si un grupo nombra un campo que no declaraste, con arreglo rápido.

**`application.yml` y `application.properties`**
- Sugerencias y documentación de cada propiedad `dynamia.*` del framework, con sus valores por defecto y los permitidos.

**Tus clases Java y Kotlin**
- Un icono especial, en el árbol del proyecto y junto a la anotación, para las clases marcadas con `@InstallAction`, `@Provider` o `@Listener`, y para tus `ModuleProvider`.
- Un error cuando dos páginas del mismo módulo comparten el id.

**Dynamia: New Project…**
- En el menú **Tools** (y en Find Action). Responde unas preguntas y crea un proyecto Dynamia con la propia línea de comandos del framework; luego te ofrece abrirlo.

## Permisos

El plugin siempre necesita **leer los archivos de tu proyecto abierto** (`project.read`); nunca los modifica.

Todo lo demás es opcional, y cada permiso se te pide al instalar el plugin:

- **Ejecutar un programa (`process:sh`)**: solo sirve para **Dynamia: New Project…**, que llama al **CLI de Dynamia Tools** (`dynamia new`). Un programa no puede iniciarse sin tu aprobación, así que OpenIDEA te lo pregunta antes. El plugin usa `sh` solo para dos cosas: comprobar que `dynamia` está instalado y cambiar a la carpeta que elegiste para ejecutar allí `dynamia new`. Los valores que escribes (nombre, grupo, versión…) se pasan como argumentos simples y se validan antes, así que nunca se ejecutan como comandos. Si no lo permites, el comando igual recoge tus respuestas y te muestra la línea exacta para pegar en una terminal.
- **Leer las dependencias (`build.read`) y las cachés de Maven y Gradle (`fs.read`)**: solo lectura, para encontrar los componentes ZK que traen las librerías de tu proyecto y que sus etiquetas también se completen. Sin esto sigues teniendo los componentes de Dynamia y los tuyos.

## Antes de crear un proyecto

Instala el CLI de Dynamia (`npm install -g @dynamia-tools/cli`, requiere Node.js 24 o superior) y Git. El comando te avisa si falta algo.

## Conviene saber

- Las sugerencias de propiedades `dynamia.*` y de los componentes ZK de Dynamia salen de una versión del framework; el plugin además lee el `lang-addon.xml` de tu proyecto y los jars de sus dependencias.
- El plugin no hace llamadas de red ni envía nada a ningún sitio. (El propio CLI de Dynamia descarga sus plantillas de proyecto desde GitHub cuando creas un proyecto.)
